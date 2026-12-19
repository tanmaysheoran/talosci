// Seconds from research/results/polymesh-topology-t4.json, CPU then CUDA.
// The replay view is nested in checkout. Never add the two views together.
const views = [
  {
    totals: [886.717, 653.811],
    rows: [
      ['Point patch', 180.178156, 131.1191],
      ['Face matching', 202.583479, 71.582633],
      ['Topology payload encoding', 119.765254, 76.986283],
      ['CPU topology verification', 118.498689, 117.826106],
    ],
  },
  {
    totals: [289.404, 247.670],
    rows: [
      ['Rebuild base and patch streams', 86.290, 87.682],
      ['Restore points', 29.717, 30.007],
      ['Restore topology, including replay', 146.992, 109.750],
    ],
  },
  { totals: [74.370683, 3.712534], rows: [] },
];

const switches = document.querySelector('.switches');
const buttons = switches.querySelectorAll('button');
function show(index) {
  const { totals, rows } = views[index];
  const [cpu, gpu] = totals;
  const saved = cpu - gpu;
  buttons.forEach((button, i) => button.setAttribute('aria-pressed', String(i === index)));
  const heading = `<h3>${saved.toFixed(2)} seconds saved · ${(100 * saved / cpu).toFixed(1)}% less time</h3>`;
  const bars = totals.map((time, i) => `<div class="duration"><span>${i ? 'CPU + T4' : 'CPU'}</span>
    <i style="width:${100 * time / cpu}%"></i><span>${time.toFixed(3)} s</span></div>`).join('');
  const other = totals.map((total, i) => rows.reduce((rest, row) => rest - row[i + 1], total));
  const body = [...rows, ['Other', ...other]].map(([name, a, b]) =>
    `<tr><td>${name}</td><td>${a.toFixed(2)} s</td><td>${b.toFixed(2)} s</td></tr>`).join('');
  const detail = rows.length
    ? `<table><thead><tr><th>Stage</th><th>CPU</th><th>CPU + T4</th></tr></thead><tbody>${body}</tbody></table>`
    : '<p class="sec-p">This is only the replay loop within checkout. It excludes setup, block unpacking, ordered writes and final hashing. All other checkout work together took 215.03 s on CPU and 243.96 s with CUDA.</p>';
  document.getElementById('timings').innerHTML = heading + bars + detail;
}
buttons.forEach((button, index) => button.addEventListener('click', () => show(index)));
switches.hidden = false;
show(0);
