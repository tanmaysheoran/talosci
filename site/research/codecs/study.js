const CODECS = {
  'raw-cdc': {
    title: 'raw-cdc · Universal FastCDC byte stream',
    badges: ['Any file', 'No parent', 'Universal fallback', 'CPU'],
    summary: 'Splits files above 64 KiB using FastCDC rolling content boundaries (256 KiB min, 1 MiB target, 4 MiB max) and frames each chunk with raw (00) or Zstd-3 (01) when compression saves at least ~5%.',
    steps: [
      ['01 · Input', 'Opaque byte stream', 'Files up to 64 KiB stay in one chunk; empty files emit zero chunks.'],
      ['02 · Chunk', 'FastCDC v2020', 'Local rolling hashes resynchronize after insertions or edits.'],
      ['03 · Frame', 'BLAKE3 + Zstd-3', 'Uncompressed hash fixes chunk ID; Zstd-3 kept only on ~5% gain.'],
      ['04 · Output', 'Direct stream', 'Zero format assumptions; fallback target for every specialized codec.'],
    ],
    benchmarkTitle: 'Formula 1000 SolidWorks assembly (441 files)',
    bars: [
      { label: 'Target standalone', value: 556.23, text: '556.23 MB', win: false },
      { label: 'Incremental FastCDC', value: 329.09, text: '329.09 MB', win: true },
    ],
    fallback: 'This is the baseline. Force it for any file or OpenFOAM baseline via talos add --encoding raw-cdc PATH.',
    tradeoff: 'Excels on text, configs and multi-file CAD trees, but breaks when a single export shuffles triangle order or renumbers a CFD mesh.',
  },
  'mesh-cells-v1': {
    title: 'mesh-cells-v1 · Spatial cells for binary STL',
    badges: ['Binary STL', 'No parent', 'On by default', 'CPU · 787 MB/s decode'],
    summary: 'Maps IEEE-754 float bits to a reversible total order, sorts triangles along a 96-bit Morton curve with winding-preserving rotations, and cuts content-defined spatial cells (1,024–16,384 triangles).',
    steps: [
      ['01 · Canonicalize', 'Float bijection + Morton', 'Exact bit-order key + smallest cyclic rotation (ABC = BCA != ACB).'],
      ['02 · Segment', 'Spatial cell cuts', 'BLAKE3 mask 0x7FF on vertex A keeps distant cells identical after edits.'],
      ['03 · Separate', 'GEOM · AUX · ORD · HEAD', 'Local vertex deltas in GEOM; rotations, normals and order split out.'],
      ['04 · Verify', 'Round-trip + size gate', 'CPU checks exact content_hash; GEOM alone drives 3D previews and diffs.'],
    ],
    benchmarkTitle: 'Parametric wing_100k_c stored on disk with Zstd-3 (101,136 triangles; 50.00 B/tri raw STL)',
    bars: [
      { label: 'raw-cdc + Zstd-3', value: 4.5, text: '4.50 B/tri', win: false },
      { label: 'mesh-cells-v1 + Zstd-3', value: 1.58, text: '1.58 B/tri', win: true },
    ],
    fallback: 'Falls back to raw-cdc for ASCII STL, zero triangles, files <= 64 KiB or > 2 GiB, or when uncompressed payload does not shrink.',
    tradeoff: 'Reuses 100% of GEOM cells on shuffled re-exports and up to 98.3% on local edits, while storing ORD adds ~2.5 B/tri on randomly shuffled inputs.',
  },
  'ugrid-v1': {
    title: 'ugrid-v1 · Reversible blocks for AFLR3 volume meshes',
    badges: ['Binary .ugrid', 'No parent', 'Opt-in (codec.ugrid)', 'Optional CUDA'],
    summary: 'Reads the seven 32-bit section counts (.b8/.lb8/.b4/.lb4), splits sections on whole-record boundaries into 1 MiB blocks, byte-transposes float coordinates, and column-deltas connectivity and boundary tags.',
    steps: [
      ['01 · Parse', '28-byte header', 'Validates exact file length across points, faces, tags and volume cells.'],
      ['02 · Transform', 'Shuffle & column delta', 'Byte planes for floats; wrapping 32-bit row differences for indices.'],
      ['03 · Price', 'CPU trial decode', 'Verifies every block and compares framed bytes + layout against raw-cdc.'],
      ['04 · Persist', 'Two-pass streaming', 'Regenerates winning blocks in bounded RAM; CPU and T4 match byte for byte.'],
    ],
    benchmarkTitle: 'NASA 3D Bump-in-channel fine grid (13.8 MB, 225,280 hexes)',
    bars: [
      { label: 'FastCDC (published)', value: 3701590, text: '3,701,590 B', win: false },
      { label: 'ugrid-v1 (published)', value: 754500, text: '754,500 B', win: true },
      { label: 'FastCDC (shuffled)', value: 6272982, text: '6,272,982 B', win: false },
      { label: 'ugrid-v1 (shuffled)', value: 1380546, text: '1,380,546 B', win: true },
    ],
    fallback: 'Ambiguous plain .ugrid layouts, Fortran record variants (r8/lr8), bad labels, or ungainful blocks stay in raw-cdc.',
    tradeoff: 'Cell ordering strongly affects index compression (+83% when NASA hexes are shuffled), and first-call CUDA startup (419 ms) outweighs savings on small single-shot CLI adds.',
  },
  'polymesh-delta-v1': {
    title: 'polymesh-delta-v1 · Geometry-aware delta for OpenFOAM',
    badges: ['OpenFOAM polyMesh', 'Needs raw HEAD', 'Opt-in (codec.polymesh_delta)', 'Optional CUDA'],
    summary: 'Predicts target points, faces, owner and neighbour from a raw baseline revision in HEAD, storing exact bit-level coordinate and topology residuals verified by an independent CPU decode.',
    steps: [
      ['01 · Points', '262,144-point blocks', 'Nearest base predictor + smaller of XOR or ordered-int zigzag per block.'],
      ['02 · Pair', 'Reciprocal vertices', 'Unique forward and reverse nearest neighbor yields an injective vertex map.'],
      ['03 · Topology', 'Cycles & cell degrees', 'Disk-bucketed canonical face loops match rotations; endpoints infer cells.'],
      ['04 · Gate', 'Flat delta + CPU check', 'Independent CPU verify proves all 7,598,894,369 bytes before commit.'],
    ],
    benchmarkTitle: 'AutoCFD5 DrivAer coarse 2a -> 2b (7.60 GB, incremental new chunks)',
    bars: [
      { label: 'Original 2b files', value: 7.599, text: '7.599 GB', win: false },
      { label: 'FastCDC new chunks', value: 4.276, text: '4.276 GB', win: false },
      { label: 'polymesh-delta-v1', value: 1.345, text: '1.345 GB', win: true },
    ],
    fallback: 'Requires compatible binary 64-bit little-endian points and 32-bit labels against a raw parent in HEAD; otherwise stores via raw-cdc.',
    tradeoff: 'Cuts incremental chunk storage by 68.55% with O(1) flat parent depth, but cannot chain delta-on-delta and trades ingest time (10m 54s T4 / 14m 47s CPU) for storage.',
  },
};

