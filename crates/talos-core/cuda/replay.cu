// Device-resident reconstruction of the existing TPMDLT01 face blocks.
// The CPU owns framing, compression, hashing and ordered file publication.
#include <condition_variable>
#include <cstdint>
#include <memory>
#include <mutex>

#include <cuda_runtime.h>
#include <cub/block/block_scan.cuh>

namespace {
constexpr uint32_t none = UINT32_MAX;
constexpr uint32_t max_faces = 65536, max_words = 1u << 20;
constexpr int threads = 256, slots = 4;
static_assert(threads * threads == max_faces);
static_assert(sizeof(size_t) == 8);

struct Base {
  const uint32_t *offsets, *labels, *owner, *neighbour, *vertex_inverse, *cell_inverse;
  uint32_t faces, label_count, internal, points, cells;
};

// Each incident cell is either absolute or relative to the previous face.
// Compose two runs in order: the right run inherits the left endpoint only
// if it has not seen an absolute predictor. Bits 0 and 1 track the two lists.
struct Step {
  uint32_t ends, literals, owner, neighbour, inherit;
};
__device__ constexpr Step identity() { return {0, 0, 0, 0, 3}; }

struct Compose {
  __host__ __device__ Step operator()(const Step& a, const Step& b) const {
    // Saturating lengths retain overflow evidence on corrupt blocks. In
    // contrast, cell arithmetic must wrap exactly as Rust wrapping_add.
    const uint32_t e = a.ends + b.ends, l = a.literals + b.literals;
    return {e > max_words ? max_words + 1 : e, l > max_words ? max_words + 1 : l,
            b.owner + ((b.inherit & 1) ? a.owner : 0),
            b.neighbour + ((b.inherit & 2) ? a.neighbour : 0), a.inherit & b.inherit};
  }
};
using Scan = cub::BlockScan<Step, threads>;

struct Result {
  uint32_t invalid, words;
};

// Each stream owns its buffers. The emit kernel reuses codes and residuals
// for output after the scan has consumed them. No allocation per block.
struct Batch {
  uint32_t map[max_faces], codes[max_faces], owner[max_faces], neighbour[max_faces];
  uint32_t literals[max_words], labels[max_words];
  Step local[max_faces], prefix[threads];
  uint32_t bad_input;
  Result result;
};

__device__ bool predictor(Base b, Batch* p, uint32_t i, uint32_t ni, Step& s) {
  const uint32_t old = p->map[i], code = p->codes[i];
  s.owner = p->owner[i];
  if (i < ni) s.neighbour = p->neighbour[i];
  if (old == none) {
    if (code < 3 || code > max_words) return false;
    s.ends = s.literals = code;
    return true;
  }
  if (old >= b.faces) return false;
  const uint32_t first = b.offsets[old], end = b.offsets[old + 1];
  if (first > end || end > b.label_count || end - first < 3 || end - first > max_words ||
      (code >> 1) >= end - first) return false;
  s.ends = end - first;
  const uint32_t own = b.owner[old], nei = old < b.internal ? b.neighbour[old] : none;
  if (own >= b.cells || (old < b.internal && nei >= b.cells)) return false;
  const uint32_t a = b.cell_inverse[own], z = nei == none ? none : b.cell_inverse[nei];
  if (a != none || z != none) {
    s.inherit = 2;
    s.owner += min(a, z);  // NONE sorts after any valid cell
    if (a != none && z != none) {
      s.inherit = 0;
      s.neighbour += max(a, z);
    }
  }
  return true;
}

__global__ void scan_faces(Base b, Batch* p, uint32_t n, uint32_t ni) {
  __shared__ Scan::TempStorage temp;
  const uint32_t i = blockIdx.x * threads + threadIdx.x;
  Step value = identity();
  if (i < n && !predictor(b, p, i, ni, value)) {
    atomicOr(&p->bad_input, 1u);
    value = identity();
  }
  Scan(temp).InclusiveScan(value, value, Compose{});
  if (i < n) p->local[i] = value;
  if (threadIdx.x == threads - 1) p->prefix[blockIdx.x] = value;
}

__global__ void scan_tiles(Batch* p, uint32_t tiles) {
  __shared__ Scan::TempStorage temp;
  const uint32_t i = threadIdx.x;
  Step value = i < tiles ? p->prefix[i] : identity();
  Scan(temp).ExclusiveScan(value, value, identity(), Compose{});
  if (i < tiles) p->prefix[i] = value;
}

__global__ void emit(Base b, Batch* p, uint32_t n, uint32_t ni, uint32_t literal_count,
                     uint32_t target_points, uint32_t target_cells) {
  const uint32_t i = blockIdx.x * threads + threadIdx.x;
  if (i >= n || p->bad_input) return;
  const Step prefix = p->prefix[blockIdx.x];
  const Step at = Compose{}(prefix, p->local[i]);
  const uint32_t start = threadIdx.x ? Compose{}(prefix, p->local[i - 1]).ends : prefix.ends;
  if (at.ends > max_words || at.literals > literal_count || at.owner >= target_cells ||
      (i < ni && (at.neighbour >= target_cells || at.neighbour == at.owner)) ||
      (i == n - 1 && at.literals != literal_count)) {
    atomicOr(&p->result.invalid, 1u);
    return;
  }
  const uint32_t old = p->map[i], code = p->codes[i], arity = at.ends - start;
  for (uint32_t j = 0; j < arity; ++j) {
    uint32_t vertex = none;
    if (old == none) {
      vertex = p->literals[at.literals - arity + j];
    } else {
      uint32_t pos = (code >> 1) + ((code & 1) ? arity - j : j);
      if (pos >= arity) pos -= arity;
      const uint32_t old_vertex = b.labels[b.offsets[old] + pos];
      if (old_vertex < b.points) vertex = b.vertex_inverse[old_vertex];
    }
    if (vertex >= target_points) {
      atomicOr(&p->result.invalid, 1u);
      return;
    }
    p->labels[start + j] = vertex;
  }
  p->codes[i] = at.ends;
  p->owner[i] = at.owner;
  if (i < ni) p->neighbour[i] = at.neighbour;
  if (i == n - 1) p->result.words = at.ends;
}

struct Device {
  int previous = -1;
  bool select(int id) {
    int current;
    if (cudaGetDevice(&current) != cudaSuccess) return false;
    if (current == id) return true;
    if (cudaSetDevice(id) != cudaSuccess) return false;
    previous = current;
    return true;
  }
  ~Device() { if (previous >= 0) cudaSetDevice(previous); }
};

struct Context {
  Base base{};
  int device = -1;
  uint32_t* memory = nullptr;
  Batch* batches = nullptr;
  cudaStream_t streams[slots]{};
  std::mutex lock;
  std::condition_variable ready;
  bool busy[slots]{};

