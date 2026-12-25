(() => {
  const toggle = document.querySelector('#include-base');
  const measures = document.querySelectorAll('.measure');
  function compare() {
    const base = toggle.checked ? 4221001108 : 0;
    const sizes = [4275757831 + base, 1344648290 + base];
    measures.forEach((row, i) => {
      row.querySelector('span').textContent = (sizes[i] / 1e9).toFixed(3) + ' GB';
      row.querySelector('.bar').style.setProperty('--size', 100 * sizes[i] / sizes[0] + '%');
    });
    const saving = (100 * (1 - sizes[1] / sizes[0])).toFixed(2);
    document.querySelector('.bench-result').innerHTML = toggle.checked
      ? `<strong>${saving}% fewer chunk bytes</strong> for both revisions together.`
      : `<strong>${saving}% fewer new chunk bytes</strong> with the base available.`;
  }
  toggle.addEventListener('change', compare);
  compare();
})();
