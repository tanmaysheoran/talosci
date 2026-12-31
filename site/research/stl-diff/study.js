const explorer = document.querySelector('#timing-explorer');
const selector = document.querySelector('#timing-run');
const plot = document.querySelector('#timing-plot');
const note = document.querySelector('#timing-note');
const number = new Intl.NumberFormat('en-US', { minimumFractionDigits: 2, maximumFractionDigits: 2 });

function comparisonSeries(label, arm) {
  return {
    label,
    median: arm.median_milliseconds,
    samples: arm.sample_total_nanoseconds.map((elapsed, index) => elapsed / arm.sample_iterations[index] / 1e6),
  };
}

function sampleRange({ label, samples }) {
  return `${label}: ${number.format(Math.min(...samples))}–${number.format(Math.max(...samples))} ms.`;
}

function renderLane({ label, median, samples }, limit) {
  const lane = document.createElement('div');
  const heading = document.createElement('div');
  heading.className = 'timing-lane__label';
  const name = document.createElement('strong');
  name.textContent = label;
  const value = document.createElement('span');
  value.textContent = `${number.format(median)} ms median`;
  heading.append(name, value);
  const track = document.createElement('div');
  track.className = 'timing-lane__track';
  const marker = document.createElement('span');
  marker.className = 'timing-lane__median';
  marker.style.setProperty('--position', `${100 * median / limit}%`);
  track.append(marker);
  samples.forEach((sample, index) => {
    const dot = document.createElement('span');
    dot.className = 'timing-lane__dot';
    dot.style.setProperty('--position', `${100 * sample / limit}%`);
    dot.style.setProperty('--row', `${4 + (index % 5) * 4}px`);
    track.append(dot);
  });
  lane.append(heading, track);
  return lane;
}

function renderTiming({ series, step, description }) {
  const largest = Math.max(...series.flatMap(({ samples }) => samples));
  const limit = (Math.floor(largest / step) + 1) * step;
  const axis = document.createElement('div');
  axis.className = 'timing-axis';
  for (const tick of [0, limit / 2, limit]) {
    const label = document.createElement('span');
    label.textContent = `${tick.toLocaleString('en-US')} ms`;
    axis.append(label);
  }
  plot.replaceChildren(...series.map(arm => renderLane(arm, limit)), axis);
  note.textContent = `${description} The vertical marks show the medians. Observed ranges: ${series.map(sampleRange).join(' ')}`;
}

async function mountTiming() {
  const response = await fetch('wing_interactive_d4i.json');
  if (!response.ok) return;
  const { end_to_end: endToEnd, equal_point_query_replay: replay } = await response.json();
  const experiments = {
    endToEnd: {
      series: [comparisonSeries('Cold', endToEnd.cold), comparisonSeries('Warm', endToEnd.warm)],
      step: 10,
      description: 'Each dot shows one Criterion sample divided by its iteration count (20 per arm).',
    },
    replay: {
      series: [
        { label: 'Sorted-cell scan', median: replay.scan_median_milliseconds, samples: replay.sorted_cell_full_triangle_scan_milliseconds },
        { label: 'Indexed search', median: replay.index_median_milliseconds, samples: replay.indexed_milliseconds },
      ],
      step: 500,
      description: 'Each dot shows one of seven rounds over the same points. Setup was outside the timer.',
    },
  };
  renderTiming(experiments[selector.value]);
  selector.addEventListener('change', () => renderTiming(experiments[selector.value]));
  explorer.hidden = false;
}

mountTiming().catch(() => {});