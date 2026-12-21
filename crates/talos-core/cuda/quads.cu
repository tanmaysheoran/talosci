// Exact quadrilateral face matching on the GPU (opt-in).
//
// talos_quads_v1 gives every target face the baseline face that src/polymesh/face_match.rs
// publishes for it when both are quadrilaterals, and that pair's payload::face_code:
//   * A quad's key is face_match::canonical_cycle of its labels: rotate to the smallest,
//     then walk towards its smaller neighbour. Quads equal up to rotation and reversal share
//     a key and no other permutation does. No key of another arity equals a quad's, so quads
//     match independently of every other face.
//   * Every base quad has a key. A target quad has one only when vertex_map pairs all four
//     of its vertices; it is made of the mapped baseline labels.
//   * A target is published only when its key belongs to exactly one base face and exactly
//     one target face (face_match::classify). Its code is payload::face_code: the base
//     position of the first mapped target vertex, shifted left by one, plus 1 when reversed.
// Every other target face (nonquad, unpaired, unmatched, ambiguous or duplicated) gets
// face_map UINT32_MAX and code 255. Rust matches nonquads itself.
//
// All pointers are host pointers. Inputs are raw little-endian u32 words at any alignment:
// offsets bo[nb + 1] and to[nt + 1], labels bl[nbl] and tl[ntl], and vertex_map[tp] (target
// vertex -> baseline vertex or UINT32_MAX, injective, checked by Rust). Outputs face_map[nt]
// and codes[nt] are written only on success, except that a failing final copy may leave them
// partly written. Nothing is touched after the call returns.
//
// The call fails, so that Rust reruns the CPU matcher and reports the error, on whatever
// face_match rejects among these faces: offsets that do not start at 0, end at the label
// count and give every face at least three labels; or a quad, base or target, paired or not,
// with a label out of range or repeated. It also fails on a mapped label outside the base or
// a repeated one. Labels of nonquads are left to Rust.
//
// Returns 0 on success or a negative code below; Rust then matches every face on the CPU.
//
// Device memory: one allocation on the caller's current device, preflighted against free
// memory less kReserve:
//   4 (nb + 1) + 4 nbl + 4 (nt + 1) + 4 ntl + 4 tp   raw inputs, each copied once
//   5 nt + nb / 4                                    face map, codes, 2 claim bits per base face
//   4 cap                                            table, cap 2 nb + 1, at least 1.5 nb + 1
// That is about 11.3 GB (10.5 GiB) for the 204M/208M-face DrivAer pair.
//
// Three kernels, with no synchronisation between blocks inside any of them:
//   build    validate every base face, then insert each base quad's face id into an
//            open-addressing table with atomicCAS, probing linearly from a 64-bit hash of
//            its key. A probe is a hit only after rereading the stored face and comparing
//            whole canonical cycles, never on the hash. An equal key sets the slot's top bit:
//            duplicated base key.
//   query    validate every target face; look up each paired quad's key the same way, record
//            a unique base face and its code, and set that base face's claim bits (claimed,
//            claimed again) with atomicOr.
//   release  clear every target whose base face was claimed more than once.
// Every key is stored within kMaxProbe slots of its home or the build fails (kOverflow), so
// a lookup that probes that far without a hit is a definite miss. The table layout depends
// on thread timing, but the outputs do not. Calls are serialised: each one holds most of the
// device until it returns.
//
// Build: nvcc -O3 -std=c++17 --fmad=false -arch=native --shared -Xcompiler -fPIC

#include <algorithm>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <mutex>

#include <cuda_runtime.h>

#if !defined(__BYTE_ORDER__) || __BYTE_ORDER__ != __ORDER_LITTLE_ENDIAN__
#error "talos_quads_v1 reads raw little-endian words in place"
#endif
static_assert(sizeof(size_t) == 8, "byte counts above 4 GB need a 64-bit size_t");

