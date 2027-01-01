// The policy sees the current job only. Each column is a different machine.
export function play(assign, seed, record = false) {
  const loads = [0, 0, 0, 0],
    frames = []
  const random = (n) => {
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0
    return Math.floor((seed / 4294967296) * n)
  }
  let ideal = 0,
    path = ''
  for (let job = 0; job < 48; job++) {
    const preferred = random(4),
      work = 3 + random(15)
    const costs = loads.map((_, i) =>
      i === preferred ? work : work + 3 + random(17),
    )
    const machine = assign([...loads], [...costs])
    if (!Number.isInteger(machine) || machine < 0 || machine >= 4)
      throw Error('机器编号必须是 0 到 3 的整数')
    loads[machine] += costs[machine]
    path += machine
    ideal += Math.min(...costs) / 4
    if (record) frames.push({ job: job + 1, loads: [...loads], machine, costs })
  }
  const makespan = Math.max(...loads)
  return {
    score: (100 * ideal) / makespan,
    path,
    frames,
    loads,
    makespan,
    ideal,
  }
}
export function replay(path, seed, record = false) {
  if (typeof path !== 'string' || !/^[0-3]{48}$/.test(path))
    throw Error('调度记录不合法')
  let index = 0
  return play(() => Number(path[index++]), seed, record)
}
