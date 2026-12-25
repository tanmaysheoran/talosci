(function () {
  "use strict";

  document.querySelectorAll("[data-viewer]").forEach((viewer) => {
    const buttons = viewer.querySelectorAll("[data-show]");
    const hash = viewer.querySelector("[data-hash]");

    buttons.forEach((button) => button.addEventListener("click", () => {
      const version = button.dataset.show;
      buttons.forEach((other) => other.setAttribute("aria-pressed", String(other === button)));
      viewer.querySelectorAll("[data-image], [data-panel]").forEach((el) => {
        el.hidden = (el.dataset.image || el.dataset.panel) !== version;
      });
      if (hash) hash.textContent = button.querySelector(".mono").textContent;
    }));
  });
})();
