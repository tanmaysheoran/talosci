// All combinations below are measured. The static table stays available in print.
(() => {
  const bytes = value => `${value.toLocaleString('en-US')} B`;
  const meter = (name, amount, max, color, label) => `
    <div class="grid-meter"><dt>${name}</dt>
      <dd class="bench-track" aria-hidden="true"><i style="width:${100 * amount / max}%;background:var(--plot-${color})"></i></dd>
      <dd>${label}</dd></div>`;

  const container = document.querySelector('[data-grid-study]');
  const ui = document.createElement('div');
  ui.className = 'bench-interactive';
  ui.innerHTML = `
    <div class="bench-tools">
      <label>NASA grid <select name="grid"><option value="target">17 × 177 × 81</option><option value="base">9 × 89 × 41</option></select></label>
      <label>Cell order <select name="order"><option value="published">Published</option><option value="shuffled">Shuffled</option></select></label>
      <label><input type="checkbox"> Include layouts</label>
    </div>
    <div class="grid-result" aria-live="polite" aria-atomic="true"></div>`;
  const [grid, order] = ui.querySelectorAll('select');
  const include = ui.querySelector('input');
  function paint() {
    const source = gridStudy[grid.value];
    const row = source[order.value];
    const raw = row.raw + (include.checked ? row.rawLayout : 0);
    const native = row.native + (include.checked ? row.nativeLayout : 0);
    const saving = (100 * (1 - native / raw)).toFixed(2);
    ui.querySelector('.grid-result').innerHTML = `
      <dl>${meter('FastCDC', raw, raw, 0, bytes(raw))}
          ${meter('UGRID v1', native, raw, 2, bytes(native))}</dl>
      <p><strong>${saving}% fewer bytes</strong> for the same ${bytes(source.bytes)} input${include.checked ? ', counting layout JSON' : ', counting chunk frames only'}.</p>
      <div class="grid-components">
        <span>Coordinates <b>${bytes(row.coordinates)}</b></span>
        <span>Boundary quads <b>${bytes(row.quads)}</b></span>
        <span>Boundary IDs <b>${bytes(row.tags)}</b></span>
        <span>Hexahedra <b>${bytes(row.hexahedra)}</b></span>
        ${include.checked ? `<span>Layout <b>${bytes(row.nativeLayout)}</b></span>` : ''}
      </div>`;
  }
  ui.addEventListener('change', paint);
  paint();
  container.append(ui);
  const workers = document.querySelector('[data-workers]');
  if (!workers) return;
  const chart = document.createElement('div');
  chart.className = 'bench-interactive';
  chart.innerHTML = `<div class="bench-tools"><span>Median time · Fine grid</span>
    <label>Operation <select><option>Add</option><option>Checkout</option></select></label></div>
    <dl aria-live="polite"></dl>`;
  function times() {
    const phase = chart.querySelector('select').selectedIndex;
    const rows = Object.entries(gridStudy.workers).flatMap(([codec, samples], i) =>
      [1, 4].map(n => [`${i ? 'UGRID v1' : 'FastCDC'} · ${n} ${n === 1 ? 'worker' : 'workers'}`, samples[n][phase], i ? 2 : 0]));
    const max = Math.max(...rows.map(row => row[1]));
    chart.querySelector('dl').innerHTML = rows.map(([label, ms, color]) =>
      meter(label, ms, max, color, `${ms.toFixed(2)} ms`)).join('');
  }
  chart.addEventListener('change', times);
  times();
  workers.append(chart);
})();
