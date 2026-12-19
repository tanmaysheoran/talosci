// ugrid-v1 block transforms on the GPU (opt-in).
//
// Mirrors Block::encode / Block::decode in src/mesh/ugrid.rs for one block of `len`
// bytes: whole records of `width` bytes, at most 1 MiB.
//   kind 0 (points):       byte-plane shuffle of the raw bits, width 12 or 24.
//   kind 1 (connectivity): each 32-bit column becomes the wrapping difference from the
//   kind 2 (tags):         previous record, starting from zero in each block, written
//                          little-endian and then byte-plane shuffled. Kind 1 encode
//                          requires every value in 1..=points.
// Byte plane `lane` holds byte `lane` of every record, in record order. `big_endian`
// is the byte order of the original words only; deltas are always little-endian.
//
// Returns 0 on success, 1 for connectivity outside 1..=points (encode only), and a
// negative code otherwise. `output` is written only when the call returns 0, and no
// host buffer passed in is touched after the call returns.
//
// Build: nvcc -O3 -std=c++17 --shared -Xcompiler -fPIC -arch=native

#include <condition_variable>
#include <cstdint>
#include <cstring>
#include <mutex>

#include <cub/block/block_reduce.cuh>
#include <cub/block/block_scan.cuh>
#include <cuda_runtime.h>