  ~Context() {
    Device scope;
    if (device < 0 || !scope.select(device)) return;
    for (auto stream : streams) {
      if (stream) {
        cudaStreamSynchronize(stream);
        cudaStreamDestroy(stream);
      }
    }
    if (memory) cudaFree(memory);
  }
};

struct Lease {
  Context& ctx;
  int index = 0;
  explicit Lease(Context& c) : ctx(c) {
    std::unique_lock<std::mutex> guard(ctx.lock);
    ctx.ready.wait(guard, [&] {
      for (index = 0; index < slots; ++index) if (!ctx.busy[index]) return true;
      return false;
    });
    ctx.busy[index] = true;
  }
  ~Lease() {
    std::lock_guard<std::mutex> guard(ctx.lock);
    ctx.busy[index] = false;
    ctx.ready.notify_one();
  }
};

// On an enqueue failure still drain every pending copy before the host
// slices, stack variables or device slot can be reused.
struct Drain {
  cudaStream_t stream;
  ~Drain() { if (stream) cudaStreamSynchronize(stream); }
};
}  // namespace

extern "C" void* talos_replay_open_v1(
    const uint8_t* offsets, const uint8_t* labels, const uint8_t* owner, const uint8_t* neighbour,
    uint32_t faces, uint32_t label_count, uint32_t internal, const uint32_t* vertex_inverse,
    uint32_t base_points, const uint32_t* cell_inverse, uint32_t base_cells) {
  try {
    if (!faces || !offsets || !labels || !owner || (internal && !neighbour) || internal > faces ||
        !vertex_inverse || !cell_inverse || !base_points || !base_cells) return nullptr;
    auto ctx = std::make_unique<Context>();
    size_t available, total;
    if (cudaGetDevice(&ctx->device) != cudaSuccess ||
        cudaMemGetInfo(&available, &total) != cudaSuccess) return nullptr;
    const size_t words = 2 * size_t(faces) + 1 + label_count + internal + base_points + base_cells;
    const size_t bytes = words * 4 + slots * sizeof(Batch);
    if (bytes + (256u << 20) > available || cudaMalloc(&ctx->memory, bytes) != cudaSuccess)
      return nullptr;
    for (auto& stream : ctx->streams)
      if (cudaStreamCreateWithFlags(&stream, cudaStreamNonBlocking) != cudaSuccess) return nullptr;
    auto cursor = ctx->memory;
    auto upload = [&](const uint32_t*& dst, const void* src, size_t count) {
      uint32_t* buffer = cursor;
      dst = buffer;
      cursor += count;
      return !count || cudaMemcpyAsync(buffer, src, 4 * count, cudaMemcpyHostToDevice,
                                       ctx->streams[0]) == cudaSuccess;
    };
    Base& b = ctx->base;
    b.faces = faces;
    b.label_count = label_count;
    b.internal = internal;
    b.points = base_points;
    b.cells = base_cells;
    if (!upload(b.offsets, offsets, size_t(faces) + 1) || !upload(b.labels, labels, label_count) ||
        !upload(b.owner, owner, faces) || !upload(b.neighbour, neighbour, internal) ||
        !upload(b.vertex_inverse, vertex_inverse, base_points) ||
        !upload(b.cell_inverse, cell_inverse, base_cells) ||
        cudaStreamSynchronize(ctx->streams[0]) != cudaSuccess) return nullptr;
    static_assert(alignof(Batch) == alignof(uint32_t));
    ctx->batches = reinterpret_cast<Batch*>(cursor);
    return ctx.release();
  } catch (...) { return nullptr; }
}