const MUTATIONS = {
  'stl-shuffle': {
    title: 'Re-export an unchanged binary STL in random triangle order',
    body: 'CAD tools frequently emit the exact same 3D surface with permuted triangle lists and rotated vertices. On the 101,136-triangle wing_100k test model, canonical Morton sorting isolates the geometry from file ordering.',
    raw: ['10.77 B/tri', 'FastCDC + Zstd-3 loses chunk alignment and bloats 2.4x over canonical input.'],
    codec: ['100% GEOM cell reuse', 'mesh-cells-v1 keeps every GEOM chunk identical; total drops to 4.09 B/tri including ORD.'],
  },
  'stl-local': {
    title: 'Edit a localized wingtip region on a 300k-triangle STL',
    body: 'Because mesh-cells-v1 cuts cell boundaries on content hashes of canonical Morton-ordered vertices (mask 0x7FF), geometry outside the edited neighborhood keeps identical chunk hashes.',
    raw: ['7.92 B/tri', 'raw-cdc + Zstd-3 depends on file-offset ordering across the entire 14.31 MiB STL.'],
    codec: ['98.3% cell reuse', '58 of 59 spatial cells survive unchanged on wing_300k_c at 1.75 B/tri stored.'],
  },
  'ugrid-shuffle': {
    title: 'Shuffle all 225,280 hexahedra in NASA’s fine UGRID without moving a point',
    body: 'In NASA’s published order, 98.75% of transitions advance all eight vertex labels by +1. Breaking that order increases ugrid-v1 hexahedron frames from 1,792 B to 627,838 B while coordinate frames stay flat at 750,041 B.',
    raw: ['6,272,982 B', 'FastCDC + Zstd-3 climbs 69.5% from 3,701,590 B on the shuffled mesh.'],
    codec: ['1,380,546 B', 'ugrid-v1 still saves 78.0% over FastCDC and restores the exact shuffled byte order.'],
  },
  drivaer: {
    title: 'Add front wheel deflectors and remesh the 7.60 GB AutoCFD5 DrivAer',
    body: 'After remeshing 73.33M points and 207.96M faces, only 4.42% of coordinates matched 2a bit for bit, yet 97.85% of faces still matched topologically under reciprocal vertex pairing.',
    raw: ['2 of 5,922 chunks reused', 'FastCDC stores 4,275,757,831 new chunk bytes (4.276 GB) for revision 2b.'],
    codec: ['68.55% fewer new bytes', 'polymesh-delta-v1 stores 1,344,648,290 new bytes (1.345 GB) and restores 7,598,894,369 bytes exact.'],
  },
};

