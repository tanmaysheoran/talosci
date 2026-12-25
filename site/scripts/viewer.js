(function () {
  "use strict";

  document.querySelectorAll("[data-viewer]").forEach((viewer) => {
    const projects = viewer.querySelectorAll("[data-project]");
    const versions = viewer.querySelectorAll("[data-show]");
    const parts = viewer.querySelectorAll("[data-image], [data-panel]");

    const show = (version) => {
      parts.forEach((part) => {
        const shown = (part.dataset.image || part.dataset.panel) === version;
        if (shown && part.hidden) part.querySelectorAll("img").forEach((image) => { image.loading = "eager"; });
        part.hidden = !shown;
      });
      viewer.dispatchEvent(new Event("versionchange"));
    };

    versions.forEach((button) => button.addEventListener("click", () => {
      const siblings = button.closest("[data-log]").querySelectorAll("[data-show]");
      siblings.forEach((other) => other.setAttribute("aria-pressed", String(other === button)));
      show(button.dataset.show);
    }));

    projects.forEach((button) => button.addEventListener("click", () => {
      projects.forEach((other) => other.setAttribute("aria-pressed", String(other === button)));
      let version = button.dataset.project;
      viewer.querySelectorAll("[data-log]").forEach((log) => {
        log.hidden = log.dataset.log !== button.dataset.project;
        if (!log.hidden) version = log.querySelector('[data-show][aria-pressed="true"]').dataset.show;
      });
      show(version);
    }));

    viewer.addEventListener("pointerover", (event) => {
      if (!event.target.closest("[data-show], [data-project]")) return;
      viewer.querySelectorAll("[data-image] img").forEach((image) => { image.loading = "eager"; });
    });
  });
})();
