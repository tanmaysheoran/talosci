// OpenFOAM points codec on the GPU (opt-in): nearest-base prediction and residuals.
//
// Mirrors, bit for bit, src/polymesh/points/search.rs (Tree::nearest over the tree Rust
// built) and src/polymesh/points/block.rs (the residuals of block::encode, and
// block::decode) for blocks of at most 262144 points. Points are raw little-endian f64
// bit triples, 24 bytes each, at any alignment. Every pointer is a host pointer except
// the opaque context, and none is used after a call returns.
//
// talos_points_open_v1(xyz, n, labels, splits, split_count)
//   Copies the n base points to the calling thread's current device. With labels, also
//   copies the Rust Tree: labels, a permutation of 0..n, and split_count preorder
//   records { double value; uint64_t axis; }, exactly next_power_of_two(ceil(n / 32)) - 1
//   of them (zero for n <= 32). Without labels the context only decodes and splits is
//   ignored. Returns null on any failure.
// talos_points_find_v1(ctx, queries, n, ids, ties, xor_lanes, zig_lanes)
//   Tree::nearest per query: ids gets its label, UINT32_MAX when no distance is finite,
//   and ties gets Nearest::tied as 0 or 1. With both lane outputs it also writes
//   block::encode's 24 byte planes of n bytes each, XOR and ordered-zigzag residuals
//   against the predicted point (all-zero bits for no hit). With neither it only searches.
// talos_points_decode_v1(ctx, ids, residual, n, mode, xyz)
//   block::decode from absolute predictor labels (the label deltas already summed) and
//   24 residual planes; mode 0 is XOR, 1 ordered zigzag.
//
// Calls return 0 on success and a negative code otherwise. Outputs are written only on
// success, except that a failing final device-to-host copy may leave them partly written.
// A context serves concurrent calls, kSlots at a time (others wait), and must not be
// closed during one.
//
// Distances use round-to-nearest intrinsics, which are never contracted into FMA, and
// correctly rounded square roots, so results match Rust whatever --fmad says.
// Build: nvcc -O3 -std=c++17 --fmad=false -arch=native --shared -Xcompiler -fPIC

#include <condition_variable>
#include <cstdint>
#include <cstring>
#include <limits>
#include <memory>
#include <mutex>
#include <vector>

#include <cuda_runtime.h>

namespace {

constexpr int kOk = 0;
constexpr int kBadArgument = -1;  // null pointer, n over kMaxPoints, bad mode, or no tree
constexpr int kBadLabel = -2;     // decode: predictor label outside the base
constexpr int kCudaFailed = -3;   // device selection, copy, launch or stream error
constexpr int kInternal = -4;     // C++ exception, or a tree without Tree::new's shape

constexpr uint32_t kNone = 0xffffffffu;  // search::NONE
constexpr uint32_t kLeaf = 32;           // search::LEAF
constexpr size_t kWidth = 24;            // search::WIDTH
constexpr uint32_t kMaxPoints = 262144;  // points::BLOCK
constexpr uint32_t kXor = 0, kOrderedZigzag = 1;
constexpr uint64_t kSign = 1ull << 63;
// Tree::new makes 2^k - 1 splits for at most 2^27 leaves of 32, so paths have k <= 27.
constexpr int kStack = 32;
constexpr int kSlots = 2;  // calls in flight per context
constexpr int kThreads = 128;
constexpr size_t kAlign = 256;
constexpr uint32_t kFlagLabel = 1, kFlagTree = 2;  // device status bits

constexpr double kInfinity = std::numeric_limits<double>::infinity();
constexpr double kWiden = 4.0 * std::numeric_limits<double>::epsilon();  // exactly 2^-50

// search::Split as the Rust side passes it.
struct Split {
  double value;
  uint64_t axis;
};
static_assert(sizeof(Split) == 16, "Split must match #[repr(C)] { f64, u64 }");

// Device copy of search::Tree. labels and splits are null in a decode-only context.
struct Tree {
  const uint64_t* base;    // point bits, 3 words per label
  const uint32_t* labels;  // Tree::labels
  const Split* splits;     // Tree::splits, preorder
  uint32_t count, split_count;
};

// ---------------------------------------------------------------- device code

__device__ __forceinline__ double as_double(uint64_t bits) {
  return __longlong_as_double(static_cast<long long>(bits));
}

// search::squared, in Rust's evaluation order.
__device__ __forceinline__ double squared(const double q[3], const uint64_t* p) {
  const double x = __dsub_rn(q[0], as_double(p[0]));
  const double y = __dsub_rn(q[1], as_double(p[1]));
  const double z = __dsub_rn(q[2], as_double(p[2]));
  return __dadd_rn(__dadd_rn(__dmul_rn(x, x), __dmul_rn(y, y)), __dmul_rn(z, z));
}

// search::widened.
__device__ __forceinline__ double widened(double distance) {
  return distance == 0.0 ? 0.0 : __dadd_rn(distance, __dmul_rn(distance, kWiden));
}

// search::Nearest. visit() takes one label at a time, in the leaf's order.
struct Nearest {
  uint32_t label = kNone;
  bool tied = false;
  double distance = kInfinity;
  double bound = kInfinity;