extern "C" void talos_replay_close_v1(void* ctx) { delete static_cast<Context*>(ctx); }

extern "C" int talos_replay_block_v1(
    void* raw, const uint32_t* face_map, const uint32_t* codes, const uint32_t* literals,
    const uint32_t* owner_delta, const uint32_t* neighbour_delta, uint32_t n,
    uint32_t literal_count, uint32_t ni, uint32_t target_points, uint32_t target_cells,
    uint32_t* output_ends, uint32_t* output_labels, uint32_t* output_owner,
    uint32_t* output_neighbour) {
  if (!raw || !n || n > max_faces || ni > n || literal_count > max_words || !face_map || !codes ||
      !owner_delta || (literal_count && !literals) || (ni && (!neighbour_delta || !output_neighbour)) ||
      !output_ends || !output_labels || !output_owner) return -1;
  try {
    auto& ctx = *static_cast<Context*>(raw);
    Device scope;
    if (!scope.select(ctx.device)) return -2;
    Lease lease(ctx);
    auto stream = ctx.streams[lease.index];
    Batch* p = ctx.batches + lease.index;
    uint32_t bad = 0;
    Result result{};
    Drain guard{stream};
    auto copy = [&](uint32_t* dst, const uint32_t* src, size_t count, cudaMemcpyKind kind) {
      return !count || cudaMemcpyAsync(dst, src, 4 * count, kind, stream) == cudaSuccess;
    };
    constexpr auto in = cudaMemcpyHostToDevice, out = cudaMemcpyDeviceToHost;
    if (cudaMemsetAsync(&p->bad_input, 0, sizeof(uint32_t), stream) != cudaSuccess ||
        cudaMemsetAsync(&p->result, 0, sizeof(Result), stream) != cudaSuccess ||
        !copy(p->map, face_map, n, in) || !copy(p->codes, codes, n, in) ||
        !copy(p->literals, literals, literal_count, in) ||
        !copy(p->owner, owner_delta, n, in) || !copy(p->neighbour, neighbour_delta, ni, in))
      return -2;
    const uint32_t tiles = (n + threads - 1) / threads;
    scan_faces<<<tiles, threads, 0, stream>>>(ctx.base, p, n, ni);
    if (cudaGetLastError() != cudaSuccess) return -2;
    scan_tiles<<<1, threads, 0, stream>>>(p, tiles);
    if (cudaGetLastError() != cudaSuccess) return -2;
    emit<<<tiles, threads, 0, stream>>>(ctx.base, p, n, ni, literal_count, target_points, target_cells);
    if (cudaGetLastError() != cudaSuccess || !copy(&bad, &p->bad_input, 1, out) ||
        cudaMemcpyAsync(&result, &p->result, sizeof(Result), out, stream) != cudaSuccess ||
        cudaStreamSynchronize(stream) != cudaSuccess) return -2;
    if (bad || result.invalid || !result.words || result.words > max_words) return -3;
    if (!copy(output_ends, p->codes, n, out) || !copy(output_labels, p->labels, result.words, out) ||
        !copy(output_owner, p->owner, n, out) || !copy(output_neighbour, p->neighbour, ni, out))
      return -2;
    const auto status = cudaStreamSynchronize(stream);
    guard.stream = nullptr;
    return status == cudaSuccess ? 0 : -2;
  } catch (...) { return -4; }
}
