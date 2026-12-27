@group(0) @binding(0) var<storage, read> vertices: array<u32>;
@group(0) @binding(1) var<storage, read_write> keys: array<u32>;
@group(0) @binding(2) var<storage, read_write> ids: array<u32>;
@group(0) @binding(3) var<storage, read_write> output_ids: array<u32>;
@group(0) @binding(4) var<storage, read_write> offsets: array<u32>;
@group(0) @binding(5) var<storage, read_write> ranks: array<u32>;
@group(0) @binding(6) var<uniform> shift: u32;

fn ordered(bits: u32) -> u32 {
    return select(bits | 0x80000000u, ~bits, bits >= 0x80000000u);
}

fn spread(byte: u32) -> u32 {
    var v = byte & 255u;
    v = (v | (v << 8u)) & 0x0000f00fu;
    v = (v | (v << 4u)) & 0x000c30c3u;
    return (v | (v << 2u)) & 0x00249249u;
}

fn interleave(x: u32, y: u32, z: u32) -> u32 {
    return (spread(x) << 2u) | (spread(y) << 1u) | spread(z);
}

fn morton(i: u32) -> vec3u {
    let x = ordered(vertices[i]);
    let y = ordered(vertices[i + 1u]);
    let z = ordered(vertices[i + 2u]);
    let a = interleave(x, y, z);
    let b = interleave(x >> 8u, y >> 8u, z >> 8u);
    let c = interleave(x >> 16u, y >> 16u, z >> 16u);
    let d = interleave(x >> 24u, y >> 24u, z >> 24u);
    return vec3u(a | (b << 24u), (b >> 8u) | (c << 16u), (c >> 16u) | (d << 8u));
}

fn less(a: vec3u, b: vec3u) -> bool {
    if a.z != b.z { return a.z < b.z; }
    if a.y != b.y { return a.y < b.y; }
    return a.x < b.x;
}

@compute @workgroup_size(256)
fn canonical(@builtin(global_invocation_id) gid: vec3u) {
    let i = gid.x;
    if i >= arrayLength(&ids) { return; }
    let v = array(morton(i * 9u), morton(i * 9u + 3u), morton(i * 9u + 6u));
    var rot = 0u;
    for (var r = 1u; r < 3u; r++) {
        if less(v[r], v[rot]) || (all(v[r] == v[rot]) && less(v[(r+1u)%3u], v[(rot+1u)%3u])) {
            rot = r;
        }
    }
    for (var j = 0u; j < 3u; j++) {
        let k = v[(rot + j) % 3u];
        keys[9u*i + j*3u] = k.x;
        keys[9u*i + j*3u + 1u] = k.y;
        keys[9u*i + j*3u + 2u] = k.z;
    }
    ids[i] = i | (rot << 30u);
}

var<workgroup> masks: array<atomic<u32>, 128>;

@compute @workgroup_size(256)
fn histogram(@builtin(global_invocation_id) gid: vec3u,
             @builtin(local_invocation_index) lane: u32,
             @builtin(workgroup_id) group: vec3u,
             @builtin(num_workgroups) groups: vec3u) {
    let i = gid.x;
    let valid = i < arrayLength(&ids);
    let bit = 1u << (lane % 32u);
    let word = lane / 32u;
    var digit = 0u;
    if valid {
        let id = ids[i];
        var index = 9u * (id & 0x3fffffffu);
        if shift >= 512u {
            index = 2u * (id >> 2u);
        } else if shift >= 256u {
            index = 3u * id;
        }
        digit = (keys[index + (shift % 256u) / 32u] >> (shift % 32u)) & 15u;
        atomicOr(&masks[digit * 8u + word], bit);
    }
    workgroupBarrier();
    if lane < 16u {
        var total = 0u;
        for (var j = 0u; j < 8u; j++) {
            total += countOneBits(atomicLoad(&masks[lane * 8u + j]));
        }
        offsets[lane * groups.x + group.x] = total;
    }
    if valid {
        var rank = countOneBits(atomicLoad(&masks[digit * 8u + word]) & (bit - 1u));
        for (var j = 0u; j < word; j++) {
            rank += countOneBits(atomicLoad(&masks[digit * 8u + j]));
        }
        ranks[i] = (digit << 8u) | rank;
    }
}

var<workgroup> sums: array<u32, 256>;

@compute @workgroup_size(256)
fn scan(@builtin(workgroup_id) group: vec3u,
        @builtin(subgroup_id) wave: u32,
        @builtin(subgroup_invocation_id) lane: u32,
        @builtin(subgroup_size) width: u32,
        @builtin(num_subgroups) waves: u32) {
    let n = (arrayLength(&ids) + 255u) / 256u;
    let block = (n + 255u) / 256u;
    let start = (wave * width + lane) * block;
    let end = min(n, start + block);
    let base = group.x * n;
    var count = 0u;
    for (var j = start; j < end; j++) {
        count += offsets[base + j];
    }
    let prior = subgroupExclusiveAdd(count);
    let total = subgroupAdd(count);
    if lane == 0u { sums[wave] = total; }
    workgroupBarrier();
    if wave == 0u && lane == 0u {
        var acc = 0u;
        for (var j = 0u; j < waves; j++) {
            let value = sums[j];
            sums[j] = acc;
            acc += value;
        }
        offsets[16u * n + group.x] = acc;
    }
    workgroupBarrier();
    var pos = sums[wave] + prior;
    for (var j = start; j < end; j++) {
        let value = offsets[base + j];
        offsets[base + j] = pos;
        pos += value;
    }
}

@compute @workgroup_size(256)
fn scatter(@builtin(global_invocation_id) gid: vec3u,
           @builtin(workgroup_id) group: vec3u,
           @builtin(num_workgroups) groups: vec3u) {
    let i = gid.x;
    if i >= arrayLength(&ids) { return; }
    let rank = ranks[i];
    let digit = rank >> 8u;
    var pos = offsets[digit * groups.x + group.x] + (rank & 255u);
    for (var j = 0u; j < digit; j++) {
        pos += offsets[16u * groups.x + j];
    }
    output_ids[pos] = ids[i];
}
