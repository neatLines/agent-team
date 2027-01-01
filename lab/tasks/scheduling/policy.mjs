// Send the next job to the least busy machine.
export default function assign(loads, costs) {
  return loads.indexOf(Math.min(...loads))
}
