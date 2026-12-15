/* ==========================================================================
   TalosCI — Interactive HTML Workbench Mockups + GSAP & Lenis Choreography
   ========================================================================== */
(function () {
  "use strict";

  var REDUCED =
    window.matchMedia && window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  var cleanupFns = [];

  /* ------------------------------------------------------------------------
     1. Mobile navigation sheet
     ------------------------------------------------------------------------ */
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

  /* ------------------------------------------------------------------------
     2. Interactive 3D FSAE Dual-Element Rear Wing Canvas (Hero Workbench)
     ------------------------------------------------------------------------ */
  function initWingViewport() {
    var canvas = document.getElementById("wing-canvas");
    if (!canvas) return;
    var ctx = canvas.getContext("2d");
    if (!ctx) return;

    var state = {
      yaw: -0.58,
      pitch: 0.42,
      targetYaw: -0.58,
      targetPitch: 0.42,
      mode: "heatmap", // heatmap | wire | solid
      legality: true,
      grid: true,
      spin: false,
      dragging: false,
      visible: true,
      lastX: 0,
      lastY: 0,
    };

    var presets = {
      iso: { yaw: -0.58, pitch: 0.42 },
      front: { yaw: 0.0, pitch: 0.14 },
      side: { yaw: -1.55, pitch: 0.12 },
      top: { yaw: -0.02, pitch: 1.38 },
    };

    // Build parametric dual-element rear wing quads + endplates
    function buildWingQuads() {
      var quads = [];
      var spanSegs = 22;
      var chordSegs = 8;
      var halfSpan = 1.68;

      function airfoilY(u, camber, thick) {
        var yt = thick * (2.969 * Math.sqrt(Math.max(u, 0)) - 1.26 * u - 3.516 * u * u + 2.843 * u * u * u - 1.015 * Math.pow(u, 4));
        var yc = camber * 4 * u * (1 - u);
        return -(yc + yt * 0.65);
      }

      function addElement(x0, y0, chord, aoaDeg, isFlap) {
        var rad = (aoaDeg * Math.PI) / 180;
        var cosA = Math.cos(rad);
        var sinA = Math.sin(rad);
        for (var i = 0; i < spanSegs; i++) {
          var z0 = -halfSpan + (i / spanSegs) * halfSpan * 2;
          var z1 = -halfSpan + ((i + 1) / spanSegs) * halfSpan * 2;
          for (var j = 0; j < chordSegs; j++) {
            var u0 = j / chordSegs;
            var u1 = (j + 1) / chordSegs;
            var lx0 = u0 * chord;
            var ly0 = airfoilY(u0, isFlap ? 0.12 : 0.09, isFlap ? 0.14 : 0.12);
            var lx1 = u1 * chord;
            var ly1 = airfoilY(u1, isFlap ? 0.12 : 0.09, isFlap ? 0.14 : 0.12);

            var px0 = x0 + lx0 * cosA - ly0 * sinA;
            var py0 = y0 + lx0 * sinA + ly0 * cosA;
            var px1 = x0 + lx1 * cosA - ly1 * sinA;
            var py1 = y0 + lx1 * sinA + ly1 * cosA;

            // Hausdorff shift concentrates cleanly along the rotated flap trailing edge
            var heat = isFlap ? Math.min(1, Math.max(0, (u0 + u1) * 0.56)) : 0.0;
            quads.push({
              pts: [
                [px0, py0, z0],
                [px1, py1, z0],
                [px1, py1, z1],
                [px0, py0, z1],
              ],
              heat: heat,
              kind: isFlap ? "flap" : "main",
            });
          }
        }
      }

      // Mainplane + high-downforce upper flap
      addElement(-0.76, -0.18, 0.92, 9, false);
      addElement(0.06, 0.06, 0.68, 28, true);

      // Left and right endplates (subdivided for clean z-sorting)
      [-halfSpan - 0.015, halfSpan + 0.015].forEach(function (zSide) {
        var nx = 4;
        var ny = 3;
        for (var ix = 0; ix < nx; ix++) {
          for (var iy = 0; iy < ny; iy++) {
            var xA = -0.88 + (ix / nx) * 1.72;
            var xB = -0.88 + ((ix + 1) / nx) * 1.72;
            var yA = -0.44 + (iy / ny) * 1.04;
            var yB = -0.44 + ((iy + 1) / ny) * 1.04;
            quads.push({
              pts: [
                [xA, yA, zSide],
                [xB, yA, zSide],
                [xB, yB, zSide],
                [xA, yB, zSide],
              ],
              heat: 0,
              kind: "endplate",
            });
          }
        }
      });

      return quads;
    }

    var quads = buildWingQuads();

    function heatColor(t, shade) {
      var stops = [
        [37, 99, 235],
        [6, 182, 212],
        [34, 197, 94],
        [245, 158, 11],
        [239, 68, 68],
      ];
      var s = Math.max(0, Math.min(1, t)) * (stops.length - 1);
      var i = Math.min(stops.length - 2, Math.floor(s));
      var f = s - i;
      var c0 = stops[i];
      var c1 = stops[i + 1];
      var r = Math.round((c0[0] + (c1[0] - c0[0]) * f) * shade);
      var g = Math.round((c0[1] + (c1[1] - c0[1]) * f) * shade);
      var b = Math.round((c0[2] + (c1[2] - c0[2]) * f) * shade);
      return "rgb(" + r + "," + g + "," + b + ")";
    }

    var W = 600;
    var H = 410;
    function resize() {
      var rect = canvas.getBoundingClientRect();
      if (!rect.width || !rect.height) return;
      var dpr = Math.min(window.devicePixelRatio || 1, 2);
      W = rect.width;
      H = rect.height;
      canvas.width = Math.round(W * dpr);
      canvas.height = Math.round(H * dpr);
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    }

    function project(p) {
      var cy = Math.cos(state.yaw);
      var sy = Math.sin(state.yaw);
      var cp = Math.cos(state.pitch);
      var sp = Math.sin(state.pitch);

      var x1 = p[0] * cy - p[2] * sy;
      var z1 = p[0] * sy + p[2] * cy;
      var y2 = p[1] * cp - z1 * sp;
      var z2 = p[1] * sp + z1 * cp;

      var dist = 5.4;
      var fov = Math.min(W, H) * 1.18;
      var scale = fov / (dist + z2);
      return {
        x: W * 0.5 + x1 * scale,
        y: H * 0.52 - y2 * scale,
        z: z2,
      };
    }

    function drawLine3D(a, b, stroke, width, dash) {
      var pa = project(a);
      var pb = project(b);
      ctx.save();
      ctx.strokeStyle = stroke;
      ctx.lineWidth = width || 1;
      if (dash) ctx.setLineDash(dash);
      ctx.beginPath();
      ctx.moveTo(pa.x, pa.y);
      ctx.lineTo(pb.x, pb.y);
      ctx.stroke();
      ctx.restore();
    }

    function render() {
      ctx.clearRect(0, 0, W, H);

      // Floor grid
      if (state.grid) {
        var gY = -0.62;
        for (var g = -2.4; g <= 2.41; g += 0.4) {
          var alpha = Math.abs(g) < 0.01 ? 0.14 : 0.055;
          drawLine3D([g, gY, -2.4], [g, gY, 2.4], "rgba(242,244,248," + alpha + ")", 1);
          drawLine3D([-2.4, gY, g], [2.4, gY, g], "rgba(242,244,248," + alpha + ")", 1);
        }
      }

      // FSAE 2026 legality bounding box
      if (state.legality) {
        var bx0 = -1.05, bx1 = 1.02, by0 = -0.56, by1 = 0.78, bz0 = -1.85, bz1 = 1.85;
        var c = [
          [bx0, by0, bz0], [bx1, by0, bz0], [bx1, by0, bz1], [bx0, by0, bz1],
          [bx0, by1, bz0], [bx1, by1, bz0], [bx1, by1, bz1], [bx0, by1, bz1],
        ];
        var edges = [
          [0,1],[1,2],[2,3],[3,0],[4,5],[5,6],[6,7],[7,4],[0,4],[1,5],[2,6],[3,7],
        ];
        edges.forEach(function (e) {
          drawLine3D(c[e[0]], c[e[1]], "rgba(140,180,255,0.22)", 1, [4, 4]);
        });
      }

      // Origin XYZ triad
      var o = [-1.45, -0.58, -1.6];
      drawLine3D(o, [o[0] + 0.42, o[1], o[2]], "rgba(248,113,113,0.75)", 1.5);
      drawLine3D(o, [o[0], o[1] + 0.42, o[2]], "rgba(52,211,153,0.75)", 1.5);
      drawLine3D(o, [o[0], o[1], o[2] + 0.42], "rgba(140,180,255,0.85)", 1.5);

      // Project & depth-sort wing quads
      var projected = quads.map(function (q) {
        var ps = q.pts.map(project);
        var avgZ = (ps[0].z + ps[1].z + ps[2].z + ps[3].z) * 0.25;
        return { q: q, ps: ps, z: avgZ };
      });
      projected.sort(function (a, b) { return b.z - a.z; });

      for (var k = 0; k < projected.length; k++) {
        var item = projected[k];
        var ps = item.ps;
        ctx.beginPath();
        ctx.moveTo(ps[0].x, ps[0].y);
        ctx.lineTo(ps[1].x, ps[1].y);
        ctx.lineTo(ps[2].x, ps[2].y);
        ctx.lineTo(ps[3].x, ps[3].y);
        ctx.closePath();

        var depthShade = Math.max(0.68, Math.min(1.06, 0.94 - item.z * 0.08));
        if (state.mode === "wire") {
          ctx.fillStyle = item.q.heat > 0.06 ? "rgba(140,180,255,0.12)" : "rgba(242,244,248,0.03)";
          ctx.fill();
          ctx.strokeStyle = item.q.heat > 0.06 ? heatColor(item.q.heat, 1) : "rgba(180,192,212,0.34)";
          ctx.lineWidth = item.q.heat > 0.06 ? 1.1 : 0.75;
          ctx.stroke();
        } else if (state.mode === "solid") {
          var v = Math.round((item.q.kind === "endplate" ? 136 : 196) * depthShade);
          ctx.fillStyle = "rgb(" + v + "," + Math.round(v * 1.02) + "," + Math.round(v * 1.06) + ")";
          ctx.fill();
          ctx.strokeStyle = "rgba(15,18,24,0.22)";
          ctx.lineWidth = 0.6;
          ctx.stroke();
        } else {
          // Heatmap + Base
          if (item.q.heat > 0.05) {
            ctx.fillStyle = heatColor(item.q.heat, depthShade);
            ctx.fill();
            ctx.strokeStyle = "rgba(7,8,11,0.24)";
            ctx.lineWidth = 0.55;
            ctx.stroke();
          } else {
            var baseV = Math.round((item.q.kind === "endplate" ? 126 : 198) * depthShade);
            ctx.fillStyle = "rgb(" + baseV + "," + Math.round(baseV * 1.02) + "," + Math.round(baseV * 1.07) + ")";
            ctx.fill();
            ctx.strokeStyle = "rgba(7,8,11,0.18)";
            ctx.lineWidth = 0.5;
            ctx.stroke();
          }
        }
      }
    }

    var rafId = 0;
    function tick() {
      if (!state.visible || document.hidden) {
        rafId = 0;
        return;
      }
      if (state.spin && !state.dragging && !REDUCED) {
        state.targetYaw += 0.0045;
      }
      var dy = state.targetYaw - state.yaw;
      var dp = state.targetPitch - state.pitch;
      var moving = Math.abs(dy) > 0.0008 || Math.abs(dp) > 0.0008 || (state.spin && !REDUCED);
      state.yaw += dy * 0.14;
      state.pitch += dp * 0.14;
      render();
      if (moving) {
        rafId = requestAnimationFrame(tick);
      } else {
        rafId = 0;
      }
    }
    function schedule() {
      if (!rafId && state.visible && !document.hidden) rafId = requestAnimationFrame(tick);
    }

    // Pointer drag orbit
    canvas.addEventListener("pointerdown", function (e) {
      if (state.dragging) return;
      state.dragging = true;
      state.lastX = e.clientX;
      state.lastY = e.clientY;
      canvas.setPointerCapture(e.pointerId);
      schedule();
    });
    canvas.addEventListener("pointermove", function (e) {
      if (!state.dragging) return;
      var dx = e.clientX - state.lastX;
      var dy = e.clientY - state.lastY;
      state.lastX = e.clientX;
      state.lastY = e.clientY;
      state.targetYaw += dx * 0.0085;
      state.targetPitch = Math.max(-0.2, Math.min(1.45, state.targetPitch + dy * 0.0075));
      schedule();
    });
    function endDrag() { state.dragging = false; }
    canvas.addEventListener("pointerup", endDrag);
    canvas.addEventListener("pointercancel", endDrag);

    // Camera presets
    var wb = document.getElementById("hero-wb");
    wb.querySelectorAll("[data-cam]").forEach(function (btn) {
      btn.addEventListener("click", function () {
        var p = presets[btn.dataset.cam];
        if (!p) return;
        state.targetYaw = p.yaw;
        state.targetPitch = p.pitch;
        wb.querySelectorAll("[data-cam]").forEach(function (b) {
          var active = b === btn;
          b.classList.toggle("is-active", active);
          b.setAttribute("aria-pressed", String(active));
        });
        schedule();
      });
    });

    // Shading modes
    wb.querySelectorAll("[data-mode]").forEach(function (btn) {
      btn.addEventListener("click", function () {
        state.mode = btn.dataset.mode;
        wb.querySelectorAll("[data-mode]").forEach(function (b) {
          var active = b === btn;
          b.classList.toggle("is-active", active);
          b.setAttribute("aria-pressed", String(active));
        });
        render();
      });
    });

    // Toggles
    wb.querySelectorAll("[data-toggle]").forEach(function (btn) {
      btn.addEventListener("click", function () {
        var key = btn.dataset.toggle;
        state[key] = !state[key];
        btn.classList.toggle("is-active", state[key]);
        btn.setAttribute("aria-pressed", String(state[key]));
        if (key === "spin" && state.spin) schedule();
        else render();
      });
    });

    // Inspector Rail tabs (Gates / Geometry)
    var railTabs = wb.querySelectorAll(".wb-rail__tab");
    railTabs.forEach(function (tab) {
      tab.addEventListener("click", function () {
        railTabs.forEach(function (t) {
          var on = t === tab;
          t.classList.toggle("is-active", on);
          t.setAttribute("aria-selected", String(on));
          var panel = document.getElementById(t.getAttribute("aria-controls"));
          if (panel) panel.hidden = !on;
        });
      });
    });

    // Pause when offscreen or hidden
    var io = new IntersectionObserver(function (entries) {
      state.visible = entries[0] && entries[0].isIntersecting;
      if (state.visible) schedule();
    }, { threshold: 0.05 });
    io.observe(canvas);

    var onVis = function () { if (!document.hidden && state.visible) schedule(); };
    var onResize = function () { resize(); render(); };
    document.addEventListener("visibilitychange", onVis);
    window.addEventListener("resize", onResize);

    resize();
    render();

    cleanupFns.push(function () {
      cancelAnimationFrame(rafId);
      io.disconnect();
      document.removeEventListener("visibilitychange", onVis);
      window.removeEventListener("resize", onResize);
    });
  }

  /* ------------------------------------------------------------------------
     3. Interactive Parameter Workbench & 2D Aero Map Matrices
     ------------------------------------------------------------------------ */
  function initParamWorkbench() {
    var frame = document.getElementById("pw-frame");
    var impList = document.getElementById("imp-list");
    var impReadout = document.getElementById("imp-readout");
    var mxTable = document.getElementById("mx-table");
    var mxStats = document.getElementById("mx-stats");
    var mxSvg = document.getElementById("mx-svg");
    var mxReadout = document.getElementById("mx-readout");
    var mxChartLbl = document.getElementById("mx-chart-lbl");
    if (!frame || !impList || !mxTable || !mxSvg) return;

    var impacts = [
      { id: "flap.aoa_deg", label: "Flap · AoA (°)", kind: "in", pct: 33.3, base: "18", head: "24", delta: "+6" },
      { id: "cd", label: "Nominal · CD", kind: "out", pct: 20.0, base: "0.0914", head: "0.1097", delta: "+0.0183" },
      { id: "cd_polar", label: "CD grid (mean) · Wing", kind: "out", pct: 19.8, base: "0.0920", head: "0.1102", delta: "+0.0182", grid: "cd_polar" },
      { id: "l_over_d", label: "Nominal · L/D", kind: "out", pct: -13.6, base: "9.090", head: "7.856", delta: "-1.233" },
      { id: "frontal_area", label: "Frontal area (m²)", kind: "out", pct: 12.8, base: "0.1156", head: "0.1304", delta: "+0.0148" },
      { id: "cl", label: "Lift coefficient (CL)", kind: "out", pct: 3.7, base: "-0.831", head: "-0.862", delta: "-0.031" },
      { id: "front_balance_pct", label: "Front balance (%)", kind: "out", pct: -0.5, base: "45.25", head: "45.00", delta: "-0.24" },
    ];

    var matrices = {
      cd_map: {
        label: "CD grid (Full car)",
        base: [[0.65535, 0.65581], [0.65534, 0.65580], [0.65533, 0.65579]],
        head: [[0.66242, 0.66283], [0.66241, 0.66282], [0.66240, 0.66281]],
      },
      cl_map: {
        label: "CL grid (Full car)",
        base: [[-2.6269, -2.6248], [-2.5212, -2.5190], [-2.4132, -2.4112]],
        head: [[-2.6388, -2.6366], [-2.5332, -2.5311], [-2.4251, -2.4230]],
      },
      bal_map: {
        label: "Front balance map (%)",
        base: [[45.910, 45.882], [45.245, 45.218], [44.575, 44.549]],
        head: [[45.669, 45.641], [45.003, 44.976], [44.333, 44.307]],
      },
      cd_polar: {
        label: "CD grid (Wing polar)",
        base: [[0.0919, 0.0924], [0.0914, 0.0919], [0.0911, 0.0916]],
        head: [[0.1101, 0.1106], [0.1097, 0.1102], [0.1094, 0.1099]],
      },
    };

    var activeMatrix = "cd_map";
    var activeMode = "head";
    var hoveredCell = null;
    var activeRowId = "flap.aoa_deg";

    function fmt(v, digits) {
      return Number(v.toFixed(digits != null ? digits : 4)).toString();
    }
    function fmtSigned(v) {
      var n = Number(v.toPrecision(4));
      return (n > 0 ? "+" : "") + n;
    }

    // Theme switcher inside section 2
    document.querySelectorAll("[data-pw-theme]").forEach(function (btn) {
      btn.addEventListener("click", function () {
        var dark = btn.dataset.pwTheme === "dark";
        frame.classList.toggle("is-dark", dark);
        document.querySelectorAll("[data-pw-theme]").forEach(function (b) {
          var on = b === btn;
          b.classList.toggle("is-active", on);
          b.setAttribute("aria-pressed", String(on));
        });
        renderImpacts();
        renderMatrix();
      });
    });

    function highlightTableRow(id) {
      activeRowId = id;
      frame.querySelectorAll("[data-pw-row]").forEach(function (tr) {
        tr.classList.toggle("is-hi", tr.dataset.pwRow === id);
      });
      impList.querySelectorAll(".imp-row").forEach(function (b) {
        b.classList.toggle("is-hi", b.dataset.impId === id);
      });
    }

    function renderImpacts() {
      var isDark = frame.classList.contains("is-dark");
      var maxAbs = 33.3;
      var axisCol = isDark ? "rgba(255,255,255,0.16)" : "rgba(11,14,20,0.18)";
      var trackCol = isDark ? "rgba(255,255,255,0.06)" : "rgba(11,14,20,0.08)";
      var posCol = isDark ? "#8cb4ff" : "#2563eb";
      var negCol = isDark ? "#f59e0b" : "#d97706";

      impList.innerHTML = impacts.map(function (it) {
        var frac = Math.min(Math.abs(it.pct) / maxAbs, 1);
        var half = 68;
        var mid = 75;
        var w = Math.max(4, frac * half);
        var pos = it.pct >= 0;
        var x = pos ? mid : mid - w;
        var cx = pos ? mid + w : mid - w;
        var fill = pos ? posCol : negCol;
        var pctStr = (it.pct > 0 ? "+" : "") + it.pct.toFixed(1) + "%";
        return (
          '<button type="button" role="listitem" class="imp-row' + (it.id === activeRowId ? " is-hi" : "") + '" data-imp-id="' + it.id + '">' +
          '<span class="imp-name"><span class="imp-dot imp-dot--' + it.kind + '"></span><span>' + it.label + "</span></span>" +
          '<svg viewBox="0 0 150 18" width="150" height="18" aria-hidden="true">' +
          '<line x1="6" y1="9" x2="144" y2="9" stroke="' + trackCol + '" stroke-width="1"/>' +
          '<line x1="' + mid + '" y1="2" x2="' + mid + '" y2="16" stroke="' + axisCol + '" stroke-width="1.2"/>' +
          '<rect x="' + x.toFixed(1) + '" y="6" width="' + w.toFixed(1) + '" height="6" rx="2" fill="' + fill + '"/>' +
          '<circle cx="' + cx.toFixed(1) + '" cy="9" r="3" fill="' + fill + '"/>' +
          "</svg>" +
          '<span class="imp-vals mono"><span class="imp-pct">' + pctStr + '</span><span class="imp-pair">' + it.base + " &rarr; " + it.head + "</span></span>" +
          "</button>"
        );
      }).join("");

      impList.querySelectorAll(".imp-row").forEach(function (btn, idx) {
        var it = impacts[idx];
        btn.addEventListener("mouseenter", function () {
          impReadout.textContent = it.base + " → " + it.head + " (" + it.delta + ")";
        });
        btn.addEventListener("mouseleave", function () {
          impReadout.textContent = "46 numeric shifts";
        });
        btn.addEventListener("click", function () {
          highlightTableRow(it.id);
          if (it.grid) selectMatrix(it.grid);
        });
      });
    }

    function selectMatrix(id) {
      if (!matrices[id]) return;
      activeMatrix = id;
      hoveredCell = null;
      frame.querySelectorAll("[data-mx-id]").forEach(function (b) {
        var on = b.dataset.mxId === id;
        b.classList.toggle("is-active", on);
        b.setAttribute("aria-selected", String(on));
      });
      renderMatrix();
    }

    function renderMatrix() {
      var m = matrices[activeMatrix];
      var isDark = frame.classList.contains("is-dark");
      var rows = m.head.length;
      var cols = m.head[0].length;
      var delta = [];
      var sum = 0;
      var maxAbs = 0;
      var minShow = Infinity;
      var maxShow = -Infinity;

      for (var r = 0; r < rows; r++) {
        delta[r] = [];
        for (var c = 0; c < cols; c++) {
          var d = m.head[r][c] - m.base[r][c];
          delta[r][c] = d;
          sum += d;
          if (Math.abs(d) > maxAbs) maxAbs = Math.abs(d);
          var v = activeMode === "delta" ? d : activeMode === "head" ? m.head[r][c] : m.base[r][c];
          if (v < minShow) minShow = v;
          if (v > maxShow) maxShow = v;
        }
      }
      var mean = sum / (rows * cols);

      // Update readout
      if (hoveredCell) {
        var hr = hoveredCell[0], hc = hoveredCell[1];
        mxReadout.textContent =
          "R" + (hr + 1) + "·C" + (hc + 1) + ": " + fmt(m.base[hr][hc], 5) +
          " → " + fmt(m.head[hr][hc], 5) + " (" + fmtSigned(delta[hr][hc]) + ")";
      } else {
        mxReadout.textContent = (activeMode === "delta" ? "Δ " : "") + fmt(minShow, 5) + " – " + fmt(maxShow, 5);
      }

      // Render snug compact table
      var th = "<thead><tr><th></th><th>C1</th><th>C2</th></tr></thead><tbody>";
      for (var r2 = 0; r2 < rows; r2++) {
        th += "<tr><th>R" + (r2 + 1) + "</th>";
        for (var c2 = 0; c2 < cols; c2++) {
          var val = activeMode === "delta" ? fmtSigned(delta[r2][c2]) : fmt(activeMode === "head" ? m.head[r2][c2] : m.base[r2][c2], 5);
          var cls = [];
          if (activeMode === "delta") cls.push(delta[r2][c2] >= 0 ? "tint-pos" : "tint-neg");
          if (hoveredCell && hoveredCell[0] === r2 && hoveredCell[1] === c2) cls.push("is-hov");
          th += '<td data-cell="' + r2 + "," + c2 + '"' + (cls.length ? ' class="' + cls.join(" ") + '"' : "") + ">" + val + "</td>";
        }
        th += "</tr>";
      }
      th += "</tbody>";
      mxTable.innerHTML = th;
      mxStats.textContent = "Mean Δ " + fmtSigned(mean) + "   Peak |Δ| " + fmt(maxAbs, 5);

      mxTable.querySelectorAll("td[data-cell]").forEach(function (td) {
        var parts = td.dataset.cell.split(",").map(Number);
        td.addEventListener("mouseenter", function () { hoveredCell = parts; renderMatrix(); });
        td.addEventListener("mouseleave", function () { hoveredCell = null; renderMatrix(); });
      });

      // Render SVG chart
      var w = 330, h = 144, padL = 56, padR = 14, padT = 14, padB = 22;
      var plotW = w - padL - padR, plotH = h - padT - padB;
      var gridCol = isDark ? "rgba(255,255,255,0.08)" : "rgba(11,14,20,0.09)";
      var axisCol = isDark ? "rgba(255,255,255,0.2)" : "rgba(11,14,20,0.22)";
      var txtCol = isDark ? "#8b95a7" : "#647084";
      var seriesCol = ["#3b82f6", "#f59e0b"];
      var svg = "";

      if (activeMode === "delta") {
        mxChartLbl.textContent = "Cell shift (Δ) by station";
        var bound = Math.max(maxAbs * 1.25, 1e-5);
        var yD = function (v) { return padT + ((bound - v) / (2 * bound)) * plotH; };
        var zeroY = yD(0);
        [bound, 0, -bound].forEach(function (tk, i) {
          var y = yD(tk);
          svg += '<line x1="' + padL + '" y1="' + y.toFixed(1) + '" x2="' + (w - padR) + '" y2="' + y.toFixed(1) + '" stroke="' + (i === 1 ? axisCol : gridCol) + '" stroke-width="' + (i === 1 ? 1.2 : 1) + '"/>';
          svg += '<text x="' + (padL - 6) + '" y="' + (y + 3).toFixed(1) + '" text-anchor="end" fill="' + txtCol + '" font-family="DM Mono,monospace" font-size="9.5">' + (i === 1 ? "0" : fmtSigned(tk)) + "</text>";
        });
        var grpW = plotW / rows;
        var bw = 22;
        for (var r3 = 0; r3 < rows; r3++) {
          var cx = padL + (r3 + 0.5) * grpW;
          for (var c3 = 0; c3 < cols; c3++) {
            var yv = yD(delta[r3][c3]);
            var ry = Math.min(zeroY, yv);
            var rh = Math.max(Math.abs(yv - zeroY), 2);
            var rx = cx - bw - 2 + c3 * (bw + 4);
            var act = hoveredCell && hoveredCell[0] === r3 && hoveredCell[1] === c3;
            svg += '<rect data-svg-cell="' + r3 + "," + c3 + '" x="' + rx.toFixed(1) + '" y="' + ry.toFixed(1) + '" width="' + bw + '" height="' + rh.toFixed(1) + '" rx="2" fill="' + seriesCol[c3] + '" fill-opacity="' + (act ? 1 : 0.82) + '"' + (act ? ' stroke="' + (isDark ? "#f2f4f8" : "#0b0e14") + '" stroke-width="1.5"' : "") + ' style="cursor:pointer"/>';
          }
          svg += '<text x="' + cx.toFixed(1) + '" y="' + (h - 5) + '" text-anchor="middle" fill="' + txtCol + '" font-family="DM Mono,monospace" font-size="9.5">R' + (r3 + 1) + "</text>";
        }
      } else {
        mxChartLbl.textContent = "Base (dashed) vs Head (solid)";
        var lo = Infinity, hi = -Infinity;
        for (var r4 = 0; r4 < rows; r4++) {
          for (var c4 = 0; c4 < cols; c4++) {
            lo = Math.min(lo, m.base[r4][c4], m.head[r4][c4]);
            hi = Math.max(hi, m.base[r4][c4], m.head[r4][c4]);
          }
        }
        var sp = Math.max(hi - lo, Math.abs(hi) * 0.015, 1e-5);
        var yMin = lo - sp * 0.2, yMax = hi + sp * 0.2;
        var yV = function (v) { return padT + (1 - (v - yMin) / (yMax - yMin)) * plotH; };
        var xR = function (r) { return padL + (r / (rows - 1)) * plotW; };
        [yMax, (yMin + yMax) / 2, yMin].forEach(function (tk) {
          var y = yV(tk);
          svg += '<line x1="' + padL + '" y1="' + y.toFixed(1) + '" x2="' + (w - padR) + '" y2="' + y.toFixed(1) + '" stroke="' + gridCol + '" stroke-width="1"/>';
          svg += '<text x="' + (padL - 6) + '" y="' + (y + 3).toFixed(1) + '" text-anchor="end" fill="' + txtCol + '" font-family="DM Mono,monospace" font-size="9.5">' + fmt(tk, 4) + "</text>";
        });
        for (var c5 = 0; c5 < cols; c5++) {
          var bPts = m.base.map(function (row, r) { return xR(r).toFixed(1) + "," + yV(row[c5]).toFixed(1); });
          var hPts = m.head.map(function (row, r) { return xR(r).toFixed(1) + "," + yV(row[c5]).toFixed(1); });
          var poly = hPts.concat(bPts.slice().reverse()).join(" ");
          svg += '<polygon points="' + poly + '" fill="' + seriesCol[c5] + '" fill-opacity="0.12"/>';
          svg += '<polyline points="' + bPts.join(" ") + '" fill="none" stroke="' + seriesCol[c5] + '" stroke-width="' + (activeMode === "base" ? 2 : 1.35) + '" stroke-dasharray="4 3" opacity="' + (activeMode === "base" ? 0.95 : 0.6) + '"/>';
          svg += '<polyline points="' + hPts.join(" ") + '" fill="none" stroke="' + seriesCol[c5] + '" stroke-width="2" stroke-linejoin="round"/>';
          for (var r5 = 0; r5 < rows; r5++) {
            var isH = hoveredCell && hoveredCell[0] === r5 && hoveredCell[1] === c5;
            svg += '<circle data-svg-cell="' + r5 + "," + c5 + '" cx="' + xR(r5).toFixed(1) + '" cy="' + yV(m.head[r5][c5]).toFixed(1) + '" r="' + (isH ? 4.5 : 3.1) + '" fill="' + seriesCol[c5] + '" stroke="' + (isH ? (isDark ? "#f2f4f8" : "#0b0e14") : (isDark ? "#0a0c10" : "#ffffff")) + '" stroke-width="1.4" style="cursor:pointer"/>';
          }
        }
        for (var r6 = 0; r6 < rows; r6++) {
          svg += '<text x="' + xR(r6).toFixed(1) + '" y="' + (h - 5) + '" text-anchor="middle" fill="' + txtCol + '" font-family="DM Mono,monospace" font-size="9.5">R' + (r6 + 1) + "</text>";
        }
      }

      mxSvg.innerHTML = svg;
      mxSvg.querySelectorAll("[data-svg-cell]").forEach(function (el) {
        var parts = el.dataset.svgCell.split(",").map(Number);
        el.addEventListener("mouseenter", function () { hoveredCell = parts; renderMatrix(); });
        el.addEventListener("mouseleave", function () { hoveredCell = null; renderMatrix(); });
      });
    }

    // Wire matrix tabs, mode buttons, and table row clicks
    frame.querySelectorAll("[data-mx-id]").forEach(function (btn) {
      btn.addEventListener("click", function () { selectMatrix(btn.dataset.mxId); });
    });
    frame.querySelectorAll("[data-mx-mode]").forEach(function (btn) {
      btn.addEventListener("click", function () {
        activeMode = btn.dataset.mxMode;
        frame.querySelectorAll("[data-mx-mode]").forEach(function (b) {
          var on = b === btn;
          b.classList.toggle("is-active", on);
          b.setAttribute("aria-pressed", String(on));
        });
        renderMatrix();
      });
    });
    frame.querySelectorAll("[data-pw-row]").forEach(function (tr) {
      tr.addEventListener("click", function () {
        highlightTableRow(tr.dataset.pwRow);
        if (tr.dataset.pwGrid) selectMatrix(tr.dataset.pwGrid);
      });
    });

    renderImpacts();
    highlightTableRow("flap.aoa_deg");
    renderMatrix();
  }

  /* ------------------------------------------------------------------------
     4. Interactive 4-Screen Workbench Tour (Replay, CFD DAG, PRs, ATR)
     ------------------------------------------------------------------------ */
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

    /* --- 4a. Live Synchronized Lap Replay --- */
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

        // Track map SVG
        var pathPts = track.map(function (p) { return p.x.toFixed(1) + "," + p.y.toFixed(1); }).join(" ");
        rpMap.innerHTML =
          '<polygon points="' + pathPts + '" fill="none" stroke="rgba(255,255,255,0.08)" stroke-width="11" stroke-linejoin="round"/>' +
          '<polygon points="' + pathPts + '" fill="none" stroke="rgba(242,244,248,0.34)" stroke-width="2" stroke-linejoin="round"/>' +
          '<rect x="' + (bpt.x - 4.5).toFixed(1) + '" y="' + (bpt.y - 4.5).toFixed(1) + '" width="9" height="9" transform="rotate(45 ' + bpt.x.toFixed(1) + " " + bpt.y.toFixed(1) + ')" fill="#f2f4f8" stroke="#07080b" stroke-width="1.5"/>' +
          '<circle cx="' + pt.x.toFixed(1) + '" cy="' + pt.y.toFixed(1) + '" r="8" fill="rgba(140,180,255,0.24)"/>' +
          '<circle cx="' + pt.x.toFixed(1) + '" cy="' + pt.y.toFixed(1) + '" r="4.8" fill="#8cb4ff" stroke="#07080b" stroke-width="1.5"/>';

        // Speed + delta trace SVG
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

        // G-G Friction Envelope SVG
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
      cleanupFns.push(function () { cancelAnimationFrame(rpRaf); });
    }

    /* --- 4b. Interactive Simulation DAG + OpenFOAM Convergence SVG --- */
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

    /* --- 4c. Pull Request interactive merge preview --- */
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

  /* ------------------------------------------------------------------------
     5. Tactile copy buttons (Emil Kowalski micro-interaction)
     ------------------------------------------------------------------------ */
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

  /* ------------------------------------------------------------------------
     6. GSAP + ScrollTrigger + Lenis Choreography (bypassed on reduced motion)
     ------------------------------------------------------------------------ */
  function initMotion() {
    if (REDUCED || typeof window.gsap === "undefined") return;
    var gsap = window.gsap;
    var ScrollTrigger = window.ScrollTrigger;
    if (ScrollTrigger) gsap.registerPlugin(ScrollTrigger);

    // Single smooth-scroll engine (Lenis) synced with GSAP ticker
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

      // Anchor jumps through Lenis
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

      cleanupFns.push(function () {
        gsap.ticker.remove(onTick);
        lenis.destroy();
      });
    }

    // Hero entrance (keeps nav & copy immediately legible, crisp stagger)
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

    // Section reveals (fire once)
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

      // Manifesto word-by-word scroll emphasis (preserves accessible aria-label)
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
      cleanupFns.push(function () {
        ScrollTrigger.getAll().forEach(function (st) { st.kill(); });
      });
    }
  }

  document.addEventListener("DOMContentLoaded", function () {
    initNav();
    initWingViewport();
    initParamWorkbench();
    initTour();
    initCopyButtons();
    initMotion();
  });

  window.addEventListener("pagehide", function () {
    cleanupFns.forEach(function (fn) { try { fn(); } catch (_) {} });
  });
})();
