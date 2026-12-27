#include <cub/cub.cuh>
#include <cuda_runtime.h>
#include <cstdint>

using U32 = uint32_t;
using U64 = uint64_t;

struct Vertex {
    U32 x, y, z;
};
static_assert(sizeof(Vertex) == 12);

__device__ U32 ordered(U32 x) {
    return x >> 31 ? ~x : x ^ 0x80000000u;
}

__device__ U32 spread(U32 x) {
    x &= 255;
    x = (x | x << 8) & 0xf00f;
    x = (x | x << 4) & 0xc30c3;
    return (x | x << 2) & 0x249249;
}

__device__ U32 interleave(U32 x, U32 y, U32 z) {
    return (spread(x) << 2) | (spread(y) << 1) | spread(z);
}

__global__ void morton(const Vertex* input, U32* low, U64* high, U32* slots, int n) {
    const int i = blockIdx.x * blockDim.x + threadIdx.x;
    if (i >= n) return;
    const auto v = input[i];
    const U32 x = ordered(v.x), y = ordered(v.y), z = ordered(v.z);
    const U32 a = interleave(x, y, z);
    const U32 b = interleave(x >> 8, y >> 8, z >> 8);
    const U64 c = interleave(x >> 16, y >> 16, z >> 16);
    const U64 d = interleave(x >> 24, y >> 24, z >> 24);
    low[i] = a | (b << 24);
    high[i] = (b >> 8) | (c << 16) | (d << 40);
    slots[i] = i;
}

__global__ void gather(const U64* high, const U32* indices, U64* output, int n) {
    const int i = blockIdx.x * blockDim.x + threadIdx.x;
    if (i < n) output[i] = high[indices[i]];
}

__global__ void distinct(const Vertex* input, const U32* slots, U32* flags, int n) {
    const int i = blockIdx.x * blockDim.x + threadIdx.x;
    if (i >= n) return;
    const auto a = input[slots[i]];
    const auto b = input[slots[i > 0 ? i - 1 : 0]];
    flags[i] = i == 0 || a.x != b.x || a.y != b.y || a.z != b.z;
}

__global__ void invert(const Vertex* input, const U32* slots, const U32* counts,
                       U32* ranks, Vertex* dictionary, int n) {
    const int i = blockIdx.x * blockDim.x + threadIdx.x;
    if (i >= n) return;
    const U32 rank = counts[i] - 1;
    const U32 slot = slots[i];
    ranks[slot] = rank;
    if (!i || counts[i] != counts[i - 1]) dictionary[rank] = input[slot];
}

__device__ U64 packed(U32 a, U32 b, U32 c) {
    return (U64(a) << 42) | (U64(b) << 21) | c;
}

__global__ void rotate_faces(const U32* ranks, U64* keys, U32* ids, int n) {
    const int i = blockIdx.x * blockDim.x + threadIdx.x;
    if (i >= n) return;
    const U32 a = ranks[3*i], b = ranks[3*i+1], c = ranks[3*i+2];
    const U64 x = packed(a,b,c), y = packed(b,c,a), z = packed(c,a,b);
    const U32 r = y < x && y <= z ? 1 : (z < x && z < y ? 2 : 0);
    keys[i] = r == 0 ? x : (r == 1 ? y : z);
    ids[i] = (i << 2) | r;
}

struct Arena {
    cudaStream_t stream = nullptr;
    cudaEvent_t times[5] = {};
    void* pool = nullptr;
    void* temp = nullptr;
    ~Arena() {
        if (stream) cudaStreamSynchronize(stream);
        if (temp) cudaFree(temp);
        if (pool) cudaFree(pool);
        for (auto event : times) if (event) cudaEventDestroy(event);
        if (stream) cudaStreamDestroy(stream);
    }
};

#define CUDA_OK(call) do { if ((call) != cudaSuccess) return __LINE__; } while (false)