  __device__ __forceinline__ void visit(uint32_t candidate, double d) {
    if (d < distance) {
      tied = label != kNone && distance <= widened(d) && __dsqrt_rn(distance) == __dsqrt_rn(d);
      label = candidate;
      distance = d;
      bound = widened(d);
    } else if (label != kNone && d <= bound &&
               (d == distance || __dsqrt_rn(d) == __dsqrt_rn(distance))) {
      tied = true;
      if (d == distance && candidate < label) label = candidate;
    }
  }
};

// A subtree: labels[begin..begin + len] with splits[split..split + splits].
struct Node {
  uint32_t begin, len, split, splits;
};

// Tree::walk with Nearest, iteratively. Each pending far child keeps its squared gap and
// is tested against the bound only once its near sibling is exhausted, as Rust's `||`.
// Returns false only for a tree without Tree::new's shape, which open rules out.
__device__ __forceinline__ bool nearest(const Tree& t, const double q[3], Nearest& best) {
  Node stack[kStack];
  double gaps[kStack];
  int top = 0;
  Node node{0, t.count, 0, t.split_count};
  for (;;) {
    while (node.len > kLeaf) {
      if (node.splits == 0 || top == kStack) return false;
      const Split s = t.splits[node.split];
      const double gap = __dsub_rn(s.axis == 0 ? q[0] : s.axis == 1 ? q[1] : q[2], s.value);
      // labels.split_at(len / 2) and children.split_at(children.len() / 2).
      const uint32_t half = node.len / 2, children = node.splits - 1, left = children / 2;
      const Node low{node.begin, half, node.split + 1, left};
      const Node high{node.begin + half, node.len - half, node.split + 1 + left, children - left};
      const bool down = gap <= 0.0;
      stack[top] = down ? high : low;
      gaps[top++] = __dmul_rn(gap, gap);
      node = down ? low : high;
    }
    for (uint32_t k = 0; k < node.len; ++k) {
      const uint32_t label = t.labels[node.begin + k];
      best.visit(label, squared(q, t.base + 3 * size_t(label)));
    }
    do {
      if (top == 0) return true;
      --top;
    } while (!(gaps[top] <= best.bound));  // NaN gaps are pruned, as in Rust
    node = stack[top];
  }
}

// block::ordered, from_ordered, zigzag and unzigzag on raw bits.
__device__ __forceinline__ uint64_t ordered(uint64_t bits) {
  return bits & kSign ? ~bits : bits ^ kSign;
}
__device__ __forceinline__ uint64_t from_ordered(uint64_t bits) {
  return bits & kSign ? bits ^ kSign : ~bits;
}
__device__ __forceinline__ uint64_t zigzag(uint64_t v) { return (v << 1) ^ (0ull - (v >> 63)); }
__device__ __forceinline__ uint64_t unzigzag(uint64_t v) { return (v >> 1) ^ (0ull - (v & 1)); }

// Byte b of coordinate `axis` of `row` lives at planes[(8 * axis + b) * rows + row].
__device__ __forceinline__ void store_lanes(uint8_t* __restrict__ planes, uint32_t rows,
                                            uint32_t row, int axis, uint64_t word) {
  uint8_t* p = planes + size_t(8 * axis) * rows + row;
#pragma unroll
  for (int b = 0; b < 8; ++b) p[size_t(b) * rows] = uint8_t(word >> (8 * b));
}

__device__ __forceinline__ uint64_t load_lanes(const uint8_t* __restrict__ planes, uint32_t rows,
                                               uint32_t row, int axis) {
  const uint8_t* p = planes + size_t(8 * axis) * rows + row;
  uint64_t word = 0;
#pragma unroll
  for (int b = 0; b < 8; ++b) word |= uint64_t(p[size_t(b) * rows]) << (8 * b);
  return word;
}

// One thread per query. Residual planes are skipped when xor_planes is null.
__global__ void __launch_bounds__(kThreads)
find_kernel(Tree t, const uint64_t* __restrict__ queries, uint32_t rows,
            uint32_t* __restrict__ ids, uint8_t* __restrict__ ties,
            uint8_t* __restrict__ xor_planes, uint8_t* __restrict__ zig_planes,
            uint32_t* __restrict__ status) {
  const uint32_t i = blockIdx.x * blockDim.x + threadIdx.x;
  if (i >= rows) return;
  const uint64_t* in = queries + 3 * size_t(i);
  const uint64_t bits[3] = {in[0], in[1], in[2]};
  const double q[3] = {as_double(bits[0]), as_double(bits[1]), as_double(bits[2])};
  Nearest best;
  if (!nearest(t, q, best)) {
    atomicOr(status, kFlagTree);
    return;
  }
  ids[i] = best.label;
  ties[i] = best.tied ? 1 : 0;
  if (!xor_planes) return;
  const uint64_t* p = best.label == kNone ? nullptr : t.base + 3 * size_t(best.label);
#pragma unroll
  for (int axis = 0; axis < 3; ++axis) {
    const uint64_t predicted = p ? p[axis] : 0;  // block::prediction
    store_lanes(xor_planes, rows, i, axis, bits[axis] ^ predicted);
    store_lanes(zig_planes, rows, i, axis, zigzag(ordered(bits[axis]) - ordered(predicted)));
  }
}

// One thread per point; labels are absolute, kNone predicts all-zero bits.
__global__ void __launch_bounds__(kThreads)
decode_kernel(const uint64_t* __restrict__ base, uint32_t count,
              const uint32_t* __restrict__ ids, const uint8_t* __restrict__ planes,
              uint32_t rows, uint32_t mode, uint64_t* __restrict__ out,
              uint32_t* __restrict__ status) {
  const uint32_t i = blockIdx.x * blockDim.x + threadIdx.x;
  if (i >= rows) return;
  const uint32_t label = ids[i];
  if (label != kNone && label >= count) {
    atomicOr(status, kFlagLabel);
    return;
  }
  const uint64_t* p = label == kNone ? nullptr : base + 3 * size_t(label);
#pragma unroll
  for (int axis = 0; axis < 3; ++axis) {
    const uint64_t predicted = p ? p[axis] : 0;
    const uint64_t encoded = load_lanes(planes, rows, i, axis);
    out[3 * size_t(i) + axis] = mode == kXor
                                    ? encoded ^ predicted
                                    : from_ordered(ordered(predicted) + unzigzag(encoded));
  }
}

// ------------------------------------------------------------------ host code

// Makes a device current for this thread and restores the previous one.
class DeviceScope {
 public:
  cudaError_t enter(int device) {
    int current = 0;
    cudaError_t err = cudaGetDevice(&current);
    if (err != cudaSuccess || current == device) return err;
    err = cudaSetDevice(device);
    if (err == cudaSuccess) previous_ = current;
    return err;
  }
  ~DeviceScope() {
    if (previous_ >= 0) cudaSetDevice(previous_);
  }

