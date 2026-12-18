/* ==========================================================================
   TalosCI Showcase — Interactive 4-Screen Workbench Tour
   ========================================================================== */
(function () {
  "use strict";

  function initTour() {
    var tabs = document.querySelectorAll(".tour-tab");
    var panels = document.querySelectorAll(".tour-panel");
    tabs.forEach(function (tab) {
      tab.addEventListener("click", function () {
        tabs.forEach(function (t) {
          var on = t === tab;
          t.classList.toggle("is-active", on);
          t.setAttribute("aria-selected", String(on));
        });
        var targetId = tab.getAttribute("aria-controls");
        panels.forEach(function (p) {
          p.classList.toggle("is-active", p.id === targetId);
        });
      });
    });

    /* --- 1. Live Synchronized Lap Replay --- */
    var rpMap = document.getElementById("rp-map");
    var rpTrace = document.getElementById("rp-trace");
    var rpGg = document.getElementById("rp-gg");
    var rpRange = document.getElementById("rp-range");
    var rpPlay = document.getElementById("rp-play");
    var rpClock = document.getElementById("rp-clock");
    var rpGap = document.getElementById("rp-gap");
    var rpDist = document.getElementById("rp-dist");
    var rpSpd = document.getElementById("rp-spd");
    var rpG = document.getElementById("rp-g");

    if (rpMap && rpTrace && rpGg && rpRange) {
      var N = 80;
      var track = [];
      for (var i = 0; i < N; i++) {
        var t = (i / (N - 1)) * Math.PI * 2;
        var x = 130 + Math.cos(t) * 86 + Math.sin(2 * t) * 24;
        var y = 100 + Math.sin(t) * 62 + Math.cos(3 * t) * 18;
        var baseSpd = 66 + 32 * Math.sin(t * 2 + 0.4) + 10 * Math.cos(t * 3);
        var headSpd = baseSpd + 1.8 + 1.4 * Math.sin(t * 2);
        var dt = -0.111 * (i / (N - 1)) - 0.012 * Math.sin(t * 2);
        var ay = 1.65 * Math.cos(t * 2 + 0.5);
        var ax = 1.15 * Math.sin(t * 2 + 0.5);
        track.push({ x: x, y: y, baseSpd: baseSpd, headSpd: headSpd, dt: dt, ax: ax, ay: ay });
      }

      var playing = false;
      var speed = 1;
      var progress = 42;
      var rpRaf = 0;
      var lastTs = 0;

      function renderReplay() {
        var idx = Math.min(N - 1, Math.max(0, Math.round((progress / 100) * (N - 1))));
        var baseIdx = Math.max(0, idx - 1);
        var pt = track[idx];
        var bpt = track[baseIdx];

        rpClock.textContent = ((progress / 100) * 15.52).toFixed(2) + " s / 15.52 s";
        rpGap.textContent = (pt.dt >= 0 ? "+" : "") + pt.dt.toFixed(3) + " s";
        rpDist.textContent = Math.round((progress / 100) * 742) + " m";
        rpSpd.textContent = pt.headSpd.toFixed(1) + " km/h (+" + (pt.headSpd - pt.baseSpd).toFixed(1) + ")";
        rpG.textContent = Math.abs(pt.ay).toFixed(2) + " g lat";

        var pathPts = track.map(function (p) { return p.x.toFixed(1) + "," + p.y.toFixed(1); }).join(" ");
        rpMap.innerHTML =
          '<polygon points="' + pathPts + '" fill="none" stroke="rgba(255,255,255,0.08)" stroke-width="11" stroke-linejoin="round"/>' +
          '<polygon points="' + pathPts + '" fill="none" stroke="rgba(242,244,248,0.34)" stroke-width="2" stroke-linejoin="round"/>' +
          '<rect x="' + (bpt.x - 4.5).toFixed(1) + '" y="' + (bpt.y - 4.5).toFixed(1) + '" width="9" height="9" transform="rotate(45 ' + bpt.x.toFixed(1) + " " + bpt.y.toFixed(1) + ')" fill="#f2f4f8" stroke="#07080b" stroke-width="1.5"/>' +
          '<circle cx="' + pt.x.toFixed(1) + '" cy="' + pt.y.toFixed(1) + '" r="8" fill="rgba(140,180,255,0.24)"/>' +
          '<circle cx="' + pt.x.toFixed(1) + '" cy="' + pt.y.toFixed(1) + '" r="4.8" fill="#8cb4ff" stroke="#07080b" stroke-width="1.5"/>';

        var padL = 36, padR = 12, w = 420;
        var sx = function (k) { return padL + (k / (N - 1)) * (w - padL - padR); };
        var syS = function (v) { return 14 + (1 - (v - 25) / 95) * 96; };
        var syD = function (d) { return 132 + (0.5 - d / 0.28) * 52; };
        var bLine = track.map(function (p, k) { return sx(k).toFixed(1) + "," + syS(p.baseSpd).toFixed(1); }).join(" ");
        var hLine = track.map(function (p, k) { return sx(k).toFixed(1) + "," + syS(p.headSpd).toFixed(1); }).join(" ");
        var dLine = track.map(function (p, k) { return sx(k).toFixed(1) + "," + syD(p.dt).toFixed(1); }).join(" ");
        var cx = sx(idx).toFixed(1);
        rpTrace.innerHTML =
          '<line x1="' + padL + '" y1="14" x2="' + (w - padR) + '" y2="14" stroke="rgba(255,255,255,0.06)"/>' +
          '<line x1="' + padL + '" y1="62" x2="' + (w - padR) + '" y2="62" stroke="rgba(255,255,255,0.06)"/>' +
          '<line x1="' + padL + '" y1="110" x2="' + (w - padR) + '" y2="110" stroke="rgba(255,255,255,0.08)"/>' +
          '<line x1="' + padL + '" y1="158" x2="' + (w - padR) + '" y2="158" stroke="rgba(255,255,255,0.14)" stroke-dasharray="3 3"/>' +
          '<text x="30" y="18" text-anchor="end" fill="#687285" font-family="DM Mono,monospace" font-size="9">120</text>' +
          '<text x="30" y="113" text-anchor="end" fill="#687285" font-family="DM Mono,monospace" font-size="9">25</text>' +
          '<text x="30" y="161" text-anchor="end" fill="#687285" font-family="DM Mono,monospace" font-size="9">0.0s</text>' +
          '<polyline points="' + bLine + '" fill="none" stroke="#687285" stroke-width="1.3" stroke-dasharray="4 3"/>' +
          '<polyline points="' + hLine + '" fill="none" stroke="#8cb4ff" stroke-width="1.9"/>' +
          '<polyline points="' + dLine + '" fill="none" stroke="#34d399" stroke-width="1.6"/>' +
          '<line x1="' + cx + '" y1="10" x2="' + cx + '" y2="190" stroke="rgba(242,244,248,0.35)" stroke-width="1"/>' +
          '<circle cx="' + cx + '" cy="' + syS(pt.headSpd).toFixed(1) + '" r="3.6" fill="#8cb4ff"/>' +
          '<circle cx="' + cx + '" cy="' + syD(pt.dt).toFixed(1) + '" r="3.4" fill="#34d399"/>';

        var gx = 100 + pt.ay * 32;
        var gy = 100 - pt.ax * 32;
        var dots = track.map(function (p) {
          return '<circle cx="' + (100 + p.ay * 32).toFixed(1) + '" cy="' + (100 - p.ax * 32).toFixed(1) + '" r="1.6" fill="rgba(140,180,255,0.22)"/>';
        }).join("");
        rpGg.innerHTML =
          '<circle cx="100" cy="100" r="68" fill="none" stroke="rgba(255,255,255,0.08)"/>' +
          '<circle cx="100" cy="100" r="36" fill="none" stroke="rgba(255,255,255,0.06)"/>' +
          '<line x1="20" y1="100" x2="180" y2="100" stroke="rgba(255,255,255,0.08)"/>' +
          '<line x1="100" y1="20" x2="100" y2="180" stroke="rgba(255,255,255,0.08)"/>' +
          dots +
          '<circle cx="' + gx.toFixed(1) + '" cy="' + gy.toFixed(1) + '" r="5" fill="#8cb4ff" stroke="#07080b" stroke-width="1.5"/>';
      }

      function stepReplay(ts) {
        if (!playing || document.hidden) { rpRaf = 0; return; }
        if (!lastTs) lastTs = ts;
        var dt = (ts - lastTs) / 1000;
        lastTs = ts;
        progress = (progress + dt * 7.5 * speed) % 100;
        rpRange.value = String(Math.round(progress));
        renderReplay();
        rpRaf = requestAnimationFrame(stepReplay);
      }

      rpPlay.addEventListener("click", function () {
        playing = !playing;
        rpPlay.textContent = playing ? "Pause" : "Play";
        lastTs = 0;
        if (playing) rpRaf = requestAnimationFrame(stepReplay);
      });
      rpRange.addEventListener("input", function () {
        progress = Number(rpRange.value);
        renderReplay();
      });
      document.querySelectorAll("[data-rp-speed]").forEach(function (b) {
        b.addEventListener("click", function () {
          speed = Number(b.dataset.rpSpeed) || 1;
          document.querySelectorAll("[data-rp-speed]").forEach(function (x) {
            x.classList.toggle("is-active", x === b);
          });
        });
      });

      renderReplay();
      window.TalosSite.onCleanup(function () { cancelAnimationFrame(rpRaf); });
    }

    /* --- 2. Interactive Simulation DAG + OpenFOAM Convergence SVG --- */
    var dagKv = document.getElementById("dag-kv");
    var dagTitle = document.getElementById("dag-detail-title");
    var dagHash = document.getElementById("dag-detail-hash");
    var cfdSvg = document.getElementById("cfd-svg");

    var stageData = {
      geometry: {
        title: "Stage metrics · Geometry",
        hash: "derivation 26c39bfd456b",
        rows: [
          ["Watertight manifold", "Valid (0 open edges)", true],
          ["Legality violations", "0 (FSAE 2026)", true],
          ["Frontal area (m²)", "0.1304 (+12.8%)"],
          ["Span / chord envelope", "1134 mm × 460 mm"],
          ["Storage codec", "Mesh Cells v1"],
        ],
      },
      aero: {
        title: "Stage metrics · Aero (OpenFOAM)",
        hash: "derivation 439e073c0b1f",
        rows: [
          ["Solver converged", "Yes (400 iters)", true],
          ["Final pressure residual", "6.4e-5 (< 1e-4)", true],
          ["Wing CL / CD", "−0.8617 / 0.1097"],
          ["Downforce at Vref", "146.68 N"],
          ["Executor", "Slurm · 8 MPI ranks"],
        ],
      },
      aero_map: {
        title: "Stage metrics · Aero map",
        hash: "derivation 3a3bf45ea255",
        rows: [
          ["Full-car CL / CD", "−2.5332 / 0.6624"],
          ["Efficiency (L/D)", "3.8242"],
          ["Front balance (%)", "45.003%", true],
          ["Reference area (m²)", "1.150"],
          ["Matrix shape", "3 × 2 ride-height/yaw"],
        ],
      },
      lap_sim: {
        title: "Stage metrics · Lap simulation",
        hash: "derivation 9e569f8af658",
        rows: [
          ["Weighted lap time (s)", "12.016 (−0.003 s)", true],
          ["FSAE Autocross", "15.524 s (101.5 km/h)"],
          ["FSAE Endurance", "16.257 s (88.2 km/h)"],
          ["FSAE Accel 75 m", "3.884 s (128.3 km/h)"],
          ["FSAE Skidpad", "4.652 s (44.4 km/h)"],
        ],
      },
    };

    function renderStage(id) {
      var s = stageData[id];
      if (!s || !dagKv) return;
      dagTitle.textContent = s.title;
      dagHash.textContent = s.hash;
      dagKv.innerHTML = s.rows.map(function (r) {
        return '<div class="kv-row"><span class="kv-row__k">' + r[0] + '</span><span class="kv-row__v' + (r[2] ? " is-good" : "") + '">' + r[1] + "</span></div>";
      }).join("");
    }
    document.querySelectorAll("[data-dag]").forEach(function (btn) {
      btn.addEventListener("click", function () {
        document.querySelectorAll("[data-dag]").forEach(function (b) {
          var on = b === btn;
          b.classList.toggle("is-active", on);
          b.setAttribute("aria-selected", String(on));
        });
        renderStage(btn.dataset.dag);
      });
    });
    renderStage("aero");

    if (cfdSvg) {
      var w = 420, h = 185, padL = 44, padR = 14, padT = 14, padB = 24;
      var pw = w - padL - padR, ph = h - padT - padB;
      var yLog = function (lg) { return padT + (1 - (lg - -6) / 6) * ph; };
      var xIt = function (it) { return padL + (it / 400) * pw; };
      var out = "";
      [0, -2, -4, -6].forEach(function (lg) {
        var y = yLog(lg);
        out += '<line x1="' + padL + '" y1="' + y.toFixed(1) + '" x2="' + (w - padR) + '" y2="' + y.toFixed(1) + '" stroke="' + (lg === -4 ? "rgba(52,211,153,0.45)" : "rgba(255,255,255,0.07)") + '"' + (lg === -4 ? ' stroke-dasharray="4 3"' : "") + "/>";
        out += '<text x="' + (padL - 6) + '" y="' + (y + 3).toFixed(1) + '" text-anchor="end" fill="#687285" font-family="DM Mono,monospace" font-size="9.5">1e' + lg + "</text>";
      });
      var curves = [
        { col: "#f87171", base: -0.4, end: -4.2, wobble: 0.14 },
        { col: "#8cb4ff", base: -0.8, end: -4.75, wobble: 0.1 },
        { col: "#34d399", base: -1.1, end: -5.15, wobble: 0.08 },
        { col: "#f59e0b", base: -0.9, end: -4.5, wobble: 0.12 },
      ];
      curves.forEach(function (c, idx) {
        var pts = [];
        for (var it = 0; it <= 400; it += 16) {
          var u = it / 400;
          var lg = c.base + (c.end - c.base) * Math.pow(u, 0.58) + Math.sin(u * 22 + idx) * c.wobble * (1 - u * 0.7);
          pts.push(xIt(it).toFixed(1) + "," + yLog(lg).toFixed(1));
        }
        out += '<polyline points="' + pts.join(" ") + '" fill="none" stroke="' + c.col + '" stroke-width="1.65" stroke-linejoin="round"/>';
      });
      out += '<text x="' + padL + '" y="' + (h - 6) + '" fill="#687285" font-family="DM Mono,monospace" font-size="9.5">iter 0</text>';
      out += '<text x="' + (w - padR) + '" y="' + (h - 6) + '" text-anchor="end" fill="#687285" font-family="DM Mono,monospace" font-size="9.5">iter 400</text>';
      cfdSvg.innerHTML = out;
    }

    /* --- 3. Pull Request interactive merge preview --- */
    var mergeBtn = document.getElementById("pr-merge-btn");
    var prBadge = document.getElementById("pr-state-badge");
    var prNote = document.getElementById("pr-merge-note");
    if (mergeBtn && prBadge && prNote) {
      var merged = false;
      mergeBtn.addEventListener("click", function () {
        merged = !merged;
        prBadge.textContent = merged ? "Merged" : "Open";
        prBadge.className = merged ? "badge-info" : "badge-pass";
        mergeBtn.textContent = merged ? "Reset preview" : "Merge into main";
        prNote.textContent = merged
          ? "Fast-forwarded main → e6189a5b · webhook delivered"
          : "Fast-forward ready · webhook → Discord #aero";
      });
    }
  }

  window.TalosSite.onReady(initTour);
})();
