import { seeds, validationSeeds } from './experiment.mjs'
import { play } from './engine.mjs'
import move from './policy.mjs'

const seed = Number(process.argv[2])
const validate = process.argv[2] === 'validate'
const pathsOnly = validate || process.argv[3] === 'judge'
const measure = process.argv[2] === 'measure'
let examples
if (measure) {
  const [validation, training, start, end] = process.argv.slice(3).map(Number)
  examples = validationSeeds(validation, end, training).slice(start)
} else if (validate) examples = process.argv.slice(3).map(Number)
else if (process.argv[3] === 'check')
  examples = validationSeeds(seed ^ 0xa37f91bc, 12, seed)
else examples = seeds(seed).slice(0, pathsOnly ? 12 : 6)
const games = examples.map((n) => play(move, n))
const results = measure
  ? games.map(({ score, reason, success }) => ({
      score,
      survived: success ?? (reason === '步数上限' || reason === '通关'),
    }))
  : pathsOnly
    ? games.map((g) => g.path)
    : games
console.log(JSON.stringify(results))
