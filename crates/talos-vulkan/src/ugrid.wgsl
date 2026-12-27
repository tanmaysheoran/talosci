const POINTS: u32 = 0;
const CONNECTIVITY: u32 = 1;
const TILE_ROWS: u32 = 256;

struct Params {
    rows: u32,
    cols: u32,
    kind: u32,
    big_endian: u32,
    points: u32,
}

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var<storage, read> source: array<u32>;
@group(0) @binding(2) var<storage, read_write> result: array<u32>;
@group(0) @binding(3) var<storage, read_write> invalid: atomic<u32>;
@group(0) @binding(4) var<storage, read_write> prefixes: array<u32>;
var<workgroup> tile_scan: array<u32, TILE_ROWS>;

fn file_order(word: u32) -> u32 {
    if params.big_endian == 0 {
        return word;
    }
    return (word << 24) | ((word & 0xff00) << 8)
        | ((word >> 8) & 0xff00) | (word >> 24);
}

fn plane_byte(index: u32) -> u32 {
    let lane = index / params.rows;
    let row = index % params.rows;
    let word_index = row * params.cols + lane / 4;
    var word = source[word_index];
    if params.kind != POINTS {
        let value = file_order(word);
        if params.kind == CONNECTIVITY && lane % 4 == 0 && (value == 0 || value > params.points) {
            atomicOr(&invalid, 1);
        }
        var previous = 0u;
        if row > 0 {
            previous = file_order(source[word_index - params.cols]);
        }
        word = value - previous;
    }
    return (word >> ((lane % 4) * 8)) & 0xff;
}

fn source_byte(index: u32) -> u32 {
    return (source[index / 4] >> ((index % 4) * 8)) & 0xff;
}

fn plane_word(row: u32, col: u32) -> u32 {
    let first = (4 * col) * params.rows + row;
    return source_byte(first)
        | (source_byte(first + params.rows) << 8)
        | (source_byte(first + 2 * params.rows) << 16)
        | (source_byte(first + 3 * params.rows) << 24);
}

@compute @workgroup_size(TILE_ROWS)
fn encode(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x < params.rows * params.cols {
        let index = 4 * id.x;
        result[id.x] = plane_byte(index)
            | (plane_byte(index + 1) << 8)
            | (plane_byte(index + 2) << 16)
            | (plane_byte(index + 3) << 24);
    }
}

@compute @workgroup_size(TILE_ROWS)
fn unshuffle(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x < params.rows * params.cols {
        result[id.x] = plane_word(id.x / params.cols, id.x % params.cols);
    }
}

fn tile_count() -> u32 {
    return (params.rows + TILE_ROWS - 1) / TILE_ROWS;
}

@compute @workgroup_size(TILE_ROWS)
fn scan_tiles(
    @builtin(workgroup_id) group: vec3<u32>,
    @builtin(local_invocation_index) lane: u32,
) {
    let row = group.x * TILE_ROWS + lane;
    let col = group.y;
    var sum = 0u;
    if row < params.rows {
        sum = plane_word(row, col);
    }
    tile_scan[lane] = sum;
    workgroupBarrier();
    for (var stride = 1u; stride < TILE_ROWS; stride *= 2) {
        if lane >= stride {
            sum += tile_scan[lane - stride];
        }
        workgroupBarrier();
        tile_scan[lane] = sum;
        workgroupBarrier();
    }
    if row < params.rows {
        result[row * params.cols + col] = sum;
    }
    if lane == TILE_ROWS - 1 {
        prefixes[col * tile_count() + group.x] = sum;
    }
}

@compute @workgroup_size(1)
fn prefix_tiles(@builtin(workgroup_id) group: vec3<u32>) {
    let count = tile_count();
    let base = group.x * count;
    var sum = 0u;
    for (var tile = 0u; tile < count; tile += 1) {
        let index = base + tile;
        let total = prefixes[index];
        prefixes[index] = sum;
        sum += total;
    }
}

@compute @workgroup_size(TILE_ROWS)
fn finish_decode(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x < params.rows * params.cols {
        let tile = id.x / params.cols / TILE_ROWS;
        let col = id.x % params.cols;
        result[id.x] = file_order(result[id.x] + prefixes[col * tile_count() + tile]);
    }
}
