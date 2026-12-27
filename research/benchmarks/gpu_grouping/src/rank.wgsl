@group(0) @binding(7) var<storage, read_write> table: array<atomic<u32>>;

fn raw(slot: u32) -> vec3u {
    let i = slot * 3u;
    return vec3u(vertices[i], vertices[i+1u], vertices[i+2u]);
}

fn bucket(v: vec3u) -> u32 {
    var h = (v.x * 73856093u) ^ (v.y * 19349663u) ^ (v.z * 83492791u);
    h = (h ^ (h >> 16u)) * 0x7feb352du;
    h = (h ^ (h >> 15u)) * 0x846ca68bu;
    return h ^ (h >> 16u);
}

@compute @workgroup_size(256)
fn weld(@builtin(global_invocation_id) gid: vec3u) {
    let i = gid.x;
    if i >= arrayLength(&output_ids) { return; }
    let v = raw(i);
    let mask = arrayLength(&table) - 2u;
    var pos = bucket(v) & mask;
    loop {
        let claim = atomicCompareExchangeWeak(&table[1u + pos], 0u, i + 1u);
        if claim.exchanged {
            let unique = atomicAdd(&table[0], 1u);
            let k = morton(i * 3u);
            ids[unique] = unique;
            keys[3u*unique] = k.x;
            keys[3u*unique+1u] = k.y;
            keys[3u*unique+2u] = k.z;
            ranks[unique] = i;
            output_ids[i] = i;
            return;
        }
        if claim.old_value != 0u {
            let earlier = claim.old_value - 1u;
            if all(raw(earlier) == v) {
                output_ids[i] = earlier;
                return;
            }
            pos = (pos + 1u) & mask;
        }
    }
}

@compute @workgroup_size(256)
fn invert(@builtin(global_invocation_id) gid: vec3u) {
    let i = gid.x;
    if i >= arrayLength(&ids) { return; }
    let slot = ranks[ids[i]];
    let v = raw(slot);
    output_ids[slot] = i;
    keys[3u*i] = v.x;
    keys[3u*i+1u] = v.y;
    keys[3u*i+2u] = v.z;
}

@compute @workgroup_size(256)
fn rotate_faces(@builtin(global_invocation_id) gid: vec3u) {
    let i = gid.x;
    if i >= arrayLength(&ids) { return; }
    let a = ranks[output_ids[i*3u]];
    let b = ranks[output_ids[i*3u+1u]];
    let c = ranks[output_ids[i*3u+2u]];
    let v = array(a,b,c);
    var rot = 0u;
    for (var r = 1u; r < 3u; r++) {
        if v[r] < v[rot] || (v[r] == v[rot] && v[(r+1u)%3u] < v[(rot+1u)%3u]) {
            rot = r;
        }
    }
    let x = v[rot];
    let y = v[(rot+1u)%3u];
    let z = v[(rot+2u)%3u];
    keys[2u*i] = (y << 21u) | z;
    keys[2u*i+1u] = (x << 10u) | (y >> 11u);
    ids[i] = (i << 2u) | rot;
}

@compute @workgroup_size(256)
fn gather_faces(@builtin(global_invocation_id) gid: vec3u) {
    let i = gid.x;
    if i >= arrayLength(&ids) { return; }
    let j = ids[i] >> 2u;
    output_ids[i*2u] = keys[j*2u];
    output_ids[i*2u+1u] = keys[j*2u+1u];
}
