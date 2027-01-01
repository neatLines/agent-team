export function play(move, seed, record = false) {
  const body = [78, 77, 76],
    frames = []
  function spawn() {
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0
    let n = Math.floor((seed / 4294967296) * (144 - body.length))
    for (let i = 0; i < 144; i++) if (!body.includes(i) && n-- === 0) return i
    return -1
  }
  let food = spawn(),
    idle = 0,
    path = '',
    reason = '步数上限'
  for (let t = 0; t <= 240; t++) {
    if (record) frames.push({ body: [...body], food })
    if (food < 0) {
      reason = '通关'
      break
    }
    if (idle >= 48) {
      reason = '饥饿'
      break
    }
    if (t === 240) break
    const head = body[0]
    const next = move([...body], food)
    const d = [1, 12, -1, -12].indexOf(next - head)
    if (
      !Number.isInteger(next) ||
      d < 0 ||
      next < 0 ||
      next >= 144 ||
      Math.abs((next % 12) - (head % 12)) > 1 ||
      body.slice(0, -1).includes(next)
    ) {
      reason = next === -1 ? '无路可走' : '碰撞'
      path += next === -1 ? 'X' : '!'
      break
    }
    path += 'RDLU'[d]
    body.unshift(next)
    if (next === food) {
      food = spawn()
      idle = 0
    } else {
      body.pop()
      idle++
    }
  }
  return {
    score: body.length - 3,
    path,
    reason,
    frames,
    body,
    food,
    success: reason === '步数上限' || reason === '通关',
  }
}

export function replay(path, seed, record = false) {
  let i = 0
  const result = play(
    ([head]) => {
      const c = path[i++]
      if (c === 'X') return -1
      if (c === '!') return -2
      const delta = { R: 1, D: 12, L: -1, U: -12 }[c]
      if (!delta) throw Error('缺少走位记录')
      return head + delta
    },
    seed,
    record,
  )
  if (result.path !== path) throw Error('走位记录不合法')
  return result
}
