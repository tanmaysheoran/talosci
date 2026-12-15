/* ==========================================================================
   TalosCI Showcase — Shared Runtime Lifecycle & Motion Preference
   ========================================================================== */
(function () {
  "use strict";

  var reducedMotion =
    Boolean(window.matchMedia && window.matchMedia("(prefers-reduced-motion: reduce)").matches);
  var cleanupFns = [];

  function onReady(fn) {
    if (document.readyState === "loading") {
      document.addEventListener("DOMContentLoaded", fn);
    } else {
      fn();
    }
  }

  function onCleanup(fn) {
    cleanupFns.push(fn);
  }

  window.addEventListener("pagehide", function () {
    cleanupFns.forEach(function (fn) {
      try { fn(); } catch (_) {}
    });
  });

  window.TalosSite = {
    reducedMotion: reducedMotion,
    onReady: onReady,
    onCleanup: onCleanup,
  };
})();