namespace {

constexpr int kOk = 0;
constexpr int kInvalidConnectivity = 1;
constexpr int kBadArgument = -1;  // null pointer, or len, width, kind or flag out of range
constexpr int kSetupFailed = -2;  // no usable device, or slot allocation failed
constexpr int kCudaFailed = -3;   // copy, launch or stream error
constexpr int kInternal = -4;     // unexpected C++ exception

constexpr uint32_t kPoints = 0, kConnectivity = 1, kTags = 2;

constexpr uint32_t kMaxLen = 1u << 20;  // BLOCK_BYTES in ugrid.rs
constexpr uint32_t kMaxCols = 8;        // widest record: hexahedra, 32 bytes
constexpr int kSlots = 4;               // Rust runs at most 4 blocks at once
constexpr int kThreads = 256;
constexpr int kItems = 8;
constexpr uint32_t kTile = kThreads * kItems;  // rows of one column per scan CTA
constexpr uint32_t kMaxTiles = (kMaxLen / 4 + kTile - 1) / kTile;
constexpr int kPrefixThreads = 128;
static_assert(kMaxTiles <= kPrefixThreads, "one prefix CTA must cover every tile of a column");

using BlockReduce = cub::BlockReduce<uint32_t, kThreads>;
using BlockScan = cub::BlockScan<uint32_t, kThreads>;
using PrefixScan = cub::BlockScan<uint32_t, kPrefixThreads>;

// ---------------------------------------------------------------- device code

__device__ __forceinline__ uint32_t bswap32(uint32_t x) { return __byte_perm(x, 0, 0x0123); }

// Word `col` of record `row`, assembled little-endian from byte planes 4*col..4*col+3.
__device__ __forceinline__ uint32_t load_planes(const uint8_t* __restrict__ planes, uint32_t rows,
                                                uint32_t row, uint32_t col) {
  const uint8_t* p = planes + 4 * col * rows + row;
  return uint32_t(p[0]) | uint32_t(p[rows]) << 8 | uint32_t(p[2 * rows]) << 16 |
         uint32_t(p[3 * rows]) << 24;
}

__device__ __forceinline__ void store_planes(uint8_t* __restrict__ planes, uint32_t rows,
                                             uint32_t row, uint32_t col, uint32_t word) {
  uint8_t* p = planes + 4 * col * rows + row;
  p[0] = uint8_t(word);
  p[rows] = uint8_t(word >> 8);
  p[2 * rows] = uint8_t(word >> 16);
  p[3 * rows] = uint8_t(word >> 24);
}

// Encode, one thread per 32-bit word. Threads run down a column so plane writes coalesce.
// Without `delta` the raw bytes are only shuffled (points); floats are never interpreted.
__global__ void __launch_bounds__(kThreads)
encode_kernel(const uint8_t* __restrict__ in, uint8_t* __restrict__ planes, uint32_t rows,
              uint32_t cols, uint32_t delta, uint32_t big_endian, uint32_t check,
              uint32_t points, uint32_t* __restrict__ invalid) {
  const uint32_t i = blockIdx.x * blockDim.x + threadIdx.x;
  if (i >= rows * cols) return;
  const uint32_t col = i / rows, row = i - col * rows;
  const uint32_t* words = reinterpret_cast<const uint32_t*>(in);
  uint32_t word = words[row * cols + col];  // raw bytes in little-endian lanes
  if (delta) {
    const uint32_t value = big_endian ? bswap32(word) : word;
    if (check && (value == 0 || value > points)) atomicOr(invalid, 1u);
    uint32_t previous = 0;  // each column restarts from zero at the block start
    if (row > 0) {
      const uint32_t p = words[(row - 1) * cols + col];
      previous = big_endian ? bswap32(p) : p;
    }
    word = value - previous;  // wrapping
  }
  store_planes(planes, rows, row, col, word);
}

// Point decode: inverse shuffle, one thread per word, raw bits unchanged.
__global__ void __launch_bounds__(kThreads)
unshuffle_kernel(const uint8_t* __restrict__ planes, uint8_t* __restrict__ out, uint32_t rows,
                 uint32_t cols) {
  const uint32_t i = blockIdx.x * blockDim.x + threadIdx.x;
  if (i >= rows * cols) return;
  const uint32_t col = i / rows, row = i - col * rows;
  reinterpret_cast<uint32_t*>(out)[row * cols + col] = load_planes(planes, rows, row, col);
}

// Delta decode, pass 1: wrapping sum of each (tile, column). Grid is (tiles, cols).
__global__ void __launch_bounds__(kThreads)
tile_reduce_kernel(const uint8_t* __restrict__ planes, uint32_t rows,
                   uint32_t* __restrict__ sums) {
  __shared__ BlockReduce::TempStorage temp;
  const uint32_t col = blockIdx.y, tile = blockIdx.x;
  const uint32_t first = tile * kTile + threadIdx.x;
  uint32_t sum = 0;
#pragma unroll
  for (int k = 0; k < kItems; ++k) {
    const uint32_t row = first + k * kThreads;  // striped, so plane reads coalesce
    if (row < rows) sum += load_planes(planes, rows, row, col);
  }
  sum = BlockReduce(temp).Sum(sum);
  if (threadIdx.x == 0) sums[col * gridDim.x + tile] = sum;
}

// Delta decode, pass 2: each column's tile sums become exclusive prefixes, in place.
// One CTA per column.
__global__ void __launch_bounds__(kPrefixThreads)
tile_prefix_kernel(uint32_t* __restrict__ sums, uint32_t tiles) {
  __shared__ PrefixScan::TempStorage temp;
  uint32_t* column = sums + blockIdx.x * tiles;
  const uint32_t t = threadIdx.x;
  uint32_t value = t < tiles ? column[t] : 0;
  PrefixScan(temp).ExclusiveSum(value, value);
  if (t < tiles) column[t] = value;
}

// Delta decode, pass 3: inclusive scan within the tile plus the tile's prefix, written
// row-major in the original byte order. `prefix` is null when there is a single tile.
__global__ void __launch_bounds__(kThreads)
tile_scan_kernel(const uint8_t* __restrict__ planes, uint8_t* __restrict__ out, uint32_t rows,
                 uint32_t cols, const uint32_t* __restrict__ prefix, uint32_t big_endian) {
  __shared__ BlockScan::TempStorage temp;
  const uint32_t col = blockIdx.y, tile = blockIdx.x;
  const uint32_t first = tile * kTile + threadIdx.x * kItems;  // blocked, as BlockScan expects
  uint32_t values[kItems];
#pragma unroll
  for (int k = 0; k < kItems; ++k) {
    const uint32_t row = first + k;
    values[k] = row < rows ? load_planes(planes, rows, row, col) : 0;  // pad past the end
  }
  BlockScan(temp).InclusiveSum(values, values);  // wrapping u32 addition
  const uint32_t offset = prefix ? prefix[col * gridDim.x + tile] : 0;
  uint32_t* words = reinterpret_cast<uint32_t*>(out);
#pragma unroll
  for (int k = 0; k < kItems; ++k) {
    const uint32_t row = first + k;
    if (row < rows) {
      const uint32_t value = values[k] + offset;
      words[row * cols + col] = big_endian ? bswap32(value) : value;
    }
  }
}

// ------------------------------------------------------------------ host code

// Buffers and a stream for one call at a time, kept for the process lifetime so no
// teardown runs against an unloading CUDA runtime.
struct Slot {
  bool ready = false;
  int device = 0;
  cudaStream_t stream = nullptr;
  uint8_t* d_in = nullptr;
  uint8_t* d_out = nullptr;
  uint32_t* d_tiles = nullptr;
  uint32_t* d_invalid = nullptr;
  uint8_t* h_stage = nullptr;     // pinned: input on the way in, output on the way out
  uint32_t* h_invalid = nullptr;  // pinned