 private:
  int previous_ = -1;
};

// Device buffers and a stream for one call at a time, each sized for kMaxPoints.
struct Slot {
  cudaStream_t stream = nullptr;
  uint8_t* input = nullptr;     // queries, or residual planes
  uint32_t* ids = nullptr;      // found labels, or predictor labels
  uint8_t* ties = nullptr;      // tied flags; null when decode-only
  uint8_t* output[2] = {};      // XOR and zigzag planes, or decoded points in output[0]
  uint32_t* status = nullptr;   // kFlag* bits
};

struct Context {
  int device = -1;
  bool searchable = false;
  Tree tree{};
  uint8_t* memory = nullptr;  // the single device allocation behind everything here
  Slot slots[kSlots];
  std::mutex mutex;
  std::condition_variable released;
  bool busy[kSlots] = {};

  Context() = default;
  Context(const Context&) = delete;
  Context& operator=(const Context&) = delete;
  ~Context();
  bool init(const uint8_t* xyz, uint32_t n, const uint32_t* labels, const void* splits,
            uint32_t split_count);
};

// Allocates on the caller's current device. On failure the destructor frees what exists.
bool Context::init(const uint8_t* xyz, uint32_t n, const uint32_t* labels, const void* splits,
                   uint32_t split_count) {
  if (cudaGetDevice(&device) != cudaSuccess) {
    device = -1;
    return false;
  }
  searchable = labels != nullptr;
  if (!searchable) split_count = 0;
  size_t size = 0;  // offsets into one allocation, each part kAlign-aligned
  const auto take = [&size](size_t bytes) {
    const size_t at = size;
    size += (bytes + kAlign - 1) / kAlign * kAlign;
    return at;
  };
  const size_t point_bytes = size_t(n) * kWidth;
  const size_t label_bytes = searchable ? size_t(n) * sizeof(uint32_t) : 0;
  const size_t split_bytes = size_t(split_count) * sizeof(Split);
  const size_t at_base = take(point_bytes), at_labels = take(label_bytes),
               at_splits = take(split_bytes);
  size_t at_slot[kSlots][6];
  for (auto& at : at_slot) {
    at[0] = take(kMaxPoints * kWidth);
    at[1] = take(kMaxPoints * sizeof(uint32_t));
    at[2] = take(searchable ? kMaxPoints : 0);
    at[3] = take(kMaxPoints * kWidth);
    at[4] = take(searchable ? kMaxPoints * kWidth : 0);
    at[5] = take(sizeof(uint32_t));
  }
  if (cudaMalloc(reinterpret_cast<void**>(&memory), size) != cudaSuccess) {
    memory = nullptr;
    return false;
  }
  tree.base = reinterpret_cast<const uint64_t*>(memory + at_base);
  tree.labels = searchable ? reinterpret_cast<const uint32_t*>(memory + at_labels) : nullptr;
  tree.splits = searchable ? reinterpret_cast<const Split*>(memory + at_splits) : nullptr;
  tree.count = n;
  tree.split_count = split_count;
  for (int i = 0; i < kSlots; ++i) {
    Slot& s = slots[i];
    const size_t* at = at_slot[i];
    if (cudaStreamCreateWithFlags(&s.stream, cudaStreamNonBlocking) != cudaSuccess) {
      s.stream = nullptr;
      return false;
    }
    s.input = memory + at[0];
    s.ids = reinterpret_cast<uint32_t*>(memory + at[1]);
    s.ties = searchable ? memory + at[2] : nullptr;
    s.output[0] = memory + at[3];
    s.output[1] = searchable ? memory + at[4] : nullptr;
    s.status = reinterpret_cast<uint32_t*>(memory + at[5]);
  }
  // Upload once on the first stream and wait, so every stream sees the data.
  const cudaStream_t stream = slots[0].stream;
  const auto upload = [&](size_t at, const void* source, size_t bytes) {
    return bytes == 0 || cudaMemcpyAsync(memory + at, source, bytes, cudaMemcpyHostToDevice,
                                         stream) == cudaSuccess;
  };
  const bool queued = upload(at_base, xyz, point_bytes) &&
                      upload(at_labels, labels, label_bytes) &&
                      upload(at_splits, splits, split_bytes);
  return cudaStreamSynchronize(stream) == cudaSuccess && queued;
}

Context::~Context() {
  if (device < 0) return;
  DeviceScope scope;
  (void)scope.enter(device);
  for (Slot& s : slots) {
    if (!s.stream) continue;
    cudaStreamSynchronize(s.stream);
    cudaStreamDestroy(s.stream);
  }
  if (memory) cudaFree(memory);
}

// Exclusive use of one of the context's slots; waits while all are busy.
class Lease {
 public:
  explicit Lease(Context& c) : c_(c) {
    std::unique_lock<std::mutex> lock(c.mutex);
    c.released.wait(lock, [&] {
      for (index_ = 0; index_ < kSlots; ++index_)
        if (!c.busy[index_]) return true;
      return false;
    });
    c.busy[index_] = true;
  }
  ~Lease() {
    {
      std::lock_guard<std::mutex> lock(c_.mutex);
      c_.busy[index_] = false;
    }
    c_.released.notify_one();
  }
  Lease(const Lease&) = delete;
  Lease& operator=(const Lease&) = delete;
  Slot& slot() { return c_.slots[index_]; }

