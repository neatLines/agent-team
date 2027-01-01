import test from 'node:test'
import assert from 'node:assert/strict'
import {
  experiment,
  seeds,
  validationSeeds,
  researchContext,
} from '../web/engine.mjs'
import greedy from '../tasks/snake/policy.mjs'
import { play, replay } from '../tasks/snake/engine.mjs'
const { start, select, evaluate } = experiment({ play, replay }, greedy)
import { execFileSync } from 'node:child_process'
import { mkdtempSync, copyFileSync, writeFileSync, rmSync } from 'node:fs'
import { join } from 'node:path'
import { tmpdir } from 'node:os'

test('replay exactly reconstructs game including terminal state', () => {
  for (const seed of seeds(42)) {
    const game = play(greedy, seed, true)
    assert.deepEqual(replay(game.path, seed, true), game)
    assert.ok(game.frames.length <= 241)
    assert.equal(game.frames.at(-1).body.length, game.score + 3)
    for (const { body, food } of game.frames) {
      assert.equal(new Set(body).size, body.length)
      assert.ok(!body.includes(food))
      assert.ok(body.every((n) => n >= 0 && n < 144))
    }
  }
})
test('truncated and illegal traces cannot claim a score', () => {
  assert.throws(() => replay('L', 42))
  assert.throws(() => replay('R', 42))
  assert.throws(() => replay('XUU', 42))
  assert.throws(() => evaluate([], 42))
  assert.equal(play(() => 400, 42).reason, '碰撞')
  assert.equal(greedy([0, 1, 13, 12], 60), 12)
  assert.equal(greedy([0, 1, 13, 12, 24], 60), -1)
})
test('only better training performance replaces a version, validation excluded', () => {
  const prev = start(42)
  const paths = seeds(42).map((n) => play(greedy, n).path)
  const proposal = { paths, id: 'test', note: 'candidate' }
  const tied = select(prev, 0, proposal, 42)
  assert.equal(tied[0].id, 'base')
  assert.equal(tied[0].attempt.id, 'test')
  assert.equal(prev[0].attempt, undefined)
  prev[0].avg = 0
  paths.fill('X', 6)
  const improved = select(prev, 0, proposal, 42)
  assert.equal(improved[0].id, 'test')
  assert.equal(improved[0].valid, 0)
  assert.equal(improved[1].id, 'base')
})
test('judge loads a standalone policy and emits twelve replayable games', (t) => {
  const dir = mkdtempSync(join(tmpdir(), 'snake-'))
  t.after(() => rmSync(dir, { recursive: true, force: true }))
  for (const file of ['runner.mjs', 'tasks/snake/engine.mjs', 'web/engine.mjs'])
    copyFileSync(
      new URL('../' + file, import.meta.url),
      join(
        dir,
        file === 'web/engine.mjs' ? 'experiment.mjs' : file.split('/').at(-1),
      ),
    )
  writeFileSync(join(dir, 'policy.mjs'), 'export default ' + greedy.toString())
  const run = (...args) =>
    JSON.parse(
      execFileSync(process.execPath, ['runner.mjs', '42', ...args], {
        cwd: dir,
      }),
    )
  assert.equal(run().length, 6)
  const check = run('check')
  assert.equal(check.length, 12)
  assert.deepEqual(check, run('check'))
  assert.notDeepEqual(
    check.map((g) => g.path),
    run('judge'),
  )
  const batch = validationSeeds(123, 25, 42)
  const paths = JSON.parse(
    execFileSync(
      process.execPath,
      ['runner.mjs', 'validate', ...batch.map(String)],
      { cwd: dir },
    ),
  )
  assert.deepEqual(
    paths,
    batch.map((seed) => play(greedy, seed).path),
  )
  const measure = (begin, end) =>
    JSON.parse(
      execFileSync(
        process.execPath,
        ['runner.mjs', 'measure', '123', '42', String(begin), String(end)],
        { cwd: dir },
      ),
    )
  assert.deepEqual(
    [...measure(0, 10), ...measure(10, 25)],
    paths.map((path, i) => {
      const game = replay(path, batch[i])
      return {
        score: game.score,
        survived: game.reason === '步数上限' || game.reason === '通关',
      }
    }),
  )
  assert.equal(evaluate(run('judge'), 42).avg, start(42)[0].avg)
})

test('independent batches are reproducible, unique and skip original games', () => {
  const batch = validationSeeds(0, 1000, 42)
  assert.deepEqual(batch, validationSeeds(0, 1000, 42))
  assert.equal(new Set(batch).size, 1000)
  assert.ok(
    batch.every((n) => n >= 0 && n <= 0xffffffff && !seeds(42).includes(n)),
  )
  assert.notDeepEqual(batch, validationSeeds(1, 1000, 42))
  assert.deepEqual(validationSeeds(0, 10, batch[0]), batch.slice(1, 11))
})