namespace {

constexpr int kOk = 0;
constexpr int kBadArgument = -1;
constexpr int kBadInput = -2;
constexpr int kCudaFailed = -3;
constexpr int kInternal = -4;
constexpr int kNoMemory = -5;
constexpr int kOverflow = -6;

constexpr uint32_t kNone = 0xffffffffu;
constexpr uint32_t kDuplicate = 0x80000000u;
constexpr uint32_t kFaceBits = 0x7fffffffu;
constexpr uint32_t kMaxFaces = 0x7fffffffu;
constexpr uint8_t kNoCode = 255;

constexpr uint32_t kMaxProbe = 1024;
constexpr int kThreads = 256;
constexpr int kBlocksPerSm = 32;
constexpr size_t kAlign = 256;
constexpr uint64_t kReserve = uint64_t(384) << 20;

constexpr uint32_t kFlagOffsets = 1, kFlagLabels = 2, kFlagMap = 4, kFlagOverflow = 8;


struct Quad {
  uint32_t a, b, c, d;
};

struct Faces {
  const uint32_t* offsets;
  const uint32_t* labels;
  uint32_t count, label_count, points;
};

struct Table {
  uint32_t* slots;
  uint64_t cap;
  uint32_t limit;
};

struct Claims {
  uint32_t* once;
  uint32_t* again;
};

__device__ __forceinline__ uint32_t lesser(uint32_t x, uint32_t y) { return x < y ? x : y; }

__device__ __forceinline__ bool same(const Quad& x, const Quad& y) {
  return x.a == y.a && x.b == y.b && x.c == y.c && x.d == y.d;
}

__device__ __forceinline__ bool valid(const Quad& q, uint32_t points) {
  return q.a < points && q.b < points && q.c < points && q.d < points && q.a != q.b &&
         q.a != q.c && q.a != q.d && q.b != q.c && q.b != q.d && q.c != q.d;
}

__device__ __forceinline__ Quad canonical(Quad q) {
  const uint32_t low = lesser(lesser(q.a, q.b), lesser(q.c, q.d));
  if (q.b == low) {
    q = Quad{q.b, q.c, q.d, q.a};
  } else if (q.c == low) {
    q = Quad{q.c, q.d, q.a, q.b};
  } else if (q.d == low) {
    q = Quad{q.d, q.a, q.b, q.c};
  }
  return q.d < q.b ? Quad{q.a, q.d, q.c, q.b} : q;
}

__device__ __forceinline__ uint64_t mix(uint64_t x) {
  x ^= x >> 33;
  x *= 0xff51afd7ed558ccdull;
  x ^= x >> 33;
  x *= 0xc4ceb9fe1a85ec53ull;
  return x ^ (x >> 33);
}

__device__ __forceinline__ uint64_t home(const Quad& k, uint64_t cap) {
  const uint64_t h = mix((uint64_t(k.a) << 32 | k.b) ^ mix(uint64_t(k.c) << 32 | k.d));
  return __umul64hi(h, cap);
}

__device__ __forceinline__ bool face_range(const Faces& f, uint32_t i, uint32_t& start,
                                           uint32_t& arity) {
  start = __ldg(f.offsets + i);
  const uint32_t end = __ldg(f.offsets + i + 1);
  arity = end - start;
  return start <= end && end <= f.label_count && arity >= 3;
}

__device__ __forceinline__ Quad quad_at(const uint32_t* labels, uint32_t start) {
  const uint32_t* p = labels + start;
  return Quad{__ldg(p), __ldg(p + 1), __ldg(p + 2), __ldg(p + 3)};
}

__device__ __forceinline__ Quad base_quad(const Faces& base, uint32_t face) {
  return quad_at(base.labels, __ldg(base.offsets + face));
}

__device__ __forceinline__ uint8_t face_code(const Quad& base, uint32_t first, uint32_t second) {
  uint32_t start = 3, next = base.a;
  if (base.a == first) {
    start = 0;
    next = base.b;
  } else if (base.b == first) {
    start = 1;
    next = base.c;
  } else if (base.c == first) {
    start = 2;
    next = base.d;
  }
  return uint8_t(start << 1 | (next != second ? 1u : 0u));
}

__device__ __forceinline__ uint32_t find(const Faces& base, const Table& table, const Quad& key,
                                         Quad& found) {
  uint64_t slot = home(key, table.cap);
  for (uint32_t probe = 0; probe < table.limit; ++probe) {
    const uint32_t held = __ldg(table.slots + slot);
    if (held == kNone) break;
    found = base_quad(base, held & kFaceBits);
    if (same(canonical(found), key)) return held;
    if (++slot == table.cap) slot = 0;
  }
  return kNone;
}

__device__ __forceinline__ void claim(const Claims& claims, uint32_t face) {
  const uint32_t word = face >> 5, bit = 1u << (face & 31);
  if (atomicOr(claims.once + word, bit) & bit) atomicOr(claims.again + word, bit);
}

__global__ void __launch_bounds__(kThreads)
quads_build(Faces base, Table table, uint32_t* status) {
  const uint32_t stride = gridDim.x * blockDim.x;
  for (uint32_t i = blockIdx.x * blockDim.x + threadIdx.x; i < base.count; i += stride) {
    uint32_t start, arity;
    if (!face_range(base, i, start, arity)) {
      atomicOr(status, kFlagOffsets);
      continue;
    }
    if (arity != 4) continue;
    const Quad raw = quad_at(base.labels, start);
    if (!valid(raw, base.points)) {
      atomicOr(status, kFlagLabels);
      continue;
    }
    const Quad key = canonical(raw);
    uint64_t slot = home(key, table.cap);
    for (uint32_t probe = 1;; ++probe) {
      const uint32_t held = atomicCAS(table.slots + slot, kNone, i);
      if (held == kNone) break;
      if (same(canonical(base_quad(base, held & kFaceBits)), key)) {
        if (!(held & kDuplicate)) atomicOr(table.slots + slot, kDuplicate);
        break;
      }
      if (probe == table.limit) {
        atomicOr(status, kFlagOverflow);
        return;
      }
      if (++slot == table.cap) slot = 0;
    }
  }
}

__global__ void __launch_bounds__(kThreads)
quads_query(Faces base, Faces target, const uint32_t* __restrict__ vertex_map, Table table,
            Claims claims, uint32_t* __restrict__ face_map, uint8_t* __restrict__ codes,
            uint32_t* status) {
  const uint32_t stride = gridDim.x * blockDim.x;
  for (uint32_t i = blockIdx.x * blockDim.x + threadIdx.x; i < target.count; i += stride) {
    uint32_t match = kNone;
    uint8_t code = kNoCode;
    uint32_t start, arity;
    if (!face_range(target, i, start, arity)) {
      atomicOr(status, kFlagOffsets);
    } else if (arity == 4) {
      const Quad raw = quad_at(target.labels, start);
      if (!valid(raw, target.points)) {
        atomicOr(status, kFlagLabels);
      } else {
        const Quad mapped{__ldg(vertex_map + raw.a), __ldg(vertex_map + raw.b),
                          __ldg(vertex_map + raw.c), __ldg(vertex_map + raw.d)};
        const bool paired =
            mapped.a != kNone && mapped.b != kNone && mapped.c != kNone && mapped.d != kNone;
        if (paired && !valid(mapped, base.points)) {
          atomicOr(status, kFlagMap);
        } else if (paired) {
          Quad found{};
          const uint32_t held = find(base, table, canonical(mapped), found);
          if (held != kNone && !(held & kDuplicate)) {
            match = held;
            code = face_code(found, mapped.a, mapped.b);
            claim(claims, held);
          }
        }
      }
    }
    face_map[i] = match;
    codes[i] = code;
  }
}

__global__ void __launch_bounds__(kThreads)
quads_release(const uint32_t* __restrict__ again, uint32_t count, uint32_t* __restrict__ face_map,
              uint8_t* __restrict__ codes, const uint32_t* status) {
  if (*status) return;
  const uint32_t stride = gridDim.x * blockDim.x;
  for (uint32_t i = blockIdx.x * blockDim.x + threadIdx.x; i < count; i += stride) {
    const uint32_t face = face_map[i];
    if (face != kNone && (__ldg(again + (face >> 5)) >> (face & 31) & 1u)) {
      face_map[i] = kNone;
      codes[i] = kNoCode;
    }
  }
}


struct Args {
  const uint8_t *bo, *bl;
  uint32_t nb, nbl, bp;
  const uint8_t *to, *tl;
  uint32_t nt, ntl, tp;
  const uint8_t* vertex_map;
  uint32_t* face_map;
  uint8_t* codes;
};

uint32_t word_at(const uint8_t* bytes, uint64_t index) {
  uint32_t word;
  std::memcpy(&word, bytes + 4 * index, sizeof word);
  return word;
}

bool valid_args(const Args& a) {
  return a.nb <= kMaxFaces && a.nt <= kMaxFaces && a.bo && a.to && (a.nbl == 0 || a.bl) &&
         (a.ntl == 0 || a.tl) && (a.tp == 0 || a.vertex_map) &&
         (a.nt == 0 || (a.face_map && a.codes));
}

struct Layout {
  size_t base_offsets, base_labels, target_offsets, target_labels, vertex_map, face_map, codes,
      claims, status, table, total;
  uint64_t claim_words;
};

Layout layout(const Args& a, uint64_t cap) {
  Layout l{};
  size_t size = 0;
  const auto take = [&size](uint64_t bytes) {
    const size_t at = size;
    size += (bytes + kAlign - 1) / kAlign * kAlign;
    return at;
  };
  l.claim_words = (uint64_t(a.nb) + 31) / 32;
  l.base_offsets = take((uint64_t(a.nb) + 1) * 4);
  l.base_labels = take(uint64_t(a.nbl) * 4);
  l.target_offsets = take((uint64_t(a.nt) + 1) * 4);
  l.target_labels = take(uint64_t(a.ntl) * 4);
  l.vertex_map = take(uint64_t(a.tp) * 4);
  l.face_map = take(uint64_t(a.nt) * 4);
  l.codes = take(a.nt);
  l.claims = take(2 * l.claim_words * 4);
  l.status = take(4);
  l.table = take(cap * 4);
  l.total = size;
  return l;
}

struct Job {
  cudaStream_t streams[2] = {};
  cudaEvent_t built = nullptr;
  uint8_t* memory = nullptr;