 private:
  Context& c_;
  int index_ = 0;
};

// Tree::new's shape, which keeps every device read in bounds: labels permute 0..n, each
// split names an axis, and there are exactly as many splits as Tree::new allocates.
bool valid_open(const uint8_t* xyz, uint32_t n, const uint32_t* labels, const void* splits,
                uint32_t split_count) {
  if (n != 0 && !xyz) return false;
  if (!labels) return true;  // decode only
  uint64_t leaves = (uint64_t(n) + kLeaf - 1) / kLeaf, power = 1;
  while (power < leaves) power <<= 1;
  if (split_count != power - 1 || (split_count != 0 && !splits)) return false;
  std::vector<bool> seen(n);
  for (uint32_t i = 0; i < n; ++i) {
    const uint32_t label = labels[i];
    if (label >= n || seen[label]) return false;
    seen[label] = true;
  }
  for (uint32_t i = 0; i < split_count; ++i) {
    Split split;
    std::memcpy(&split, static_cast<const uint8_t*>(splits) + size_t(i) * sizeof split,
                sizeof split);
    if (split.axis > 2) return false;
  }
  return true;
}

#define TRY_CUDA(call)                             \
  do {                                             \
    if ((call) != cudaSuccess) return kCudaFailed; \
  } while (0)

// Queues work on the slot's stream and waits for all of it, even when queuing failed,
// so nothing still uses the slot or a caller buffer once this returns.
template <class Queue>
int run(Slot& s, Queue&& queue) {
  const int status = queue(s.stream);
  const cudaError_t drained = cudaStreamSynchronize(s.stream);
  if (status != kOk) return status;
  return drained == cudaSuccess ? kOk : kCudaFailed;
}

int device_status(uint32_t flags) {
  if (flags & kFlagLabel) return kBadLabel;
  return flags ? kInternal : kOk;
}

uint32_t grid(uint32_t n) { return (n + kThreads - 1) / kThreads; }

// Search, check the device flags, and only then copy results to the caller.
int search_block(const Context& c, Slot& s, const uint8_t* queries, uint32_t n, uint32_t* ids,
                 uint8_t* ties, uint8_t* xor_lanes, uint8_t* zig_lanes) {
  const size_t bytes = size_t(n) * kWidth;
  const bool residual = xor_lanes != nullptr;
  uint32_t flags = 0;
  int status = run(s, [&](cudaStream_t stream) {
    TRY_CUDA(cudaMemsetAsync(s.status, 0, sizeof flags, stream));
    TRY_CUDA(cudaMemcpyAsync(s.input, queries, bytes, cudaMemcpyHostToDevice, stream));
    find_kernel<<<grid(n), kThreads, 0, stream>>>(
        c.tree, reinterpret_cast<const uint64_t*>(s.input), n, s.ids, s.ties,
        residual ? s.output[0] : nullptr, residual ? s.output[1] : nullptr, s.status);
    TRY_CUDA(cudaGetLastError());
    TRY_CUDA(cudaMemcpyAsync(&flags, s.status, sizeof flags, cudaMemcpyDeviceToHost, stream));
    return kOk;
  });
  if (status == kOk) status = device_status(flags);
  if (status != kOk) return status;
  return run(s, [&](cudaStream_t stream) {
    TRY_CUDA(cudaMemcpyAsync(ids, s.ids, size_t(n) * sizeof(uint32_t), cudaMemcpyDeviceToHost,
                             stream));
    TRY_CUDA(cudaMemcpyAsync(ties, s.ties, n, cudaMemcpyDeviceToHost, stream));
    if (residual) {
      TRY_CUDA(cudaMemcpyAsync(xor_lanes, s.output[0], bytes, cudaMemcpyDeviceToHost, stream));
      TRY_CUDA(cudaMemcpyAsync(zig_lanes, s.output[1], bytes, cudaMemcpyDeviceToHost, stream));
    }
    return kOk;
  });
}

// Decode, check every label on the device, and only then copy points to the caller.
int decode_block(const Context& c, Slot& s, const uint32_t* ids, const uint8_t* residual,
                 uint32_t n, uint32_t mode, uint8_t* xyz) {
  const size_t bytes = size_t(n) * kWidth;
  uint32_t flags = 0;
  int status = run(s, [&](cudaStream_t stream) {
    TRY_CUDA(cudaMemsetAsync(s.status, 0, sizeof flags, stream));
    TRY_CUDA(cudaMemcpyAsync(s.ids, ids, size_t(n) * sizeof(uint32_t), cudaMemcpyHostToDevice,
                             stream));
    TRY_CUDA(cudaMemcpyAsync(s.input, residual, bytes, cudaMemcpyHostToDevice, stream));
    decode_kernel<<<grid(n), kThreads, 0, stream>>>(
        c.tree.base, c.tree.count, s.ids, s.input, n, mode,
        reinterpret_cast<uint64_t*>(s.output[0]), s.status);
    TRY_CUDA(cudaGetLastError());
    TRY_CUDA(cudaMemcpyAsync(&flags, s.status, sizeof flags, cudaMemcpyDeviceToHost, stream));
    return kOk;
  });
  if (status == kOk) status = device_status(flags);
  if (status != kOk) return status;
  return run(s, [&](cudaStream_t stream) {
    TRY_CUDA(cudaMemcpyAsync(xyz, s.output[0], bytes, cudaMemcpyDeviceToHost, stream));
    return kOk;
  });
}

#undef TRY_CUDA

}  // namespace

