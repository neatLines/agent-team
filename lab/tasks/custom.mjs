// Only imported in the sandbox. The UI receives numeric results, never executable modules.
import { play as evaluate } from './task.mjs'
export function play(move, seed) {
  const result = evaluate(move, seed)
  if (!Number.isFinite(result?.score) || typeof result.success !== 'boolean')
    throw Error(
      'play(move, seed) must return a finite score and boolean success',
    )
  return {
    score: result.score,
    success: result.success,
    detail: result.detail,
    path: String(result.score),
  }
}
