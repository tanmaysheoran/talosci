(function () {
  "use strict";

  const input = document.getElementById("format-search");
  const status = document.getElementById("format-status");
  const groups = [...document.querySelectorAll(".formats tbody")].map((body) => ({
    body,
    rows: [...body.querySelectorAll("[data-keys]")],
  }));

  function matches(row, query) {
    const keys = row.dataset.keys.split(/[\s,]+/);
    return query.split(/\s+/).every((word) => keys.some((key) => key.startsWith(word) || key.startsWith("." + word)));
  }

  input.addEventListener("input", () => {
    const query = input.value.trim().toLowerCase();
    let count = 0;
    groups.forEach(({ body, rows }) => {
      const visible = rows.filter((row) => {
        row.hidden = Boolean(query) && !matches(row, query);
        return !row.hidden;
      });
      body.hidden = !visible.length;
      count += visible.length;
    });
    if (!query) status.textContent = "";
    else if (count) status.textContent = count === 1 ? "1 match" : count + " matches";
    else status.textContent = "Not in this table. You can still commit the file and restore it exactly.";
  });
})();
