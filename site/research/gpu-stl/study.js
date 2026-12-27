const methods = {
  cpu: 'Original CPU',
  cpu_index: 'CPU index',
  cpu_scatter: 'CPU scatter',
  cpu_rank: 'Ranked CPU',
  cuda: 'CUDA',
  vulkan: 'Vulkan',
}

const parts = {
  body: 'Body and grilles',
  'hardware-front': 'Front wheel hardware',
  'hardware-rear': 'Rear wheel hardware',
  'notchback-underbody': 'Notchback and underbody',
  'tires-front': 'Front tires',
  'tires-rear': 'Rear tires',
}

function revisionLabel({ series, revision }) {
  if (series === 'wing') {
    return { shuffle: 'Shuffle 16°', revert: 'Restore 10°' }[revision] || `Flap at ${revision}°`
  }
  if (series === 'deflectors') {
    return {
      '0-original': 'Original',
      '1-one-side': 'Move one side',
      '2-both-sides': 'Move both sides',
      '3-reverse': 'Reverse face order',
      '4-revert': 'Restore original',
    }[revision]
  }
  return parts[series]
}

function showRevision(row) {
  const times = Object.entries(methods).map(([key, name]) => ({
    key, name, value: Number(row[`${key}_total_ms`]),
  }))
  const slowest = Math.max(...times.map(t => t.value))
  const fastest = times.reduce((a, b) => a.value < b.value ? a : b)
  const number = value => Number(value).toLocaleString('en-US')
  const ms = value => value.toFixed(2)
  const name = row.series === 'wing' ? 'Wing' : row.series === 'deflectors' ? 'Deflectors' : `DrivAer ${row.revision}`
  document.querySelector('#case-note').textContent =
    `${name} · ${number(row.triangles)} triangles. ${fastest.name} had the lowest median at ${ms(fastest.value)} ms.`
  document.querySelector('#case-storage').textContent =
    `${number(row.reused_cells)} of ${number(row.cells)} geometry cells reused. ` +
    `This save added ${number(row.added_bytes)} bytes.`
  const body = document.querySelector('#method-times tbody')
  body.replaceChildren()
  for (const { key, name, value } of times) {
    const tr = body.insertRow()
    const label = document.createElement('th')
    label.scope = 'row'
    label.textContent = name
    tr.append(label)
    const span = document.createElement('span')
    const bar = document.createElement('i')
    bar.className = key
    bar.style.width = `${100 * value / slowest}%`
    span.append(bar, ms(value))
    tr.insertCell().append(span)
  }
}

async function historyExplorer() {
  const response = await fetch('history.csv')
  if (!response.ok) return
  const [header, ...lines] = (await response.text()).trim().split(/\r?\n/)
  const keys = header.split(',')
  const rows = lines.map(line => {
    const cells = line.split(',')
    return Object.fromEntries(keys.map((key, index) => [key, cells[index]]))
  })
  if (rows.length !== 23 || rows.some(row => !revisionLabel(row) ||
      Object.keys(methods).some(key => !(Number(row[`${key}_total_ms`]) > 0)))) return

  const select = document.querySelector('#input-case')
  const groups = new Map()
  for (const [index, row] of rows.entries()) {
    const heading = { wing: 'Wing', deflectors: 'Deflectors' }[row.series] || `DrivAer ${row.revision}`
    if (!groups.has(heading)) {
      const group = document.createElement('optgroup')
      group.label = heading
      select.append(group)
      groups.set(heading, group)
    }
    const label = revisionLabel(row)
    const option = new Option(label, String(index))
    groups.get(heading).append(option)
    if (row.series === 'notchback-underbody' && row.revision === '2b') option.selected = true
  }
  const update = () => showRevision(rows[select.value])
  select.addEventListener('change', update)
  update()
  document.querySelector('#measurements').hidden = false
}

historyExplorer().catch(() => {
  document.querySelector('#measurements').hidden = true
})