  // Allocates on the caller's current device. On failure frees what it got and can be
  // retried by a later call.
  bool init() {
    ready =
        cudaGetDevice(&device) == cudaSuccess &&
        cudaStreamCreateWithFlags(&stream, cudaStreamNonBlocking) == cudaSuccess &&
        cudaMalloc(reinterpret_cast<void**>(&d_in), kMaxLen) == cudaSuccess &&
        cudaMalloc(reinterpret_cast<void**>(&d_out), kMaxLen) == cudaSuccess &&
        cudaMalloc(reinterpret_cast<void**>(&d_tiles),
                   kMaxTiles * kMaxCols * sizeof(uint32_t)) == cudaSuccess &&
        cudaMalloc(reinterpret_cast<void**>(&d_invalid), sizeof(uint32_t)) == cudaSuccess &&
        cudaHostAlloc(reinterpret_cast<void**>(&h_stage), kMaxLen, cudaHostAllocDefault) ==
            cudaSuccess &&
        cudaHostAlloc(reinterpret_cast<void**>(&h_invalid), sizeof(uint32_t),
                      cudaHostAllocDefault) == cudaSuccess;
    if (!ready) free_partial();
    return ready;
  }

  // Only after a failed init, when nothing has been queued on the stream.
  void free_partial() {
    if (stream) cudaStreamDestroy(stream);
    if (d_in) cudaFree(d_in);
    if (d_out) cudaFree(d_out);
    if (d_tiles) cudaFree(d_tiles);
    if (d_invalid) cudaFree(d_invalid);
    if (h_stage) cudaFreeHost(h_stage);
    if (h_invalid) cudaFreeHost(h_invalid);
    *this = Slot();
  }
};

// Fixed set of slots; callers beyond kSlots wait for one to be released.
class Pool {
 public:
  int acquire() {
    std::unique_lock<std::mutex> lock(mutex_);
    int index = -1;
    released_.wait(lock, [&] {
      for (int i = 0; i < kSlots && index < 0; ++i)
        if (!busy_[i]) index = i;
      return index >= 0;
    });
    busy_[index] = true;
    return index;
  }

  void release(int index) {
    {
      std::lock_guard<std::mutex> lock(mutex_);
      busy_[index] = false;
    }
    released_.notify_one();
  }

  Slot& slot(int index) { return slots_[index]; }

 private:
  std::mutex mutex_;
  std::condition_variable released_;
  bool busy_[kSlots] = {};
  Slot slots_[kSlots];
};

Pool& pool() {
  static Pool* instance = new Pool();  // never destroyed, see Slot
  return *instance;
}

// Exclusive use of one slot for the duration of a call.
class Lease {
 public:
  Lease() : index_(pool().acquire()) {}
  ~Lease() { pool().release(index_); }
  Lease(const Lease&) = delete;
  Lease& operator=(const Lease&) = delete;
  Slot& slot() { return pool().slot(index_); }