extern "C" int rank_mesh_v1(const Vertex* input, int faces, Vertex* dictionary,
                            U64* keys, U32* ids, U32* unique, float* timings) {
    if (!input || !dictionary || !keys || !ids || !unique || !timings ||
        faces <= 0 || faces > 4000000) return -1;
    Arena arena;
    CUDA_OK(cudaStreamCreateWithFlags(&arena.stream, cudaStreamNonBlocking));
    const auto stream = arena.stream;
    for (auto& event : arena.times) CUDA_OK(cudaEventCreate(&event));
    const int n = faces * 3;
    const int grid = (n + 255) / 256;
    const size_t stride = (size_t(n) + 63) & ~size_t(63);
    CUDA_OK(cudaMalloc(&arena.pool, 16 * stride * sizeof(U32)));
    auto* high = static_cast<U64*>(arena.pool);
    auto* gathered = high + stride;
    auto* slots = reinterpret_cast<U32*>(gathered + stride);
    auto* perm = slots + stride;
    auto* low = perm + stride;
    auto* sorted_low = low + stride;
    auto* ranks = sorted_low + stride;
    auto* verts = reinterpret_cast<Vertex*>(ranks + stride);
    auto* dict = verts + stride;
    size_t bytes = 0, need = 0;
    using Sort = cub::DeviceRadixSort;
    CUDA_OK(Sort::SortPairs(nullptr, need, low, sorted_low, slots, perm, n, 0, 32, stream));
    bytes = need;
    CUDA_OK(Sort::SortPairs(nullptr, need, gathered, high, perm, slots, n, 0, 64, stream));
    if (need > bytes) bytes = need;
    CUDA_OK(cub::DeviceScan::InclusiveSum(nullptr, need, low, sorted_low, n, stream));
    if (need > bytes) bytes = need;
    CUDA_OK(Sort::SortPairs(nullptr, need, high, gathered, slots, perm, faces, 0, 63, stream));
    if (need > bytes) bytes = need;
    CUDA_OK(cudaMalloc(&arena.temp, bytes));
    CUDA_OK(cudaEventRecord(arena.times[0], stream));
    CUDA_OK(cudaMemcpyAsync(verts, input, n * sizeof(Vertex), cudaMemcpyHostToDevice, stream));
    CUDA_OK(cudaEventRecord(arena.times[1], stream));
    morton<<<grid, 256, 0, stream>>>(verts, low, high, slots, n);
    need = bytes;
    CUDA_OK(Sort::SortPairs(arena.temp, need, low, sorted_low, slots, perm, n, 0, 32, stream));
    gather<<<grid, 256, 0, stream>>>(high, perm, gathered, n);
    need = bytes;
    CUDA_OK(Sort::SortPairs(arena.temp, need, gathered, high, perm, slots, n, 0, 64, stream));
    distinct<<<grid, 256, 0, stream>>>(verts, slots, low, n);
    need = bytes;
    CUDA_OK(cub::DeviceScan::InclusiveSum(arena.temp, need, low, sorted_low, n, stream));
    invert<<<grid, 256, 0, stream>>>(verts, slots, sorted_low, ranks, dict, n);
    CUDA_OK(cudaMemcpyAsync(unique, sorted_low + n - 1, 4, cudaMemcpyDeviceToHost, stream));
    CUDA_OK(cudaStreamSynchronize(stream));
    if (!*unique || *unique > (1u << 21) || *unique > U32(n)) return -2;
    CUDA_OK(cudaEventRecord(arena.times[2], stream));
    rotate_faces<<<(faces+255)/256, 256, 0, stream>>>(ranks, high, slots, faces);
    need = bytes;
    CUDA_OK(Sort::SortPairs(arena.temp, need, high, gathered, slots, perm, faces, 0, 63, stream));
    CUDA_OK(cudaEventRecord(arena.times[3], stream));
    CUDA_OK(cudaMemcpyAsync(dictionary, dict, *unique * sizeof(Vertex), cudaMemcpyDeviceToHost, stream));
    CUDA_OK(cudaMemcpyAsync(keys, gathered, faces * sizeof(U64), cudaMemcpyDeviceToHost, stream));
    CUDA_OK(cudaMemcpyAsync(ids, perm, faces * sizeof(U32), cudaMemcpyDeviceToHost, stream));
    CUDA_OK(cudaEventRecord(arena.times[4], stream));
    CUDA_OK(cudaStreamSynchronize(stream));
    CUDA_OK(cudaGetLastError());
    for (int i = 0; i < 4; ++i) {
        CUDA_OK(cudaEventElapsedTime(timings + i, arena.times[i], arena.times[i + 1]));
    }
    return 0;
}
