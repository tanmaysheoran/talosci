(() => {
  const controls = document.querySelector(".controls");
  const model = document.querySelector("#model");
  const cumulative = document.querySelector("#cumulative");
  const charts = document.querySelectorAll(".chart");
  const number = new Intl.NumberFormat("en-US");

  function displayHistory() {
    for (const chart of charts) {
      chart.hidden = chart.id !== model.value;
      const totals = [0, 0];
      const samples = [];
      for (const row of chart.querySelectorAll("tbody tr")) {
        const cells = row.querySelectorAll("td");
        cells.forEach((cell, i) => {
          const increment = Number(cell.dataset.bytes);
          totals[i] += increment;
          samples.push([cell, cumulative.checked ? totals[i] : increment]);
        });
      }
      const maximum = Math.max(...samples.map(([, value]) => value));
      for (const [cell, value] of samples) {
        cell.textContent = number.format(value);
        cell.style.setProperty("--length", (100 * value / maximum) + "%");
      }
      const metric = cumulative.checked ? "Total bytes retained" : "Bytes added at each step";
      chart.querySelector("output").textContent = metric + " · Longest bar: " + number.format(maximum) + " bytes";
    }
  }

  controls.addEventListener("change", displayHistory);
  displayHistory();
  controls.hidden = false;
})();
