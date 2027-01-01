import assert from 'node:assert/strict'
import test from 'node:test'
import { play, replay } from '../tasks/scheduling/engine.mjs'
import assign from '../tasks/scheduling/policy.mjs'

test('scheduling replays reproduce all assignments, loads and scores', () => {
  for (let seed = 0; seed < 100; seed++) {
    const result = play(assign, seed, true)
    assert.equal(result.frames.length, 48)
    assert.ok(result.score > 0 && result.score <= 100)
    assert.deepEqual(replay(result.path, seed, true), result)
  }
})

test('scheduling rejects unknown machines and incomplete traces', () => {
  assert.throws(() => play(() => 4, 42), /机器编号/)
  assert.throws(() => replay('0'.repeat(47), 42), /调度记录/)
})
