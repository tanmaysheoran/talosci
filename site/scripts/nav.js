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
    const next = document.getElementById('install-next');
    const base = output.textContent;
    const init = next.textContent;
    const intro = info.textContent;
    const plugins = ['aero', 'lapsim', 'openfoam', 'motorsport', 'all', 'lapsim-only'];
    const pluginFlag = { aero: 'motorsport', openfoam: 'openfoam', lapsim: 'lapsim' };
    const pluginHint = selected => {
      const only = selected.length === 1 && pluginFlag[selected[0]];
      const build = 'bash scripts/build-plugins.sh' + (only ? ' --only ' + only : '');
      return 'Plugins live in their own repositories. Run ' + build + ' in a TalosCI checkout, then run this command there.';
    };
    const command = names => {
      const shell = names.some(name => plugins.includes(name)) ? 'TALOS_PLUGIN_DIR="$PWD/wheels" sh' : 'sh';
      return base.replace(/sh$/, () => shell) + (names.length ? ' -s -- ' + names.join(' ') : '');
    };
    const includes = {
      server: ['ci'], sso: ['server', 'ci'], aero: ['ci'], lapsim: ['ci'], openfoam: ['ci'],
      motorsport: ['ci', 'aero', 'lapsim', 'openfoam'], mcp: ['ci'],
    };
    const requests = new Set();
    function select(profile) {
      profiles.forEach(btn => btn.setAttribute('aria-pressed', String(profile === btn.dataset.profile)));
      modules.hidden = profile === 'standalone';
      if (profile === 'standalone') {
        info.textContent = 'Get the standalone Rust lap simulator, Python API and built-in circuits without the VCS. Build with bash scripts/build-plugins.sh --only lapsim, or install directly from talosci-lapsim.';
        output.textContent = command(['lapsim-only']);
        next.textContent = 'talos-lapsim circuits';
        return;
      }
      const required = new Set([...requests].flatMap(k => includes[k] || []));
      choices.forEach(input => {
        input.checked = requests.has(input.value) || required.has(input.value);
        input.disabled = profile !== 'all' && required.has(input.value);
      });
      const extras = [...requests].filter(k => !required.has(k));
      const web = requests.has('server') || requests.has('sso');
      const selectedPlugins = extras.filter(name => plugins.includes(name));
      const notes = [];
      if (web) notes.push('This includes the server, CI and browser interface. Install Node.js 22 or later and npm first.');
      if (selectedPlugins.length) notes.push(pluginHint(profile === 'all' ? ['all'] : selectedPlugins));
      info.textContent = notes.length ? notes.join(' ')
        : extras.length ? 'You can add more later with talos install, and get new versions with talos update.' : intro;
      output.textContent = command(profile === 'all' ? ['all'] : extras);
      const hasAero = requests.has('aero') || requests.has('motorsport');
      next.textContent = web ? 'talos ui --open' : hasAero ? 'talos init ./my-wing --example fsae-rear-wing' : init;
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