test('archive index only sends scores, skips carried attempts and uses the pre-round board', () => {
  const rounds = [start(42)]
  for (let r = 1; r <= 8; r++) {
    const next = structuredClone(rounds.at(-1))
    if (r !== 8)
      next[0] = {
        ...next[0],
        id: 'v1',
        avg: 24,
        attempt: { id: 'v' + r, avg: 25 - r, valid: 20, note: 'report ' + r },
      }
    next[2].avg = 30
    rounds.push(next)
  }
  const ctx = researchContext(rounds, 0)
  assert.equal(ctx.round, 9)
  assert.equal(ctx.leaderSeat, 2)
  assert.equal(ctx.scores[0], 24)
  assert.deepEqual(
    ctx.history.map((t) => t.round),
    [7, 6, 5, 4, 3, 2, 1],
  )
  assert.equal(ctx.history[0].accepted, false)
  assert.equal(ctx.history.at(-1).accepted, true)
  assert.ok(!JSON.stringify(ctx).includes('report'))
  assert.deepEqual(researchContext(rounds, 1).history, [])
})

test('custom score records rebuild a generation and support negative costs', () => {
  const custom = experiment({ replay: (score) => ({ score: Number(score) }) })
  const prev = custom.start(42, Array(12).fill('-8.25'))
  const paths = Array(6).fill('-7.5').concat(Array(6).fill('-10.5'))
  const current = custom.select(prev, 1, { id: 'new', paths }, 42)
  assert.equal(current[1].avg, -7.5)
  assert.equal(current[1].valid, -10.5)
  assert.deepEqual(current[1].scores, paths.map(Number))
  assert.equal(current[0].avg, -8.25)
})

test('custom judge and independent verification share the same definition', (t) => {
  const dir = mkdtempSync(join(tmpdir(), 'lab-custom-'))
  t.after(() => rmSync(dir, { recursive: true, force: true }))
  for (const [source, target] of [
    ['runner.mjs', 'runner.mjs'],
    ['web/engine.mjs', 'experiment.mjs'],
    ['tasks/custom.mjs', 'engine.mjs'],
  ]) {
    copyFileSync(new URL('../' + source, import.meta.url), join(dir, target))
  }
  writeFileSync(
    join(dir, 'task.mjs'),
    'export function play(move,seed){ const score=move(seed%20); return {score,success:score>=-3,detail:seed} }',
  )
  writeFileSync(join(dir, 'policy.mjs'), 'export default x=>-x/2')
  const run = (...args) =>
    JSON.parse(
      execFileSync(process.execPath, ['runner.mjs', ...args], { cwd: dir }),
    )
  assert.deepEqual(
    run('42', 'judge'),
    seeds(42).map((n) => String(-(n % 20) / 2)),
  )
  const measured = run('measure', '8', '42', '0', '10')
  assert.deepEqual(
    measured,
    validationSeeds(8, 10, 42).map((n) => {
      const score = Number(String(-(n % 20) / 2))
      return { score, survived: score >= -3 }
    }),
  )
  assert.equal(run('42', 'check').length, 12)
})

test('knowledge keeps scores and last valid attempt without carrying stale reports or failures', () => {
  const prev = start(42)
  prev[0].attempt = { id: 'old', note: 'old' }
  prev[0].failure = 'old failure'
  const delivery = { knowledge: { only: true }, note: 'new' }
  const next = select(prev, 0, delivery, 42)
  assert.equal(next[0].source, '研究发现')
  assert.equal(next[0].delivery.note, 'new')
  assert.equal(next[0].attempt.id, 'old')
  assert.equal(next[0].failure, undefined)
  assert.equal(next[0].avg, prev[0].avg)
  assert.equal(next[0].id, prev[0].id)
  assert.deepEqual(researchContext([prev, next], 0).history, [])
  const failed = select(
    next,
    0,
    { error: 'bad', knowledge: { only: false } },
    42,
  )
  assert.equal(failed[0].failure, 'bad')
  const mixed = select(
    next,
    0,
    {
      id: 'new',
      paths: seeds(42).map((n) => play(greedy, n).path),
      knowledge: { only: false },
    },
    42,
  )
  assert.equal(mixed[0].attempt.id, 'new')
  assert.equal(mixed[0].delivery.knowledge.only, false)
  assert.equal(mixed[0].source, '保留原版')
})
