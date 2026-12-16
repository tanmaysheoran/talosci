/* ==========================================================================
   TalosCI Showcase — Interactive 3D FSAE Dual-Element Rear Wing Canvas
   ========================================================================== */
(function () {
  "use strict";

  function initWingViewport() {
    var canvas = document.getElementById("wing-canvas");
    if (!canvas) return;
    var ctx = canvas.getContext("2d");
    if (!ctx) return;

    var REDUCED = window.TalosSite.reducedMotion;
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

      addElement(-0.76, -0.18, 0.92, 9, false);
      addElement(0.06, 0.06, 0.68, 28, true);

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

      if (state.grid) {
        var gY = -0.62;
        for (var g = -2.4; g <= 2.41; g += 0.4) {
          var alpha = Math.abs(g) < 0.01 ? 0.14 : 0.055;
          drawLine3D([g, gY, -2.4], [g, gY, 2.4], "rgba(242,244,248," + alpha + ")", 1);
          drawLine3D([-2.4, gY, g], [2.4, gY, g], "rgba(242,244,248," + alpha + ")", 1);
        }
      }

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

      var o = [-1.45, -0.58, -1.6];
      drawLine3D(o, [o[0] + 0.42, o[1], o[2]], "rgba(248,113,113,0.75)", 1.5);
      drawLine3D(o, [o[0], o[1] + 0.42, o[2]], "rgba(52,211,153,0.75)", 1.5);
      drawLine3D(o, [o[0], o[1], o[2] + 0.42], "rgba(140,180,255,0.85)", 1.5);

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
        } else if (item.q.heat > 0.05) {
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

    canvas.addEventListener("pointerdown", function (e) {
      if (state.dragging) return;
      state.dragging = true;
      state.startYaw = state.targetYaw;
      state.startPitch = state.targetPitch;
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
    canvas.addEventListener("pointercancel", function () {
      if (!state.dragging) return;
      state.targetYaw = state.startYaw;
      state.targetPitch = state.startPitch;
      endDrag();
      schedule();
    });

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

    var io = new IntersectionObserver(function (entries) {
      state.visible = entries[0] && entries[0].isIntersecting;
      if (state.visible) schedule();
    }, { threshold: 0.05 });
    io.observe(canvas);

    var onVis = function () { if (!document.hidden && state.visible) schedule(); };
    var onResize = function () { resize(); render(); };
    document.addEventListener("visibilitychange", onVis);
    var observer = new ResizeObserver(onResize);
    observer.observe(canvas);

    window.TalosSite.onCleanup(function () {
      cancelAnimationFrame(rafId);
      io.disconnect();
      document.removeEventListener("visibilitychange", onVis);
      observer.disconnect();
    });
  }

  window.TalosSite.onReady(initWingViewport);
})();