function renderCodec(key) {
  const item = CODECS[key];
  const maxVal = Math.max(...item.bars.map((b) => b.value));
  const badges = item.badges
    .map((text, idx) => `<span class="${idx === 2 ? 'badge-accent' : ''}">${text}</span>`)
    .join('');
  const steps = item.steps
    .map(
      ([num, heading, desc]) =>
        `<div class="pipeline-step"><small>${num}</small><strong>${heading}</strong><p>${desc}</p></div>`
    )
    .join('');
  const bars = item.bars
    .map(
      (b) =>
        `<div class="metric-row ${b.win ? 'is-win' : ''}"><span>${b.label}</span><i style="width:${(100 * b.value) / maxVal}%"></i><span>${b.text}</span></div>`
    )
    .join('');
  document.getElementById('codec-panel').innerHTML = `
    <div class="codec-head">
      <h3>${item.title}</h3>
      <div class="codec-badges">${badges}</div>
    </div>
    <p class="sec-p">${item.summary}</p>
    <div class="pipeline-steps">${steps}</div>
    <div class="metric-bars">
      <small>${item.benchmarkTitle}</small>
      ${bars}
    </div>
    <div class="codec-notes">
      <div><b>Fallback &amp; activation</b>${item.fallback}</div>
      <div><b>Trade-off</b>${item.tradeoff}</div>
    </div>
  `;
}

function renderMutation(key) {
  const item = MUTATIONS[key];
  document.getElementById('mutation-panel').innerHTML = `
    <h3>${item.title}</h3>
    <p>${item.body}</p>
    <div class="mutation-grid">
      <div class="mutation-box"><small>raw-cdc (FastCDC)</small><strong>${item.raw[0]}</strong><span>${item.raw[1]}</span></div>
      <div class="mutation-box is-win"><small>Specialized codec</small><strong>${item.codec[0]}</strong><span>${item.codec[1]}</span></div>
    </div>
  `;
}

const codecGroup = document.querySelector('[data-codec-tabs]');
if (codecGroup) {
  const buttons = codecGroup.querySelectorAll('button');
  buttons.forEach((btn) => {
    btn.addEventListener('click', () => {
      buttons.forEach((b) => b.setAttribute('aria-pressed', String(b === btn)));
      renderCodec(btn.dataset.codec);
    });
  });
  codecGroup.hidden = false;
  renderCodec('mesh-cells-v1');
  buttons.forEach((b) => b.setAttribute('aria-pressed', String(b.dataset.codec === 'mesh-cells-v1')));
}

const mutationGroup = document.querySelector('[data-mutation-tabs]');
if (mutationGroup) {
  const buttons = mutationGroup.querySelectorAll('button');
  buttons.forEach((btn) => {
    btn.addEventListener('click', () => {
      buttons.forEach((b) => b.setAttribute('aria-pressed', String(b === btn)));
      renderMutation(btn.dataset.mutation);
    });
  });
  mutationGroup.hidden = false;
  renderMutation('stl-shuffle');
}