 private:
  int index_;
};

// Makes the slot's device current for this thread and restores the previous one.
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

struct Request {
  const uint8_t* input;
  uint8_t* output;
  uint32_t len, width, kind, big_endian, points, decode;
};

bool valid(const Request& q) {
  if (!q.input || !q.output || q.len == 0 || q.len > kMaxLen) return false;
  if (q.kind > kTags || q.big_endian > 1 || q.decode > 1) return false;
  bool width_ok = false;
  if (q.kind == kPoints) {
    width_ok = q.width == 12 || q.width == 24;
  } else if (q.kind == kTags) {
    width_ok = q.width == 4;
  } else {
    switch (q.width) {
      case 12: case 16: case 20: case 24: case 32: width_ok = true; break;
      default: break;
    }
  }
  return width_ok && q.len % q.width == 0;
}

#define TRY_CUDA(call)                           \
  do {                                           \
    if ((call) != cudaSuccess) return kCudaFailed; \
  } while (0)

// Queues the whole call on the slot's stream: staging -> device, kernels, device ->
// staging. Returns at the first failure; the caller drains the stream either way.
int enqueue(const Request& q, Slot& s) {
  const uint32_t rows = q.len / q.width, cols = q.width / 4;
  const uint32_t word_blocks = (q.len / 4 + kThreads - 1) / kThreads;
  const cudaStream_t stream = s.stream;

  TRY_CUDA(cudaMemcpyAsync(s.d_in, s.h_stage, q.len, cudaMemcpyHostToDevice, stream));
  if (!q.decode) {
    const bool check = q.kind == kConnectivity;
    if (check) TRY_CUDA(cudaMemsetAsync(s.d_invalid, 0, sizeof(uint32_t), stream));
    encode_kernel<<<word_blocks, kThreads, 0, stream>>>(s.d_in, s.d_out, rows, cols,
                                                         q.kind != kPoints, q.big_endian,
                                                         check, q.points, s.d_invalid);
    TRY_CUDA(cudaGetLastError());
    if (check)
      TRY_CUDA(cudaMemcpyAsync(s.h_invalid, s.d_invalid, sizeof(uint32_t),
                               cudaMemcpyDeviceToHost, stream));
  } else if (q.kind == kPoints) {
    unshuffle_kernel<<<word_blocks, kThreads, 0, stream>>>(s.d_in, s.d_out, rows, cols);
    TRY_CUDA(cudaGetLastError());
  } else {
    const uint32_t tiles = (rows + kTile - 1) / kTile;
    const uint32_t* prefix = nullptr;  // a single tile needs no carry-in
    if (tiles > 1) {
      tile_reduce_kernel<<<dim3(tiles, cols), kThreads, 0, stream>>>(s.d_in, rows, s.d_tiles);
      TRY_CUDA(cudaGetLastError());
      tile_prefix_kernel<<<cols, kPrefixThreads, 0, stream>>>(s.d_tiles, tiles);
      TRY_CUDA(cudaGetLastError());
      prefix = s.d_tiles;
    }
    tile_scan_kernel<<<dim3(tiles, cols), kThreads, 0, stream>>>(s.d_in, s.d_out, rows, cols,
                                                                  prefix, q.big_endian);
    TRY_CUDA(cudaGetLastError());
  }
  TRY_CUDA(cudaMemcpyAsync(s.h_stage, s.d_out, q.len, cudaMemcpyDeviceToHost, stream));
  return kOk;
}

#undef TRY_CUDA

// Caller buffers are touched only by the two host memcpys here, never by async work.
int run(const Request& q, Slot& s) {
  (void)cudaGetLastError();  // drop a stale error left on this thread by other work
  std::memcpy(s.h_stage, q.input, q.len);
  *s.h_invalid = 0;
  const int status = enqueue(q, s);
  // Always drain, so nothing queued still uses the slot once it is released.
  const cudaError_t drained = cudaStreamSynchronize(s.stream);
  if (status != kOk) return status;
  if (drained != cudaSuccess) return kCudaFailed;
  if (*s.h_invalid != 0) return kInvalidConnectivity;
  std::memcpy(q.output, s.h_stage, q.len);  // also safe when input == output
  return kOk;
}

}  // namespace

extern "C" int talos_ugrid_v1(const uint8_t* input, uint8_t* output, uint32_t len,
                              uint32_t width, uint32_t kind, uint32_t big_endian,
                              uint32_t points, uint32_t decode) {
  try {
    const Request q{input, output, len, width, kind, big_endian, points, decode};
    if (!valid(q)) return kBadArgument;
    Lease lease;  // blocks while every slot is in use
    Slot& slot = lease.slot();
    if (!slot.ready && !slot.init()) return kSetupFailed;
    DeviceScope scope;
    if (scope.enter(slot.device) != cudaSuccess) return kCudaFailed;
    return run(q, slot);
  } catch (...) {
    return kInternal;
  }
}
