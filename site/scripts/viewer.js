(function () {
  "use strict";

  document.querySelectorAll("[data-viewer]").forEach((viewer) => {
    const buttons = viewer.querySelectorAll("[data-show]");

    buttons.forEach((button) => button.addEventListener("click", () => {
      const version = button.dataset.show;
      buttons.forEach((other) => other.setAttribute("aria-pressed", String(other === button)));
      viewer.querySelectorAll("[data-image], [data-panel]").forEach((el) => {
        el.hidden = (el.dataset.image || el.dataset.panel) !== version;
      });
      viewer.dispatchEvent(new Event("versionchange"));
    }));
  });
})();
