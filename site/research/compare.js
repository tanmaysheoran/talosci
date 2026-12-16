// The printable figures remain available without JavaScript and in the PDF.
(() => {
  const { groups, windsor } = studyResults;
  const models = groups.flatMap(group => group.models);
  const descriptions = {
    drivaer: 'Coarse OpenFOAM mesh. Blue points have a reciprocal match; orange points do not. The geometry-aware delta includes coordinates and connectivity.',
    medium: 'The first 4,194,304 coordinate triples in each medium mesh, in file order. Only this prefix was tested. The view projects the target points through the car.',
    'nasa-points': 'A section through the NASA channel. This test covers all 243,729 target coordinates, repacked without rounding. The complete UGRID file has its own storage comparison.',
    'nasa-grid': 'The same refinement in its original UGRID file, including connectivity. The view shows selected grid lines near the bump. No target chunks matched the base.',
    windsor: 'All 131,072 rows were reordered after a small local edit. The projection shows their positions. Only this study counts the FastCDC target layout as well as the new chunks.',
    'formula-sw': 'The rear suspension assembly preview comes from one of 441 SolidWorks files. Of these, 214 stayed identical and 227 changed. FastCDC (fresh) stores the target alone.',
    'formula-step': 'The STEP release kept two files, including the chassis shown here, and added 35. The two unchanged files explain all the reuse.',
    'perrinn-fbx': 'The Blender and FBX body files changed. The two collider files stayed identical. The view shows the body from the newer FBX file.',
    'perrinn-stl': 'A single AirShaper surface with 17,205,028 triangles. Both methods stored the entire STL without a base.',
  };
  const size = n => n >= 1e9 ? `${(n / 1e9).toFixed(3)} GB` :
    n >= 1e6 ? `${(n / 1e6).toFixed(2)} MB` : `${(n / 1e3).toFixed(2)} kB`;
  const bytes = n => `${n.toLocaleString('en-US')} B`;
  const meter = (fraction, color) => `<span class="bench-track" aria-hidden="true"><i style="width:${fraction * 100}%;background:var(--plot-${color})"></i></span>`;

  const compare = document.querySelector('[data-comparison]');
  if (compare) {
    const ui = document.createElement('div');
    ui.className = 'bench-interactive';
    ui.innerHTML = `
      <div class="bench-tools"><span>Open a row to see every method tested.</span>
        <label>Show <select aria-label="Storage labels">
          <option value="percent">% of input</option><option value="size">Stored size</option><option value="bytes">Exact bytes</option>
        </select></label>
      </div>`;
    function storageRow({ name, scope, image, raw, methods }, columns) {
      const row = document.createElement('details');
      const entries = Object.entries(methods).sort((a, b) => a[1] - b[1]);
      const best = Math.min(...columns.map(key => methods[key]));
      row.innerHTML = `
        <summary class="bench-cols">
          <span class="bench-model"><img src="${image}.webp" alt="" width="96" height="50" loading="lazy">
            <span><strong>${name}</strong><span>${scope}</span><span class="bench-raw"></span></span>
          </span>
          ${columns.map((key, index) => `<span class="bench-metric ${methods[key] === best ? 'bench-best' : ''}">
            <span class="bench-key">${key}</span>
            <span data-cost="${methods[key]}"></span>${meter(methods[key] / raw, index)}
          </span>`).join('')}
        </summary>
        <div class="bench-detail">
          <div><img src="${image}.webp" alt="${name}, ${scope}" loading="lazy"><p>${descriptions[image]}</p></div>
          <dl>${entries.map(([method, value]) => `<div><dt>${method}</dt><dd>${bytes(value)}</dd>
            ${meter(value / raw, columns.includes(method) ? columns.indexOf(method) : 3)}</div>`).join('')}</dl>
        </div>`;
      return row;
    }
    groups.forEach(({ title, columns, models: targets }) => {
      const group = document.createElement('div');
      group.className = 'bench-group';
      group.style.setProperty('--method-count', columns.length);
      group.innerHTML = `<h3>${title}</h3>
        <div class="bench-cols bench-headings" aria-hidden="true"><span>Model and input size</span>${columns.map(m => `<span>${m}</span>`).join('')}</div>`;
      group.append(...targets.map(target => storageRow(target, columns)));
      ui.append(group);
    });
    const choice = ui.querySelector('select');
    function labelCosts() {
      ui.dataset.unit = choice.value;
      ui.querySelectorAll('details').forEach((row, index) => {
        const raw = models[index].raw;
        row.querySelector('.bench-raw').textContent = `${choice.value === 'bytes' ? bytes(raw) : size(raw)} input`;
        row.querySelectorAll('[data-cost]').forEach(el => {
          const n = Number(el.dataset.cost);
          el.textContent = choice.value === 'percent' ? `${(100 * n / raw).toFixed(2)}%` :
            choice.value === 'bytes' ? bytes(n) : size(n);
        });
      });
    }
    choice.addEventListener('change', labelCosts);
    labelCosts();
    compare.append(ui);
  }

  const workflows = document.querySelector('[data-workflows]');
  if (workflows) {
    const ui = document.createElement('div');
    ui.className = 'bench-interactive';
    ui.innerHTML = `
      <div class="bench-tools"><span aria-live="polite"></span>
        <label>Measure <select><option value="speed">Speed (MB/s)</option><option value="time">Duration (s)</option></select></label>
      </div><div class="bench-rates"></div>`;
    const units = ui.querySelector('select');
    function plotRates() {
      const rate = units.value === 'speed';
      const unit = rate ? 'MB/s' : 's';
      const values = models.map(({ timing, raw }) =>
        [timing.write, timing.restore].map(t => rate ? raw / 1e6 / t : t));
      const max = Math.max(...values.flat());
      ui.querySelector('span').textContent = rate ? 'Higher is faster.' : 'Shorter is faster. Input sizes vary.';
      ui.querySelector('.bench-rates').innerHTML = models.map(({ timing }, i) => `
        <div><div><strong>${timing.name}</strong><span>${timing.path}</span></div>
        <dl>${values[i].map((n, j) => `<div><dt>${j ? 'Restore' : 'Write'}</dt>
          <dd>${n.toFixed(rate ? 2 : 4)} ${unit}</dd>${meter(n / max, j + 1)}</div>`).join('')}</dl></div>`).join('');
    }
    units.addEventListener('change', plotRates);
    plotRates();
    workflows.append(ui);
  }

  const speed = document.querySelector('[data-windsor]');
  if (speed) {
    const ui = document.createElement('div');
    ui.className = 'bench-interactive';
    ui.innerHTML = `
      <div class="bench-tools">
        <label>Target <select>${Object.keys(windsor).map(key => `<option>${key}</option>`).join('')}</select></label>
        <label>Metric <select><option value="bytes">Stored size</option><option value="encode">Encode speed</option>
          <option value="decode">Decode speed</option><option value="memory">Peak memory</option></select></label>
      </div>
      <div aria-live="polite"><p class="bench-rule"></p><dl></dl></div>`;
    const [target, metric] = ui.querySelectorAll('select');
    target.value = '100% reordered';
    function plot() {
      const key = metric.value;
      const higher = key === 'encode' || key === 'decode';
      const rows = Object.entries(windsor[target.value]).map(([label, values]) => [label, values[key]]);
      rows.sort((a, b) => higher ? b[1] - a[1] : a[1] - b[1]);
      const max = Math.max(...rows.map(row => row[1]));
      ui.querySelector('.bench-rule').textContent = `${rows.length} methods measured. ${higher ? 'Higher' : 'Lower'} is better.`;
      ui.querySelector('dl').innerHTML = rows.map(([label, n], i) => `
        <div class="bench-rank"><dt>${label}</dt><dd>${key === 'bytes' ? bytes(n) : `${n.toFixed(2)} ${higher ? 'MB/s' : 'MiB'}`}</dd>
        ${meter(n / max, i === 0 ? 2 : 0)}</div>`).join('');
    }
    ui.addEventListener('change', plot);
    plot();
    speed.append(ui);
  }
})();
