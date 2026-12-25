(function () {
  "use strict";

  const toggle = document.getElementById("nav-toggle");
  const links = document.getElementById("nav-links");
  const isOpen = () => toggle.getAttribute("aria-expanded") === "true";

  function setOpen(open) {
    links.classList.toggle("is-open", open);
    toggle.setAttribute("aria-expanded", String(open));
    toggle.setAttribute("aria-label", open ? "Close menu" : "Open menu");
    document.querySelectorAll("main, footer").forEach((el) => { el.inert = open; });
  }

  toggle.addEventListener("click", () => setOpen(!isOpen()));
  document.querySelectorAll(".nav a").forEach((a) => a.addEventListener("click", () => setOpen(false)));
  window.addEventListener("resize", () => { if (isOpen() && !toggle.offsetWidth) setOpen(false); });
  document.addEventListener("keydown", (event) => {
    if (event.key !== "Escape" || !isOpen()) return;
    setOpen(false);
    toggle.focus();
  });

  document.querySelectorAll("[data-copy-btn]").forEach((button) => {
    const source = button.parentElement.querySelector("[data-copy-src]");
    const label = button.querySelector("span");
    let timer;
    button.addEventListener("click", async () => {
      try {
        await navigator.clipboard.writeText(source.textContent.trim());
        label.textContent = "Copied";
      } catch {
        window.getSelection().selectAllChildren(source);
        label.textContent = "Selected";
      }
      clearTimeout(timer);
      timer = setTimeout(() => { label.textContent = "Copy"; }, 1600);
    });
  });
})();
