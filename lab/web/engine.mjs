export const seeds = (seed) =>
  Array.from(
    { length: 12 },
    (_, i) => seed + (i % 6) * 7919 + (i >= 6 ? 1000000 : 0),
  )
export function experiment({ play, replay }, initialPolicy) {
  function evaluate(paths, seed) {
    if (paths.length !== 12) throw Error('比赛局数不符')
    const games = seeds(seed).map((n, i) => replay(paths[i], n))
    const mean = (start) =>
      games.slice(start, start + 6).reduce((sum, g) => sum + g.score, 0) / 6
    return {
      avg: mean(0),
      valid: mean(6),
      path: paths[0],
      scores: games.map((g) => g.score),
    }
  }

  function start(seed, initialPaths) {
    const baseline = evaluate(
      initialPaths ?? seeds(seed).map((n) => play(initialPolicy, n).path),
      seed,
    )
    return Array.from({ length: 4 }, () => ({
      ...baseline,
      id: 'base',
      source: '初始策略',
    }))
  }

  function select(prev, i, candidate, seed) {
    const next = prev.map((s) => ({
      id: s.id,
      avg: s.avg,
      valid: s.valid,
      path: s.path,
      scores: s.scores,
      source: s.source,
      attempt: s.attempt,
    }))
    if (!candidate?.id) {
      const only = candidate?.knowledge?.only === true && !candidate.error
      Object.assign(next[i], {
        source: only ? '研究发现' : '未完成',
        failure: only ? undefined : candidate?.error || '未完成',
        delivery: candidate,
      })
      return next
    }
    const result = evaluate(candidate.paths, seed)
    const improved = result.avg > prev[i].avg
    next[i] = {
      delivery: candidate,
      ...(improved ? { ...result, id: candidate.id } : next[i]),
      source: improved ? '采纳' : '保留原版',
      attempt: {
        id: candidate.id,
        researcher: candidate.researcher,
        avg: result.avg,
        valid: result.valid,
        note: candidate.note,
        path: result.path,
      },
    }
    return next
  }
  return { start, select, evaluate }
}

// Permute 32-bit integers so adjacent validation seeds give distinct batches.
export function validationSeeds(seed, count, trainingSeed) {
  const exclude = new Set(seeds(trainingSeed))
  const batch = []
  for (let i = 0; batch.length < count; i++) {
    let x = (seed + Math.imul(i + 1, 0x9e3779b9)) >>> 0
    x = Math.imul(x ^ (x >>> 16), 0x85ebca6b)
    x = Math.imul(x ^ (x >>> 13), 0xc2b2ae35)
    x = (x ^ (x >>> 16)) >>> 0
    if (!exclude.has(x)) batch.push(x)
  }
  return batch
}

// Use the pre-round snapshot. A failed seat may carry the previous attempt forward.
export function researchContext(rounds, seat) {
  const current = rounds.at(-1)
  const leader = current.reduce((a, b) => (a.avg >= b.avg ? a : b))
  const history = []
  for (let r = rounds.length - 1; r > 0; r--) {
    const item = rounds[r][seat]
    const trial = item.attempt
    if (!trial || trial.id === rounds[r - 1][seat].attempt?.id) continue
    history.push({
      round: r,
      accepted: item.id === trial.id,
      train: trial.avg,
      validation: trial.valid,
    })
  }
  return {
    round: rounds.length,
    scores: current.map((s) => s.avg),
    leaderSeat: current.indexOf(leader),
    history,
  }
}