extern "C" void* talos_points_open_v1(const uint8_t* xyz, uint32_t n, const uint32_t* labels,
                                      const void* splits, uint32_t split_count) {
  try {
    if (!valid_open(xyz, n, labels, splits, split_count)) return nullptr;
    std::unique_ptr<Context> c(new Context());
    if (!c->init(xyz, n, labels, splits, split_count)) return nullptr;
    return c.release();
  } catch (...) {
    return nullptr;
  }
}

extern "C" void talos_points_close_v1(void* ctx) {
  try {
    delete static_cast<Context*>(ctx);
  } catch (...) {
  }
}

extern "C" int talos_points_find_v1(void* ctx, const uint8_t* queries, uint32_t n,
                                    uint32_t* ids, uint8_t* ties, uint8_t* xor_lanes,
                                    uint8_t* zig_lanes) {
  try {
    Context* c = static_cast<Context*>(ctx);
    if (!c || !c->searchable || n > kMaxPoints || (xor_lanes == nullptr) != (zig_lanes == nullptr))
      return kBadArgument;
    if (n == 0) return kOk;
    if (!queries || !ids || !ties) return kBadArgument;
    Lease lease(*c);  // blocks while every slot is in use
    DeviceScope scope;
    if (scope.enter(c->device) != cudaSuccess) return kCudaFailed;
    (void)cudaGetLastError();  // drop a stale error left on this thread by other work
    return search_block(*c, lease.slot(), queries, n, ids, ties, xor_lanes, zig_lanes);
  } catch (...) {
    return kInternal;
  }
}

extern "C" int talos_points_decode_v1(void* ctx, const uint32_t* ids, const uint8_t* residual,
                                      uint32_t n, uint32_t mode, uint8_t* xyz) {
  try {
    Context* c = static_cast<Context*>(ctx);
    if (!c || n > kMaxPoints || mode > kOrderedZigzag) return kBadArgument;
    if (n == 0) return kOk;
    if (!ids || !residual || !xyz) return kBadArgument;
    Lease lease(*c);
    DeviceScope scope;
    if (scope.enter(c->device) != cudaSuccess) return kCudaFailed;
    (void)cudaGetLastError();
    return decode_block(*c, lease.slot(), ids, residual, n, mode, xyz);
  } catch (...) {
    return kInternal;
  }
}
