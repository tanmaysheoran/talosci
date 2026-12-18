/* ==========================================================================
   TalosCI Showcase — Interactive Parameter Workbench & 2D Aero Map Matrices
   ========================================================================== */
(function () {
  "use strict";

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
    var selectedImpact = "46 numeric shifts";
    var activeRowId = "flap.aoa_deg";

    function fmt(v, digits) {
      return Number(v.toFixed(digits != null ? digits : 4)).toString();
    }
    function fmtSigned(v) {
      var n = Number(v.toPrecision(4));
      return (n > 0 ? "+" : "") + n;
    }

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
        b.setAttribute("aria-pressed", String(b.dataset.impId === id));
      });
      var impact = impacts.find(function (it) { return it.id === id; });
      selectedImpact = impact ? impactText(impact) : "46 numeric shifts";
      impReadout.textContent = selectedImpact;
    }

    function impactText(it) {
      return it.base + " → " + it.head + " (" + it.delta + ")";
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
          '<button type="button" aria-pressed="' + (it.id === activeRowId) + '" class="imp-row' + (it.id === activeRowId ? " is-hi" : "") + '" data-imp-id="' + it.id + '">' +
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
          impReadout.textContent = impactText(it);
        });
        btn.addEventListener("mouseleave", function () {
          impReadout.textContent = selectedImpact;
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

      var rangeText = (activeMode === "delta" ? "Δ " : "") + fmt(minShow, 5) + " – " + fmt(maxShow, 5);
      mxReadout.textContent = rangeText;
      function inspectCell(key) {
        mxTable.querySelectorAll("[data-cell]").forEach(function (cell) {
          cell.classList.toggle("is-hov", cell.dataset.cell === key);
        });
        mxSvg.querySelectorAll("[data-svg-cell]").forEach(function (point) {
          point.classList.toggle("is-hov", point.dataset.svgCell === key);
        });
        if (!key) { mxReadout.textContent = rangeText; return; }
        var parts = key.split(",").map(Number);
        var hr = parts[0], hc = parts[1];
        mxReadout.textContent =
          "R" + (hr + 1) + "·C" + (hc + 1) + ": " + fmt(m.base[hr][hc], 5) +
          " → " + fmt(m.head[hr][hc], 5) + " (" + fmtSigned(delta[hr][hc]) + ")";
      }

      var th = "<thead><tr><th></th><th>C1</th><th>C2</th></tr></thead><tbody>";
      for (var r2 = 0; r2 < rows; r2++) {
        th += "<tr><th>R" + (r2 + 1) + "</th>";
        for (var c2 = 0; c2 < cols; c2++) {
          var val = activeMode === "delta" ? fmtSigned(delta[r2][c2]) : fmt(activeMode === "head" ? m.head[r2][c2] : m.base[r2][c2], 5);
          var cls = [];
          if (activeMode === "delta") cls.push(delta[r2][c2] >= 0 ? "tint-pos" : "tint-neg");
          th += '<td data-cell="' + r2 + "," + c2 + '"' + (cls.length ? ' class="' + cls.join(" ") + '"' : "") + '><button type="button" aria-pressed="false">' + val + "</button></td>";
        }
        th += "</tr>";
      }
      th += "</tbody>";
      mxTable.innerHTML = th;
      mxStats.textContent = "Mean Δ " + fmtSigned(mean) + "   Peak |Δ| " + fmt(maxAbs, 5);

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
            svg += '<rect data-svg-cell="' + r3 + "," + c3 + '" x="' + rx.toFixed(1) + '" y="' + ry.toFixed(1) + '" width="' + bw + '" height="' + rh.toFixed(1) + '" rx="2" fill="' + seriesCol[c3] + '" fill-opacity="0.82"/>';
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
            svg += '<circle data-svg-cell="' + r5 + "," + c5 + '" cx="' + xR(r5).toFixed(1) + '" cy="' + yV(m.head[r5][c5]).toFixed(1) + '" r="3.1" fill="' + seriesCol[c5] + '" stroke="' + (isDark ? "#0a0c10" : "#ffffff") + '" stroke-width="1.4"/>';
          }
        }
        for (var r6 = 0; r6 < rows; r6++) {
          svg += '<text x="' + xR(r6).toFixed(1) + '" y="' + (h - 5) + '" text-anchor="middle" fill="' + txtCol + '" font-family="DM Mono,monospace" font-size="9.5">R' + (r6 + 1) + "</text>";
        }
      }

      mxSvg.innerHTML = svg;
      // Keep the target in the DOM throughout a tap or keyboard interaction.
      var selectedCell = null;
      frame.querySelectorAll("[data-cell], [data-svg-cell]").forEach(function (el) {
        var key = el.dataset.cell || el.dataset.svgCell;
        el.addEventListener("pointerenter", function (event) {
          if (event.pointerType === "mouse") inspectCell(key);
        });
        el.addEventListener("pointerleave", function () { inspectCell(selectedCell); });
        el.addEventListener("click", function () {
          selectedCell = selectedCell === key ? null : key;
          mxTable.querySelectorAll("[data-cell]").forEach(function (cell) {
            cell.querySelector("button").setAttribute("aria-pressed", String(cell.dataset.cell === selectedCell));
          });
          inspectCell(selectedCell);
        });
      });
    }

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

  window.TalosSite.onReady(initParamWorkbench);
})();
