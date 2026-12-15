/* ==========================================================================
   TalosCI Showcase — GSAP, ScrollTrigger & Lenis Motion Choreography
   ========================================================================== */
(function () {
  "use strict";

  function initMotion() {
    if (window.TalosSite.reducedMotion || typeof window.gsap === "undefined") return;
    var gsap = window.gsap;
    var ScrollTrigger = window.ScrollTrigger;
    if (ScrollTrigger) gsap.registerPlugin(ScrollTrigger);

    var lenis = null;
    if (typeof window.Lenis === "function") {
      lenis = new window.Lenis({
        duration: 1.05,
        easing: function (t) { return Math.min(1, 1.001 - Math.pow(2, -10 * t)); },
        smoothWheel: true,
      });
      if (ScrollTrigger) lenis.on("scroll", ScrollTrigger.update);
      var onTick = function (time) { lenis.raf(time * 1000); };
      gsap.ticker.add(onTick);
      gsap.ticker.lagSmoothing(0);

      document.querySelectorAll('a[href^="#"]').forEach(function (a) {
        a.addEventListener("click", function (e) {
          var id = a.getAttribute("href");
          if (!id || id === "#") return;
          var target = document.querySelector(id);
          if (!target) return;
          e.preventDefault();
          lenis.scrollTo(target, { offset: -64 });
        });
      });

      window.TalosSite.onCleanup(function () {
        gsap.ticker.remove(onTick);
        lenis.destroy();
      });
    }

    var heroEls = document.querySelectorAll("[data-hero-in]");
    if (heroEls.length) {
      gsap.from(heroEls, {
        y: 14,
        opacity: 0,
        duration: 0.65,
        stagger: 0.065,
        ease: "power3.out",
        clearProps: "transform,opacity",
      });
    }

    if (ScrollTrigger) {
      document.querySelectorAll("[data-reveal]").forEach(function (el) {
        gsap.from(el, {
          y: 18,
          opacity: 0,
          duration: 0.58,
          ease: "power3.out",
          clearProps: "transform,opacity",
          scrollTrigger: { trigger: el, start: "top 86%", once: true },
        });
      });

      var quote = document.querySelector("[data-split-words]");
      if (quote) {
        var walk = function (node) {
          if (node.nodeType === 3) {
            var frag = document.createDocumentFragment();
            node.textContent.split(/(\s+)/).forEach(function (part) {
              if (!part) return;
              if (/^\s+$/.test(part)) {
                frag.appendChild(document.createTextNode(part));
              } else {
                var span = document.createElement("span");
                span.className = "m-word";
                span.setAttribute("aria-hidden", "true");
                span.textContent = part;
                frag.appendChild(span);
              }
            });
            node.parentNode.replaceChild(frag, node);
          } else if (node.nodeType === 1) {
            Array.from(node.childNodes).forEach(walk);
          }
        };
        walk(quote);
        var words = quote.querySelectorAll(".m-word");
        gsap.fromTo(
          words,
          { opacity: 0.24 },
          {
            opacity: 1,
            stagger: 0.035,
            ease: "none",
            scrollTrigger: {
              trigger: quote,
              start: "top 80%",
              end: "bottom 48%",
              scrub: 0.4,
            },
          }
        );
      }

      if (document.fonts && document.fonts.ready) {
        document.fonts.ready.then(function () { ScrollTrigger.refresh(); });
      }
      window.TalosSite.onCleanup(function () {
        ScrollTrigger.getAll().forEach(function (st) { st.kill(); });
      });
    }
  }

  window.TalosSite.onReady(initMotion);
})();
