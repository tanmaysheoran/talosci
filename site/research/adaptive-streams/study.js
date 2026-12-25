(() => {
  const switches = document.querySelector(".switches");
  const note = document.querySelector("#results-note");
  const rows = document.querySelectorAll(".results [data-storage]");
  const metrics = {
    storage: "Megabytes kept for the whole history. A shorter bar means less storage.",
    restore: "Milliseconds to restore one save. A shorter bar means a faster restore.",
    add: "Milliseconds to add one save. A shorter bar means a faster add.",
  };

  function show(metric) {
    const samples = [...rows].map((row) => row.dataset[metric].split(" "));
    const longest = Math.max(1, ...samples.map(([, , ratio]) => Number(ratio)));
    rows.forEach((row, i) => {
      const [ordinary, separated, ratio] = samples[i];
      const cells = row.querySelectorAll("td");
      cells[0].textContent = ordinary;
      cells[1].textContent = separated;
      cells[2].textContent = metric === "storage" ? (100 * ratio).toFixed(1) + "%" : ratio + "×";
      cells[2].style.setProperty("--length", (100 * ratio) / longest + "%");
    });
    note.textContent = metrics[metric];
    for (const button of switches.children) button.setAttribute("aria-pressed", String(button.dataset.metric === metric));
  }

  switches.addEventListener("click", (event) => {
    const button = event.target.closest("[data-metric]");
    if (button) show(button.dataset.metric);
  });
  switches.hidden = false;
})();
