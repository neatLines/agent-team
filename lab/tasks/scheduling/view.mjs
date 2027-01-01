export function draw(c, frame, color) {
  const { job, loads, machine, costs } = frame
  c.fillStyle = '#0a0e13'
  c.fillRect(0, 0, 480, 480)
  c.font = 'bold 24px monospace'
  c.fillStyle = '#ebf2f5'
  c.fillText('JOB ' + String(job).padStart(2, '0') + ' / 48', 30, 48)
  c.fillStyle = color
  c.fillText('→ M' + machine + ' +' + costs[machine], 290, 48)
  const max = Math.max(200, ...loads)
  loads.forEach((load, i) => {
    const y = 98 + i * 96
    c.fillStyle = i === machine ? color : '#adbcc8'
    c.fillText('M' + i, 30, y + 23)
    c.fillText(String(load), 396, y + 23)
    c.fillStyle = '#222d35'
    c.fillRect(85, y, 290, 28)
    c.fillStyle = i === machine ? color : '#71859b'
    c.fillRect(85, y, (290 * load) / max, 28)
    c.font = '20px monospace'
    c.fillStyle = '#95a6b8'
    c.fillText('cost ' + costs[i], 85, y + 55)
    c.font = 'bold 24px monospace'
  })
  return 'T ' + Math.max(...loads)
}
