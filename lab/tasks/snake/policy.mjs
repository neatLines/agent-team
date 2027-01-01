// The only built-in policy seeds the experiment. Alternatives come from the Agent.
export default function greedy(body, food) {
  const head = body[0]
  const distance = (a, b) =>
    Math.abs((a % 12) - (b % 12)) + Math.abs(((a / 12) | 0) - ((b / 12) | 0))
  return (
    [1, 12, -1, -12]
      .map((d) => head + d)
      .filter(
        (n) =>
          n >= 0 &&
          n < 144 &&
          distance(head, n) === 1 &&
          !body.slice(0, -1).includes(n),
      )
      .sort((a, b) => distance(a, food) - distance(b, food))[0] ?? -1
  )
}
