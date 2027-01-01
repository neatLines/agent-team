export function draw(c, frame, color) {
  const { body, food } = frame
  c.fillStyle = '#0a0e13'
  c.fillRect(0, 0, 480, 480)
  c.fillStyle = '#28323b'
  for (let x = 20; x < 480; x += 40)
    for (let y = 20; y < 480; y += 40) c.fillRect(x - 2, y - 2, 4, 4)
  const xy = (n) => [(n % 12) * 40 + 20, Math.floor(n / 12) * 40 + 20]
  const [fx, fy] = xy(food)
  c.fillStyle = '#ff6477'
  c.beginPath()
  c.arc(fx, fy, 13, 0, Math.PI * 2)
  c.fill()
  c.fillStyle = '#ffb1b9'
  c.fillRect(fx - 6, fy - 7, 6, 6)
  body.forEach((cell, j) => {
    const [x, y] = xy(cell)
    c.globalAlpha = 1 - (0.66 * j) / body.length
    c.fillStyle = color
    c.beginPath()
    c.roundRect(x - 18, y - 18, 36, 36, j ? 6 : 10)
    c.fill()
  })
  c.globalAlpha = 1
  const [x, y] = xy(body[0]),
    [px, py] = xy(body[1])
  c.save()
  c.translate(x, y)
  c.rotate(Math.atan2(y - py, x - px))
  c.fillStyle = '#0c1114'
  c.fillRect(4, -11, 7, 7)
  c.fillRect(4, 4, 7, 7)
  c.restore()
  return '◆ ' + (body.length - 3)
}
