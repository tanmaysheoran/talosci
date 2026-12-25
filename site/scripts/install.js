(function () {
  "use strict";

  const presets = document.querySelectorAll("[data-profile]");
  const choices = [...document.querySelectorAll(".components input")];
  const command = document.getElementById("install-command");
  const next = document.getElementById("install-next");
  const info = document.getElementById("install-info");
  const base = "curl -fsSL https://talosci.com/install.sh | ";
  const profiles = { base: [], workbench: ["server", "cad"], all: choices.map((input) => input.value) };
  const includes = {
    server: ["ci"], mcp: ["ci"], aero: ["ci"], lapsim: ["ci"], openfoam: ["ci"],
    sso: ["server", "ci"], motorsport: ["aero", "lapsim", "openfoam", "ci"],
  };
  const builds = { aero: "motorsport", openfoam: "openfoam", lapsim: "lapsim", motorsport: "" };
  const requested = new Set(profiles.workbench);

  function render() {
    const implied = new Set([...requested].flatMap((name) => includes[name] || []));
    choices.forEach((input) => {
      input.checked = requested.has(input.value) || implied.has(input.value);
      input.disabled = implied.has(input.value);
    });

    const everything = requested.size === choices.length;
    const names = everything ? ["all"] : [...requested].filter((name) => !implied.has(name));
    const plugins = names.filter((name) => name === "all" || name in builds);
    const shell = plugins.length ? 'TALOS_PLUGIN_DIR="$PWD/wheels" sh' : "sh";
    command.textContent = base + shell + (names.length ? " -s -- " + names.join(" ") : "");
    next.textContent = requested.has("server") || requested.has("sso") ? "talos ui --open" : "talos init";

    info.hidden = !plugins.length;
    if (plugins.length) {
      const only = plugins.length === 1 && builds[plugins[0]] ? " --only " + builds[plugins[0]] : "";
      info.textContent = "Simulation plugins are built from source first. Run bash scripts/build-plugins.sh" + only + " in a TalosCI checkout, then run the command above from there.";
    }

    presets.forEach((button) => {
      const names = profiles[button.dataset.profile];
      const selected = names.length === requested.size && names.every((name) => requested.has(name));
      button.setAttribute("aria-pressed", String(selected));
    });
  }

  presets.forEach((button) => button.addEventListener("click", () => {
    requested.clear();
    profiles[button.dataset.profile].forEach((name) => requested.add(name));
    render();
  }));
  choices.forEach((input) => input.addEventListener("change", () => {
    if (input.checked) requested.add(input.value);
    else requested.delete(input.value);
    render();
  }));
  render();
})();
