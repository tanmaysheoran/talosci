/* Both views use the same camera and geometry. The native range supports keyboard and touch. */
window.TalosSite.onReady(function () {
  // Native range controls can seek on touch-down before a vertical scroll takes over.
  document.querySelectorAll('input[type="range"]').forEach(input => {
    let startValue;
    input.addEventListener('pointerdown', event => {
      if (event.isPrimary) startValue = input.value;
    });
    input.addEventListener('pointercancel', event => {
      if (!event.isPrimary || startValue === undefined || input.value === startValue) return;
      input.value = startValue;
      input.dispatchEvent(new Event('input', { bubbles: true }));
    });
  });

  const slider = document.getElementById('model-split');
  const viewer = slider.closest('.model');
  const buttons = viewer.querySelectorAll('[data-split]');
  function reveal() {
    const value = slider.valueAsNumber;
    const mode = value === 0 || value === 100 ? value : 47;
    viewer.style.setProperty('--split', value + '%');
    slider.setAttribute('aria-valuetext', `${value}% mesh, ${100 - value}% solid`);
    buttons.forEach(btn => btn.setAttribute('aria-pressed', String(Number(btn.dataset.split) === mode)));
  }
  slider.addEventListener('input', reveal);
  buttons.forEach(btn => btn.addEventListener('click', () => {
    slider.value = btn.dataset.split;
    reveal();
  }));
  reveal();

  const toggle = document.getElementById('exact-bytes');
  toggle.addEventListener('click', () => {
    const exact = toggle.getAttribute('aria-pressed') !== 'true';
    toggle.setAttribute('aria-pressed', String(exact));
    document.querySelectorAll('[data-bytes]').forEach(el => {
      const bytes = Number(el.dataset.bytes);
      el.textContent = exact ? bytes.toLocaleString('en-US') + ' B' : (bytes / 1e9).toFixed(3) + ' GB';
    });
  });
});
