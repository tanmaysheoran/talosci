(function () {
  "use strict";

  const input = document.getElementById("format-search");
  const status = document.getElementById("format-status");
  const wall = document.querySelector(".wall");
  const words = [...wall.querySelectorAll(".ext")];
  const panels = document.querySelectorAll(".format-detail [data-panel]");

  function choose(word) {
    words.forEach((other) => other.setAttribute("aria-pressed", String(other === word)));
    panels.forEach((panel) => { panel.hidden = panel.dataset.panel !== word.dataset.format; });
  }

  function matches(word, query) {
    const keys = [word.textContent.toLowerCase(), ...word.dataset.keys.split(/\s+/)];
    return query.split(/\s+/).every((part) => keys.some((key) => key.startsWith(part) || key.startsWith("." + part)));
  }

  words.forEach((word) => word.addEventListener("click", () => choose(word)));

  input.addEventListener("input", () => {
    const query = input.value.trim().toLowerCase();
    const found = query ? words.filter((word) => matches(word, query)) : [];
    wall.classList.toggle("is-searching", found.length > 0);
    words.forEach((word) => word.classList.toggle("is-found", found.includes(word)));
    if (found.length) choose(found[0]);
    if (!query) status.textContent = "";
    else if (found.length) status.textContent = found.length === 1 ? "1 match" : found.length + " matches";
    else status.textContent = "Not listed here. You can still commit the file and restore it exactly.";
  });
})();