  Job() = default;
  Job(const Job&) = delete;
  Job& operator=(const Job&) = delete;
  ~Job() {
    for (cudaStream_t s : streams)
      if (s) cudaStreamSynchronize(s);
    if (built) cudaEventDestroy(built);
    for (cudaStream_t s : streams)
      if (s) cudaStreamDestroy(s);
    if (memory) cudaFree(memory);
  }
};

std::mutex& gate() {
  static std::mutex* m = new std::mutex();
  return *m;
}

uint32_t blocks(uint32_t n, int sms) {
  const uint64_t needed = (uint64_t(n) + kThreads - 1) / kThreads;
  return uint32_t(std::min<uint64_t>(needed, uint64_t(sms) * kBlocksPerSm));
}

cudaError_t upload(void* device, const void* host, uint64_t bytes, cudaStream_t stream) {
  return bytes ? cudaMemcpyAsync(device, host, bytes, cudaMemcpyHostToDevice, stream)
               : cudaSuccess;
}

#define TRY_CUDA(call)                             \
  do {                                             \
    if ((call) != cudaSuccess) return kCudaFailed; \
  } while (0)

int match(const Args& a) {
  if (!valid_args(a)) return kBadArgument;
  if (word_at(a.bo, 0) != 0 || word_at(a.bo, a.nb) != a.nbl || word_at(a.to, 0) != 0 ||
      word_at(a.to, a.nt) != a.ntl)
    return kBadInput;
  if (a.nb == 0 && a.nt == 0) return kOk;

  std::lock_guard<std::mutex> lock(gate());
  (void)cudaGetLastError();
  int device = 0, sms = 0;
  TRY_CUDA(cudaGetDevice(&device));
  TRY_CUDA(cudaDeviceGetAttribute(&sms, cudaDevAttrMultiProcessorCount, device));
  if (sms <= 0) return kCudaFailed;

  size_t free_bytes = 0, total_bytes = 0;
  TRY_CUDA(cudaMemGetInfo(&free_bytes, &total_bytes));
  const uint64_t want = 2 * uint64_t(a.nb) + 1, least = uint64_t(a.nb) + a.nb / 2 + 1;
  const uint64_t fixed = layout(a, 0).table;
  const uint64_t budget = free_bytes > kReserve ? free_bytes - kReserve : 0;
  if (budget < fixed || (budget - fixed) / 4 < least) return kNoMemory;
  uint64_t cap = std::min<uint64_t>(want, (budget - fixed) / 4);

  uint32_t found = 0;
  Job job;
  TRY_CUDA(cudaStreamCreateWithFlags(&job.streams[0], cudaStreamNonBlocking));
  TRY_CUDA(cudaStreamCreateWithFlags(&job.streams[1], cudaStreamNonBlocking));
  TRY_CUDA(cudaEventCreateWithFlags(&job.built, cudaEventDisableTiming));
  for (;;) {
    const size_t bytes = layout(a, cap).total;
    const cudaError_t err = cudaMalloc(reinterpret_cast<void**>(&job.memory), bytes);
    if (err == cudaSuccess) break;
    job.memory = nullptr;
    (void)cudaGetLastError();
    if (err != cudaErrorMemoryAllocation) return kCudaFailed;
    if (cap == least) return kNoMemory;
    cap = least;
  }

  const Layout l = layout(a, cap);
  uint8_t* m = job.memory;
  const auto words = [m](size_t at) { return reinterpret_cast<uint32_t*>(m + at); };
  const Faces base{words(l.base_offsets), words(l.base_labels), a.nb, a.nbl, a.bp};
  const Faces target{words(l.target_offsets), words(l.target_labels), a.nt, a.ntl, a.tp};
  const Table table{words(l.table), cap, uint32_t(std::min<uint64_t>(cap, kMaxProbe))};
  const Claims claims{words(l.claims), words(l.claims) + l.claim_words};
  uint32_t* const status = words(l.status);
  uint32_t* const face_map = words(l.face_map);
  uint8_t* const codes = m + l.codes;

  const cudaStream_t build = job.streams[0], query = job.streams[1];
  TRY_CUDA(cudaMemsetAsync(status, 0, sizeof(uint32_t), build));
  TRY_CUDA(cudaMemsetAsync(table.slots, 0xff, cap * 4, build));
  if (l.claim_words) TRY_CUDA(cudaMemsetAsync(claims.once, 0, 2 * l.claim_words * 4, build));
  TRY_CUDA(upload(m + l.base_offsets, a.bo, (uint64_t(a.nb) + 1) * 4, build));
  TRY_CUDA(upload(m + l.base_labels, a.bl, uint64_t(a.nbl) * 4, build));
  if (a.nb) {
    quads_build<<<blocks(a.nb, sms), kThreads, 0, build>>>(base, table, status);
    TRY_CUDA(cudaGetLastError());
  }
  TRY_CUDA(cudaEventRecord(job.built, build));

  TRY_CUDA(upload(m + l.target_offsets, a.to, (uint64_t(a.nt) + 1) * 4, query));
  TRY_CUDA(upload(m + l.target_labels, a.tl, uint64_t(a.ntl) * 4, query));
  TRY_CUDA(upload(m + l.vertex_map, a.vertex_map, uint64_t(a.tp) * 4, query));
  TRY_CUDA(cudaStreamWaitEvent(query, job.built, 0));
  if (a.nt) {
    quads_query<<<blocks(a.nt, sms), kThreads, 0, query>>>(
        base, target, words(l.vertex_map), table, claims, face_map, codes, status);
    TRY_CUDA(cudaGetLastError());
    quads_release<<<blocks(a.nt, sms), kThreads, 0, query>>>(claims.again, a.nt, face_map, codes,
                                                             status);
    TRY_CUDA(cudaGetLastError());
  }
  TRY_CUDA(cudaMemcpyAsync(&found, status, sizeof found, cudaMemcpyDeviceToHost, query));
  TRY_CUDA(cudaStreamSynchronize(query));
  if (found & kFlagOverflow) return kOverflow;
  if (found) return kBadInput;

  if (a.nt) {
    TRY_CUDA(cudaMemcpyAsync(a.face_map, face_map, uint64_t(a.nt) * 4, cudaMemcpyDeviceToHost,
                             query));
    TRY_CUDA(cudaMemcpyAsync(a.codes, codes, a.nt, cudaMemcpyDeviceToHost, query));
    TRY_CUDA(cudaStreamSynchronize(query));
  }
  return kOk;
}

#undef TRY_CUDA

}

extern "C" int talos_quads_v1(const uint8_t* bo, const uint8_t* bl, uint32_t nb, uint32_t nbl,
                              uint32_t bp, const uint8_t* to, const uint8_t* tl, uint32_t nt,
                              uint32_t ntl, uint32_t tp, const uint8_t* vertex_map,
                              uint32_t* face_map, uint8_t* codes) {
  try {
    return match(Args{bo, bl, nb, nbl, bp, to, tl, nt, ntl, tp, vertex_map, face_map, codes});
  } catch (...) {
    return kInternal;
  }
}
