/* ==========================================================================
   TalosCI Showcase — Mobile Navigation Sheet & Tactile Copy Buttons
   ========================================================================== */
(function () {
  "use strict";

  function initNav() {
    var toggle = document.getElementById("nav-toggle");
    var sheet = document.getElementById("nav-sheet");
    if (!toggle || !sheet) return;

    function close() {
      sheet.classList.remove("is-open");
      toggle.setAttribute("aria-expanded", "false");
    }

    toggle.addEventListener("click", function () {
      var open = sheet.classList.toggle("is-open");
      toggle.setAttribute("aria-expanded", String(open));
    });
    sheet.querySelectorAll("a").forEach(function (a) {
      a.addEventListener("click", close);
    });
    document.addEventListener("keydown", function (e) {
      if (e.key === "Escape") close();
    });
  }

  function initCopyButtons() {
    document.querySelectorAll("[data-copy-btn]").forEach(function (btn) {
      btn.addEventListener("click", function () {
        var pre = btn.closest(".qs-block") && btn.closest(".qs-block").querySelector("[data-copy-src]");
        if (!pre) return;
        if (navigator.clipboard) navigator.clipboard.writeText(pre.textContent.trim()).catch(function () {});
        var lbl = btn.querySelector("span");
        var svg = btn.querySelector("svg");
        if (!btn._origSvg) btn._origSvg = svg.innerHTML;
        btn.classList.add("is-copied");
        if (lbl) lbl.textContent = "Copied";
        svg.innerHTML = '<path d="M3.5 8.4 6.3 11.2 12.5 5" stroke-linecap="round" stroke-linejoin="round"/>';
        clearTimeout(btn._t);
        btn._t = setTimeout(function () {
          btn.classList.remove("is-copied");
          if (lbl) lbl.textContent = "Copy";
          svg.innerHTML = btn._origSvg;
        }, 1600);
      });
    });
  }

  window.TalosSite.onReady(function () {
    initNav();
    initCopyButtons();
  });
})();
