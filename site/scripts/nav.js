/* ==========================================================================
   TalosCI Showcase — Mobile Navigation Sheet & Tactile Copy Buttons
   ========================================================================== */
(function () {
  "use strict";

  function initNav() {
    var toggle = document.getElementById("nav-toggle");
    var sheet = document.getElementById("nav-sheet");
    if (!toggle || !sheet) return;

    function setOpen(open) {
      sheet.classList.toggle("is-open", open);
      toggle.setAttribute("aria-expanded", String(open));
      toggle.setAttribute("aria-label", open ? "Close menu" : "Open menu");
      document.querySelectorAll("main, footer").forEach(function (el) { el.inert = open; });
    }

    function close() { setOpen(false); }
    toggle.addEventListener("click", function () {
      setOpen(!sheet.classList.contains("is-open"));
    });
    document.querySelectorAll(".nav a, .nav__sheet a").forEach(function (a) {
      a.addEventListener("click", close);
    });
    window.addEventListener("resize", function () {
      if (sheet.classList.contains("is-open") && !toggle.offsetWidth) close();
    });
    document.addEventListener("keydown", function (e) {
      if (e.key === "Escape" && sheet.classList.contains("is-open")) {
        close();
        toggle.focus();
      }
    });
  }

  function initCopyButtons() {
    document.querySelectorAll("[data-copy-btn]").forEach(function (btn) {
      btn.addEventListener("click", async function () {
        var pre = btn.closest(".qs-block") && btn.closest(".qs-block").querySelector("[data-copy-src]");
        if (!pre) return;
        var lbl = btn.querySelector("span");
        var svg = btn.querySelector("svg");
        if (!btn._origSvg) btn._origSvg = svg.innerHTML;
        try {
          await navigator.clipboard.writeText(pre.textContent.trim());
          btn.classList.add("is-copied");
          lbl.textContent = "Copied";
          svg.innerHTML = '<path d="M3.5 8.4 6.3 11.2 12.5 5" stroke-linecap="round" stroke-linejoin="round"/>';
        } catch {
          window.getSelection().selectAllChildren(pre);
          lbl.textContent = "Copy selected text";
        }
        clearTimeout(btn._t);
        btn._t = setTimeout(function () {
          btn.classList.remove("is-copied");
          if (lbl) lbl.textContent = "Copy";
          svg.innerHTML = btn._origSvg;
        }, 1600);
      });
    });
  }

  function initInstall() {
    const profiles = document.querySelectorAll('[data-profile]');
    const modules = document.querySelector('.modules');
    const choices = [...modules.querySelectorAll('input')];
    const output = document.querySelector('[data-copy-src]');
    const info = document.getElementById('profile-info');
    const base = output.textContent;
    const intro = info.textContent;
    const standalone = [
      'uv venv --python 3.13 .venv-lap',
      'uv pip install --python .venv-lap/bin/python ./crates/talos-lapsim-py',
      '.venv-lap/bin/talos-lapsim circuits',
    ].join('\n');
    const includes = {
      server: ['ci'], sso: ['server', 'ci'], aero: ['ci'], lapsim: ['ci'],
      motorsport: ['ci', 'aero', 'lapsim'], mcp: ['ci'],
    };
    const requests = new Set();
    function select(profile) {
      profiles.forEach(btn => btn.setAttribute('aria-pressed', String(profile === btn.dataset.profile)));
      modules.hidden = profile === 'standalone';
      if (profile === 'standalone') {
        info.textContent = 'Get the Rust lap simulator, its Python API and built-in circuits in a separate environment. No VCS required.';
        output.textContent = standalone;
        return;
      }
      const required = new Set([...requests].flatMap(k => includes[k] || []));
      choices.forEach(input => {
        input.checked = requests.has(input.value) || required.has(input.value);
        input.disabled = profile !== 'all' && required.has(input.value);
      });
      const extras = [...requests].filter(k => !required.has(k));
      const web = requests.has('server') || requests.has('sso');
      const flags = profile === 'all' ? ' --extra all' : extras.map(k => ' --extra ' + k).join('');
      info.textContent = web
        ? 'This installs the server and CI. The last two commands build the browser interface with Node.js and npm.'
        : extras.length ? 'uv installs the selected components and their dependencies. Include all the extras you want to keep each time you sync.' : intro;
      output.textContent = base.replace('--no-dev', '--no-dev' + flags) + (web ? '\nnpm --prefix web ci\nnpm --prefix web run build' : '');
    }
    profiles.forEach(btn => btn.addEventListener('click', () => {
      const profile = btn.dataset.profile;
      if (profile === 'base' || profile === 'all') requests.clear();
      if (profile === 'all') choices.forEach(input => requests.add(input.value));
      if (profile === 'custom' && (!requests.size || requests.size === choices.length)) {
        requests.clear();
        requests.add('cad');
      }
      select(profile);
    }));
    modules.addEventListener('change', ({ target }) => {
      if (target.checked) requests.add(target.value);
      else {
        requests.delete(target.value);
        for (const key of requests) {
          if (includes[key]?.includes(target.value)) requests.delete(key);
        }
      }
      select(requests.size ? 'custom' : 'base');
    });
    select('base');
  }

  window.TalosSite.onReady(function () {
    initNav();
    initInstall();
    initCopyButtons();
  });
})();
