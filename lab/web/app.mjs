import { experiment, researchContext } from './engine.mjs'
import * as env from './snake/engine.mjs'
import baseline from './snake/policy.mjs'
import { draw as render } from './snake/view.mjs'
const { replay } = env
const { start, select } = experiment(env, baseline)
const storageKey = 'snake-parallel-v2'
// Old server versions have been cleared. Only the latest roster remains useful.
const retired = [
  'snake-parallel-v1',
  'snake-manual-v1',
  'snake-code-v2',
  'snake-v1',
]
let priorRoster
for (const key of [storageKey, ...retired]) {
  try {
    const prior = JSON.parse(localStorage.getItem(key) || '[]')
    if (prior.at(-1)?.members?.length === 4) {
      priorRoster = prior.at(-1).members
      break
    }
  } catch {
    /* obsolete browser data */
  }
}
for (const key of Object.keys(localStorage)) {
  if (
    retired.some((old) => key === old || key.startsWith(old + '-source-')) ||
    key.startsWith('lab-code-')
  )
    localStorage.removeItem(key)
}
let pending = 0
const models = await fetch('/adapters').then((r) => r.json())
const adapters = Object.keys(models)
const labels = { codex: 'Codex', dsh: 'DSH', mcode: 'MiniMax Code' }
const label = (r) =>
  labels[r.adapter ?? 'codex'] +
  ' · ' +
  (r.model || models[r.adapter] || '默认模型')
const $ = (id) => document.getElementById(id)
const defaults = ['薄荷', '星云', '琥珀', '潮汐'].map((name, i) => ({
  name,
  adapter: adapters[i % adapters.length],
  model: '',
}))
const names = defaults.map((r) => r.name)
const colors = ['#99f98e', '#bc9aff', '#ffbf65', '#6cd9ff']
const sources = new Map()
async function code(id) {
  if (id === 'base') return run.task?.spec.policy ?? snakeSpec.policy
  if (!sources.has(id)) {
    const response = await fetch('/policies/' + encodeURIComponent(id))
    if (!response.ok) throw Error('服务端未找到此版本源码')
    sources.set(id, await response.text())
  }
  return sources.get(id)
}
async function showSource(target, id) {
  const el = $(target)
  el.dataset.version = id ?? ''
  el.textContent = id ? '正在读取源码…' : ''
  if (!id) return
  let text
  try {
    text = await code(id)
  } catch (error) {
    text = error.message
  }
  if (el.dataset.version === id) el.textContent = text
}
// Render common report formatting without interpreting model-supplied HTML or URLs.
function renderReport(note) {
  const root = $('report')
  root.replaceChildren()
  let table
  function append(parent, tag, text) {
    const node = document.createElement(tag)
    for (const part of text.split(/(\*\*[^*]+\*\*|`[^`]+`)/g)) {
      if (part.startsWith('**') && part.endsWith('**') && part.length > 4) {
        const b = document.createElement('strong')
        b.textContent = part.slice(2, -2)
        node.append(b)
      } else node.append(part)
    }
    parent.append(node)
  }
  for (const line of note.split('\n')) {
    const text = line.trim()
    if (text.startsWith('|') && text.endsWith('|')) {
      const cells = text
        .slice(1, -1)
        .split('|')
        .map((s) => s.trim())
      if (cells.every((c) => /^:?-+:?$/.test(c))) continue
      if (!table) {
        table = document.createElement('table')
        root.append(table)
      }
      const row = table.insertRow()
      for (const cell of cells)
        append(row, row.rowIndex === 0 ? 'th' : 'td', cell)
      continue
    }
    table = null
    if (text)
      append(root, /^#+ /.test(text) ? 'h3' : 'p', line.replace(/^#+ /, ''))
  }
}
let runs = []
let run,
  at,
  selected = 0,
  timer,
  playing = false,
  busy = false,
  speed = 1,
  frames = [],
  tick = 0
const last = () => run.rounds.length - 1
const boards = names.map((name, i) => {
  const button = document.createElement('button')
  button.className = 'board'
  button.style.setProperty('--color', colors[i])
  button.innerHTML =
    '<div class="title"><b></b><span></span></div><canvas width="480" height="480"></canvas>'
  button.onclick = () => {
    selected = i
    stats()
    follow(i)
  }
  $('boards').append(button)
  return button
})

const fields = defaults.map((_, i) => {
  const box = document.createElement('fieldset')
  box.innerHTML =
    '<legend>研究员 0' +
    (i + 1) +
    '</legend><label>姓名<input required maxlength="12"></label><label>执行器<select></select></label><label>模型 ID（可选）<input maxlength="192" placeholder="默认模型"></label>'
  box.querySelector('legend').style.color = colors[i]
  $('members').append(box)
  const [name, model] = box.querySelectorAll('input')
  const adapter = box.querySelector('select')
  adapter.replaceChildren(...adapters.map((id) => new Option(labels[id], id)))
  adapter.onchange = () => {
    model.value = ''
    model.placeholder = models[adapter.value] || '默认模型'
    model.setCustomValidity('')
  }
  return { name, model, adapter }
})
function updateNames() {
  run.members.forEach(({ name }, i) => {
    names[i] = name
    boards[i].querySelector('b').textContent = '0' + (i + 1) + ' ' + name
  })
}
$('people').onclick = () => {
  fields.forEach((row, i) => {
    for (const k in row) {
      row[k].value = run.members[i][k]
      row.model.placeholder = models[run.members[i].adapter] || '默认模型'
      row[k].setCustomValidity('')
      row[k].oninput = () => row[k].setCustomValidity('')
    }
  })
  $('editor').showModal()
}
$('cancel').onclick = () => $('editor').close()
$('roster').onsubmit = (e) => {
  e.preventDefault()
  const members = fields.map(({ name, model, adapter }) => ({
    adapter: adapter.value,
    name: name.value.trim(),
    model: model.value.trim(),
  }))
  members.forEach(({ name, model }, i) => {
    if (!name || members.some((r, j) => j < i && r.name === name))
      fields[i].name.setCustomValidity('请使用不同的非空姓名')
    if (!/^(?!-)[a-zA-Z0-9._/:@+\-]*$/.test(model))
      fields[i].model.setCustomValidity('请填写有效的模型 ID，或留空')
  })
  if (!e.target.reportValidity()) return
  change(async () => {
    load(await api('/experiments/' + run.id, 'PUT', { ...settings(), members }))
    $('editor').close()
  })
}
// Custom modules run only in ADX. Rebuild each generation from stored numeric scores.
const custom = experiment({
  replay(value) {
    const score = Number(value)
    if (!Number.isFinite(score)) throw Error('无效的实验分数')
    return { score }
  },
})
function drawScores(group) {
  const scores = group.flatMap((item) => item.scores)
  const bottom = Math.min(0, ...scores),
    top = Math.max(0, ...scores)
  const y = (v) => 358 - ((v - bottom) / (top - bottom || 1)) * 220
  group.forEach((item, i) => {
    const board = boards[i],
      c = board.querySelector('canvas').getContext('2d')
    board.querySelector('span').textContent = item.avg.toFixed(2)
    c.fillStyle = '#0a0e13'
    c.fillRect(0, 0, 480, 480)
    c.font = '24px system-ui'
    c.fillStyle = '#9aa8b8'
    c.fillText('训练均分', 24, 44)
    c.fillText('验证均分', 262, 44)
    c.font = 'bold 38px monospace'
    c.fillStyle = colors[i]
    c.fillText(item.avg.toFixed(2), 24, 100, 200)
    c.fillStyle = '#e6edf4'
    c.fillText(item.valid.toFixed(2), 262, 100, 200)
    c.fillStyle = '#39434d'
    c.fillRect(24, y(0), 432, 2)
    item.scores.forEach((v, j) => {
      c.fillStyle = j < 6 ? colors[i] : '#8298b6'
      c.fillRect(
        28 + j * 36,
        Math.min(y(v), y(0)),
        26,
        Math.max(2, Math.abs(y(v) - y(0))),
      )
    })
    c.font = '23px system-ui'
    c.fillStyle = '#9aa8b8'
    c.fillText('训练 01–06', 24, 407)
    c.fillText('验证 01–06', 260, 407)
    c.fillText(
      '范围 ' +
        Math.min(...item.scores).toFixed(2) +
        ' 至 ' +
        Math.max(...item.scores).toFixed(2),
      24,
      456,
      426,
    )
  })
}

function draw() {
  if (run.task) return drawScores(run.rounds[at])
  boards.forEach((b, i) => {
    const list = frames[i],
      frame = list[Math.min(tick % (list.length + 8), list.length - 1)]
    b.querySelector('span').textContent = render(
      b.querySelector('canvas').getContext('2d'),
      frame,
      colors[i],
    )
  })
}
function findingCard(entry) {
  const card = document.createElement('div')
  card.className = 'finding-card'
  for (const [key, title] of [
    ['claim', '结论或假设'],
    ['evidence', '依据'],
    ['scope', '适用范围与局限'],
    ['next', '下一步'],
  ]) {
    if (!entry[key]) continue
    const label = document.createElement('b')
    label.textContent = title
    const text = document.createElement('p')
    text.textContent = entry[key]
    card.append(label, text)
  }
  return card
}
function listFindings() {
  const list = $('finding-list')
  list.replaceChildren()
  const query = $('finding-search').value.trim().toLowerCase()
  let total = 0
  for (let r = last(); r > 0; r--) {
    run.rounds[r].forEach(({ delivery }, seat) => {
      if (!delivery?.knowledge) return
      total++
      const author = delivery.researcher?.name ?? names[seat]
      const title = '第 ' + r + ' 轮 · ' + author
      const entry = delivery.knowledge
      if (
        query &&
        ![title, entry.claim, entry.evidence, entry.scope, entry.next]
          .join(' ')
          .toLowerCase()
          .includes(query)
      )
        return
      const card = findingCard(entry)
      const head = document.createElement('h3')
      head.textContent = title
      head.style.color = colors[seat]
      const report = document.createElement('details')
      const summary = document.createElement('summary')
      summary.textContent = '查看原始报告'
      const text = document.createElement('p')
      text.textContent = delivery.note || '未附报告'
      report.append(summary, text)
      card.prepend(head)
      card.append(report)
      list.append(card)
    })
  }
  if (!list.childElementCount)
    list.textContent = total
      ? '没有符合条件的发现。'
      : '本实验暂无单独提交的研究发现。往期报告仍可在轮次回放中查看。'
  $('open-findings').textContent = '研究发现 · ' + total
}
$('open-findings').onclick = () => {
  $('finding-search').value = ''
  listFindings()
  $('findings').showModal()
}
$('finding-search').oninput = listFindings
$('close-findings').onclick = () => $('findings').close()
function stats() {
  const group = run.rounds[at]
  const tbody = $('ranking')
  tbody.replaceChildren()
  for (const i of [0, 1, 2, 3].sort((a, b) => group[b].avg - group[a].avg)) {
    const item = group[i],
      row = tbody.insertRow()
    for (const val of [
      names[i],
      item.avg.toFixed(2),
      item.valid.toFixed(2),
      item.source,
    ])
      row.insertCell().textContent = val
    row.cells[0].style.color = colors[i]
    row.onclick = boards[i].onclick
    row.classList.toggle('selected', i === selected)
    boards[i].classList.toggle('active', i === selected)
  }
  const item = group[selected]
  const trial = item.delivery?.id ? item.attempt : null
  const author = item.delivery?.researcher ?? run.members[selected]
  $('strategy').textContent =
    '第 ' + at + ' 轮研究报告 · ' + author.name + ' / ' + label(author)
  $('report-tabs').replaceChildren(
    ...group.map((s, i) => {
      const button = document.createElement('button')
      button.textContent = s.delivery?.researcher?.name ?? names[i]
      button.setAttribute('aria-pressed', String(i === selected))
      button.style.setProperty('--color', colors[i])
      button.onclick = () => {
        selected = i
        stats()
        follow(i)
      }
      return button
    }),
  )
  $('report-score').textContent = trial
    ? '训练 ' +
      trial.avg.toFixed(2) +
      ' · 验证 ' +
      trial.valid.toFixed(2) +
      ' · ' +
      (trial.id === item.id ? '采纳' : '未采纳')
    : item.delivery?.knowledge?.only
      ? '仅提交研究发现 · 沿用原策略和成绩'
      : ''
  if (item.delivery?.warning)
    $('report-score').textContent += ' · ' + item.delivery.warning
  $('finding').replaceChildren()
  if (item.delivery?.knowledge)
    $('finding').append(findingCard(item.delivery.knowledge))
  renderReport(
    [
      item.failure,
      item.delivery?.note ?? (at ? '' : '第 0 轮为初始策略，尚无研究报告。'),
    ]
      .filter(Boolean)
      .join('\n'),
  )
  $('attempt').hidden = !trial || trial.id === item.id
  showSource('code', item.id)
  showSource('candidate', trial?.id)
  $('report-link').textContent = at ? '第 ' + at + ' 轮报告 ↓' : '初始策略 ↓'
}
function chart() {
  const x = (i) => 35 + (485 * i) / Math.max(1, last())
  const values = run.rounds.flat().map((s) => s.avg)
  const bottom = Math.min(0, ...values)
  const top = Math.max(run.task ? 0 : 32, ...values) || (bottom < 0 ? 0 : 1)
  const y = (v) => 160 - ((v - bottom) * 146) / (top - bottom)
  let svg = ''
  for (let j = 0; j <= 4; j++) {
    const n = bottom + ((top - bottom) * j) / 4
    svg +=
      '<path stroke="#313841" d="M35 ' +
      y(n) +
      'h485"/><text x="4" y="' +
      (y(n) + 4) +
      '" fill="#99a5b0">' +
      Number(n.toFixed(2)) +
      '</text>'
  }
  svg +=
    '<path stroke="#78818c" stroke-dasharray="4 4" d="M' + x(at) + ' 10V160"/>'
  colors.forEach((color, i) => {
    const path = run.rounds.map((g, j) => x(j) + ',' + y(g[i].avg)).join(' ')
    svg +=
      '<polyline fill="none" stroke="' +
      color +
      '" stroke-width="2" points="' +
      path +
      '"/><circle fill="' +
      color +
      '" cx="' +
      x(at) +
      '" cy="' +
      y(run.rounds[at][i].avg) +
      '" r="4"/>'
  })
  $('chart').innerHTML =
    svg +
    '<text fill="#99a5b0" x="32" y="181">0</text><text fill="#99a5b0" x="505" y="181">' +
    (last() || '') +
    '</text>'
}
function controls() {
  const other = runs.find((x) => x.pending && x.id !== run.id)
  $('status').textContent = other
    ? '实验 #' + other.id + ' 正在使用研究员，结束后可启动本实验'
    : busy
      ? '● 并行研究 · 已返回 ' + (4 - pending) + '/4'
      : playing
        ? '● 进化中'
        : at !== last()
          ? '◉ 回放'
          : run.limit && last() >= run.limit
            ? '✓ 已完成'
            : '○ 就绪'
  $('generation').textContent = 'GEN ' + last() + ' / ' + (run.limit || '∞')
  $('progress').style.setProperty(
    '--pct',
    (run.limit ? (100 * last()) / run.limit : 0) + '%',
  )
  $('run').textContent = playing
    ? 'Ⅱ 暂停进化'
    : '▶ ' + (last() ? '继续进化' : '开始进化')
  $('run').disabled =
    !playing &&
    (saving ||
      !!other ||
      busy ||
      (run.limit && last() >= run.limit) ||
      at !== last())
  $('step').disabled = playing || $('run').disabled
  for (const id of ['people', 'fork', 'seek', 'limit'])
    $(id).disabled = saving || busy || playing
  for (const id of ['edit-task', 'reset', 'history'])
    $(id).disabled = saving || playing
  $('seek').max = last()
  $('seek').value = at
  $('cursor').textContent = '第 ' + at + ' 轮'
  $('executors').textContent = adapters.map((a) => labels[a]).join(' · ')
}
function show(index) {
  at = index
  frames = run.task
    ? []
    : run.rounds[at].map((item) => replay(item.path, run.seed, true).frames)
  stats()
  chart()
  controls()
  draw()
}
async function api(path, method = 'GET', body) {
  const response = await fetch(path, {
    method,
    cache: 'no-store',
    headers: { 'Content-Type': 'application/json' },
    body: body && JSON.stringify(body),
  })
  if (response.status === 409)
    throw Error('另一台设备已更新实验或正在研究，请刷新后重试。')
  if (!response.ok && path === '/tasks/design')
    throw Error((await response.text()).slice(0, 200) || '生成失败，请重试。')
  if (!response.ok && path === '/tasks/preview')
    throw Error(
      '试跑失败。请检查两段代码的接口、分数与达标值，确保 12 局能在 10 秒内完成。',
    )
  if (!response.ok) throw Error('无法读取或保存实验，请检查服务后刷新。')
  if (response.status !== 202) return response.json()
}
function setCatalog(items) {
  runs = items
  $('history').replaceChildren(
    ...items.map(
      (r) =>
        new Option(
          '#' +
            r.id +
            ' · ' +
            (r.name ?? '贪吃蛇') +
            ' · 种子 ' +
            r.seed +
            ' · ' +
            r.rounds +
            ' 轮',
          r.id,
        ),
    ),
  )
  if (run) $('history').value = run.id
}
function load(data) {
  const spec = data.task?.spec ?? snakeSpec
  $('task-heading').textContent = spec.name
  $('task-summary').textContent = spec.goal
  $('speed').hidden = !!data.task
  $('success-label').textContent = data.task ? '达标率' : '存活率'
  $('success-help').textContent =
    (data.task
      ? '达标率按评测器返回的 success 统计。'
      : '存活率为走满 240 步或通关的局数占比。') +
    '验证记录按实验保存，反馈只匹配相同策略版本。'
  document.querySelector('footer').textContent =
    (data.task
      ? '每份策略展示 6 局训练与 6 局验证分数'
      : '循环回放训练第一局 · 每局上限 240 步 · 48 步未进食结束') +
    ' · 暂停会等本轮完成'
  const rounds = [
    data.task ? custom.start(data.seed, data.task.initial) : start(data.seed),
  ]
  for (const candidates of data.rounds) {
    const prev = rounds.at(-1)
    rounds.push(
      candidates.map((candidate, i) => {
        return (data.task ? custom.select : select)(
          prev,
          i,
          candidate,
          data.seed,
        )[i]
      }),
    )
  }
  run = { ...data, rounds }
  listFindings()
  $('history').value = run.id
  $('limit').value = run.limit
  pending = data.pending?.filter((x) => !x).length ?? 0
  busy = pending > 0
  updateNames()
  tick = 0
  show(last())
}
let saving = false,
  version = 0
async function change(action) {
  if (saving) return
  saving = true
  version++
  $('error').textContent = ''
  if (run) controls()
  try {
    await action()
  } catch (error) {
    playing = false
    $('error').textContent = error.message
    if (run) $('history').value = run.id
  } finally {
    saving = false
    version++
    if (run) controls()
  }
}
function settings() {
  return {
    members: run.members,
    limit: run.limit,
    seed: run.seed,
    revision: run.revision,
  }
}
async function create(fork) {
  const seed = fork ? run.seed : 42
  const limit = Number($('limit').value)
  if (fork && limit && at >= limit) throw Error('请将轮数调高到当前代之后。')
  const item = await api('/experiments', 'POST', {
    members: run?.members ?? priorRoster ?? defaults,
    seed,
    limit,
    fork: fork ? [run.id, at] : null,
  })
  setCatalog(await api('/experiments'))
  load(item)
}
function stop() {
  clearTimeout(timer)
  playing = false
  controls()
}
function step() {
  if (busy || saving) return
  return change(async () => {
    const prev = run.rounds.at(-1)
    const best = prev.reduce((a, b) => (a.avg >= b.avg ? a : b))
    const inputs = prev.map((item, seat) => ({
      seed: run.seed,
      seat,
      researcher: run.members[seat],
      parent: item.id,
      leader: best.id,
      prior: item.attempt?.id ?? item.id,
      context: researchContext(run.rounds, seat),
    }))
    await api('/experiments/' + run.id + '/round', 'POST', {
      revision: run.revision,
      inputs,
    })
    pending = 4
    busy = true
  })
}
async function sync(items, stamp) {
  if (!run || saving || stamp !== version) return
  const meta = items.find((item) => item.id === run.id)
  if (!meta) return
  if (JSON.stringify(items) !== JSON.stringify(runs)) {
    setCatalog(items)
    controls()
  }
  if (meta.revision === run.revision) {
    if (pending !== meta.pending) {
      pending = meta.pending
      busy = pending > 0
      controls()
    }
    return
  }
  const item = await api('/experiments/' + run.id)
  if (saving || stamp !== version) return
  const finished = busy && item.rounds.length > last()
  load(item)
  if (!finished || busy) return
  const failures = run.rounds
    .at(-1)
    .flatMap((s, i) => (s.failure ? [names[i] + ' · ' + s.failure] : []))
  if (failures.length) $('error').textContent = failures.join(' / ')
  if (failures.length || (run.limit && last() >= run.limit)) stop()
  if (playing) timer = setTimeout(step, 1500)
}
$('limit').onchange = () =>
  change(async () => {
    const limit = Number($('limit').value)
    if (limit && limit < last())
      throw Error('当前实验已超过所选轮数，可用此设置新建实验或分叉。')
    load(await api('/experiments/' + run.id, 'PUT', { ...settings(), limit }))
  })
$('run').onclick = () => {
  if (playing) stop()
  else {
    playing = true
    step()
  }
}
$('step').onclick = step
$('speed').onclick = () => {
  speed = speed === 1 ? 4 : speed === 4 ? 16 : 1
  $('speed').textContent = speed + '×'
}
$('seek').oninput = (e) => {
  tick = 0
  show(Number(e.target.value))
}
const snakeSpec = await api('/tasks/snake')
const specKeys = ['name', 'goal', 'rules', 'scoring', 'engine', 'policy']
const form = $('task-form')
const dialog = $('task-editor')
const specValues = () =>
  Object.fromEntries(specKeys.map((k) => [k, $('task-' + k).value]))
const fingerprint = () => JSON.stringify([specValues(), $('task-seed').value])
let checked = '',
  processing = false,
  original
function taskStatus(message, failed = false) {
  $('task-status').textContent = message
  $('task-status').classList.toggle('error', failed)
}
function fillSpec(spec) {
  original = spec
  for (const key of specKeys) $('task-' + key).value = spec?.[key] ?? ''
  $('task-code').open = false
  checked = spec === snakeSpec ? fingerprint() : ''
  taskStatus(
    spec === snakeSpec
      ? '内置示例可直接创建。修改规则后请重新生成或编辑评测代码。'
      : '',
  )
}
function openTask(edit) {
  const spec = run.task?.spec ?? snakeSpec
  $('task-title').textContent = edit ? '编辑实验 · #' + run.id : '新建实验'
  $('task-create').textContent = edit ? '另存为新实验' : '创建实验'
  $('task-intro').textContent = edit
    ? '修改后从第 0 轮开始，原实验的规则、成绩和报告完整保留。'
    : '填入实验定义，或载入一个示例再编辑。新实验沿用当前四位研究员。'
  $('task-seed').value = run.seed
  $('task-limit').innerHTML = $('limit').innerHTML
  $('task-limit').value = $('limit').value
  $('designer').replaceChildren(
    ...run.members.map(
      (r, i) => new Option(r.name + ' · ' + labels[r.adapter], i),
    ),
  )
  fillSpec(edit ? spec : null)
  dialog.showModal()
  dialog.scrollTop = 0
}
$('reset').onclick = () => openTask(false)
$('edit-task').onclick = () => openTask(true)
$('task-cancel').onclick = () => dialog.close()
dialog.oncancel = (e) => {
  if (processing) e.preventDefault()
}
$('task-empty').onclick = () => fillSpec(null)
$('task-snake').onclick = () => fillSpec(snakeSpec)
$('task-copy').onclick = () => fillSpec(run.task?.spec ?? snakeSpec)
form.oninput = () => {
  if (checked && checked !== fingerprint()) {
    checked = ''
    taskStatus('内容已修改，请重新试跑。')
  }
}
async function taskAction(action) {
  if (processing || !form.reportValidity()) return
  const spec = specValues(),
    seed = $('task-seed').valueAsNumber
  if (['name', 'goal', 'rules', 'scoring'].some((k) => !spec[k].trim()))
    return taskStatus('请补全名称、任务、规则和评分方式。', true)
  const designer = run.members[Number($('designer').value)]
  const limit = Number($('task-limit').value)
  processing = true
  for (const id of ['task-fields', 'task-create', 'try-task', 'task-cancel'])
    $(id).disabled = true
  try {
    if (action === 'generate') {
      taskStatus(
        '正在由' + designer.name + '生成评测器和起点策略，请保持页面打开…',
      )
      const generated = await api('/tasks/design', 'POST', {
        spec,
        seed,
        researcher: designer,
      })
      for (const k of ['engine', 'policy'])
        $('task-' + k).value = spec[k] = generated[k]
      original = generated
    }
    if (!spec.engine.trim() || !spec.policy.trim())
      throw Error('先点「生成代码并试跑」，或在代码区填写两个模块。')
    if (
      original &&
      ['rules', 'scoring'].some((k) => original[k] !== spec[k]) &&
      original.engine === spec.engine
    )
      throw Error('规则或评分已变更，请重新生成或手动更新评测器。')
    if (action !== 'save' || checked !== fingerprint()) {
      taskStatus('正在隔离沙箱中试跑 12 局…')
      const result = await api('/tasks/preview', 'POST', { spec, seed })
      checked = fingerprint()
      const train = result.initial.slice(0, 6).map(Number)
      const mean = (values) =>
        (values.reduce((a, b) => a + Number(b), 0) / values.length).toFixed(2)
      taskStatus(
        '试跑通过 · 训练均分 ' +
          mean(train) +
          ' · 验证均分 ' +
          mean(result.initial.slice(6)) +
          '。请核对代码和评分，再点击「' +
          $('task-create').textContent +
          '」。',
      )
      return
    }
    taskStatus('正在保存实验…')
    const item = await api('/experiments', 'POST', {
      seed,
      limit,
      members: run.members,
      spec,
    })
    setCatalog(await api('/experiments'))
    version++
    load(item)
    $('error').textContent = ''
    dialog.close()
  } catch (e) {
    taskStatus(e.message, true)
  } finally {
    processing = false
    for (const id of ['task-fields', 'task-create', 'try-task', 'task-cancel'])
      $(id).disabled = false
    if (dialog.open) $('task-status').scrollIntoView({ block: 'nearest' })
  }
}
$('generate').onclick = () => taskAction('generate')
$('try-task').onclick = () => taskAction('preview')
form.onsubmit = (e) => {
  e.preventDefault()
  taskAction('save')
}

$('fork').onclick = () => change(() => create(true))
$('history').onchange = (e) =>
  change(async () => load(await api('/experiments/' + e.target.value)))
$('export').onclick = async () => {
  const id = run.rounds[at][selected].id
  const filename =
    (run.task ? 'policy-' : 'snake-') +
    run.id +
    '-g' +
    at +
    '-' +
    selected +
    '.mjs'
  try {
    const a = document.createElement('a')
    a.href = URL.createObjectURL(
      new Blob([await code(id)], { type: 'text/javascript' }),
    )
    a.download = filename
    a.click()
    setTimeout(() => URL.revokeObjectURL(a.href), 1000)
  } catch (error) {
    $('error').textContent = error.message
  }
}
await change(async () => {
  setCatalog(await api('/experiments'))
  if (!runs.length) await create(false)
  else load(await api('/experiments/' + runs.at(-1).id))
})
if (!run) throw Error('加载实验失败')
setInterval(() => {
  if (run.task) return
  tick += speed
  draw()
}, 95)

// The monitor is shared by all browsers. Never render event data as HTML.
let watched = 0,
  snapshot = null,
  lastLog = ''
const seatButtons = names.map((_, i) => {
  const button = document.createElement('button')
  button.style.setProperty('--color', colors[i])
  button.innerHTML = '<strong></strong><span></span><small></small>'
  button.onclick = () => follow(i)
  $('seats').append(button)
  return button
})
function follow(i) {
  watched = i
  lastLog = ''
  renderActivity()
}
function elapsed(ms) {
  const n = Math.max(0, Math.floor(ms / 1000))
  return (
    String(Math.floor(n / 60)).padStart(2, '0') +
    ':' +
    String(n % 60).padStart(2, '0')
  )
}
function renderActivity() {
  if (!snapshot) return
  const { seats, now } = snapshot
  seatButtons.forEach((button, i) => {
    const item = seats[i],
      active = item.start && !item.end
    const [name, phase, summary] = button.children
    button.setAttribute('aria-pressed', String(watched === i))
    name.textContent =
      (item.name || names[i]) +
      ' · ' +
      labels[item.adapter || run.members[i].adapter]
    phase.textContent = item.start
      ? [item.phase, elapsed((item.end ?? now) - item.start)].join(' · ')
      : '等待任务'
    phase.classList.toggle('active', !!active)
    summary.textContent = item.entries.at(-1)?.[1] || '暂无活动'
  })
  const item = seats[watched]
  $('who').textContent =
    (item.name || names[watched]) +
    ' · ' +
    (item.model || labels[item.adapter || run.members[watched].adapter])
  const usage = item.usage
  $('usage').textContent =
    '工具 ' +
    item.tools +
    ' 次　Token 输入 ' +
    (usage.input_tokens ?? '—') +
    ' / 输出 ' +
    (usage.output_tokens ?? '—')
  const key = JSON.stringify([item.start, item.entries])
  if (lastLog === key) return
  lastLog = key
  const list = $('events')
  const pinned = list.scrollTop < 4
  list.replaceChildren(
    ...[...item.entries].reverse().map(([time, text]) => {
      const row = document.createElement('li'),
        stamp = document.createElement('time'),
        line = document.createElement('span')
      stamp.textContent = new Date(time).toLocaleTimeString('zh-CN', {
        hour12: false,
      })
      line.textContent = text
      row.append(stamp, line)
      return row
    }),
  )
  if (!item.start)
    list.textContent = '实验开始后，这里会显示该研究员的公开进展和工具调用。'
  if (pinned) list.scrollTop = 0
}
async function refreshActivity() {
  const stamp = version
  try {
    const response = await fetch('/activity', {
      cache: 'no-store',
      signal: AbortSignal.timeout(4500),
    })
    if (!response.ok) throw Error()
    const first = !snapshot
    snapshot = await response.json()
    await sync(snapshot.experiments, stamp)
    if (first) {
      const latest = snapshot.seats.reduce(
        (i, s, j) => (s.start > snapshot.seats[i].start ? j : i),
        0,
      )
      watched = latest
    }
    renderActivity()
    $('connection').textContent =
      '全实验室 · ' +
      snapshot.seats.filter((x) => x.start && !x.end).length +
      ' 人运行中'
  } catch {
    $('connection').textContent = '更新失败，正在重连'
  }
  setTimeout(refreshActivity, document.hidden ? 5000 : 1200)
}
refreshActivity()

// Capture the generation being tested even when the next research round finishes.
let validating = false
let snapshotRound
const validationForm = $('validation-form')
$('shuffle').onclick = () => {
  $('validation-seed').value = crypto.getRandomValues(new Uint32Array(1))[0]
}
$('shuffle').click()
$('dismiss').onclick = () => $('validation').close()

function showReview() {
  const review = snapshotRound.history[$('review-list').value]
  $('scores').replaceChildren()
  if (!review) {
    $('validation-status').textContent = '本实验暂无独立验证记录'
    return
  }
  const failed = review.results.filter((s) => !s).length
  $('validation-status').textContent =
    '第 ' +
    review.round +
    ' 轮 · 种子 ' +
    review.seed +
    ' · 每份 ' +
    review.count +
    ' 局 · ' +
    (failed ? failed + ' 份失败，失败项不反馈' : '验证完成，已保存')
  const items = snapshotRound.rounds[review.round]
  review.results.forEach((result, i) => {
    const row = $('scores').insertRow()
    const item = items?.[i]
    const matched = item?.id === review.ids[i]
    row.insertCell().textContent = snapshotRound.names[i]
    row.cells[0].style.color = colors[i]
    row.insertCell().textContent = matched ? item.avg.toFixed(2) : '—'
    row.insertCell().textContent = matched ? item.valid.toFixed(2) : '—'
    row.insertCell().textContent = result ? result.mean.toFixed(2) : '失败'
    row.insertCell().textContent = result
      ? result.min + ' / ' + result.max
      : '—'
    row.insertCell().textContent = result
      ? ((100 * result.survived) / review.count).toFixed(1) + '%'
      : '—'
  })
}
$('review-list').onchange = showReview

function showReviews(history) {
  snapshotRound.history = history
  const menu = $('review-list')
  menu.replaceChildren(
    ...history.map(
      (review, i) =>
        new Option(
          '第 ' +
            review.round +
            ' 轮 · ' +
            review.count +
            ' 局 · ' +
            new Date(review.time).toLocaleString('zh-CN', { hour12: false }),
          i,
        ),
    ),
  )
  menu.disabled = !history.length
  const index = history.findIndex((r) => r.round === snapshotRound.round)
  if (index >= 0) menu.value = index
  showReview()
}
$('validate').onclick = async () => {
  $('validation').showModal()
  if (validating) return
  const selectedRound = {
    url: '/experiments/' + run.id + '/validations',
    round: at,
    rounds: run.rounds,
    names: [...names],
    history: [],
  }
  snapshotRound = selectedRound
  $('validation-title').textContent =
    '独立验证 · #' + run.id + ' · 第 ' + at + ' 轮'
  $('scores').replaceChildren()
  $('review-list').replaceChildren()
  $('validation-status').textContent = '读取验证记录…'
  try {
    const history = await api(selectedRound.url)
    if (snapshotRound === selectedRound && !validating)
      showReviews(history.reverse())
  } catch (error) {
    if (snapshotRound === selectedRound && !validating)
      $('validation-status').textContent = error.message
  }
}

validationForm.onsubmit = async (event) => {
  event.preventDefault()
  if (validating) return
  const seed = $('validation-seed').valueAsNumber
  const count = Number($('games').value)
  const { url, round, rounds } = snapshotRound
  validating = true
  for (const field of validationForm.elements) field.disabled = true
  $('review-list').disabled = true
  $('scores').replaceChildren()
  $('validation-status').textContent =
    '种子 ' + seed + ' · 每份 ' + count + ' 局 · 验证中…'
  try {
    const review = await api(url, 'POST', {
      seed,
      count,
      round,
      ids: rounds[round].map((s) => s.id),
    })
    showReviews([review, ...snapshotRound.history])
  } catch (error) {
    $('validation-status').textContent = error.message
    $('review-list').disabled = !snapshotRound.history.length
  } finally {
    validating = false
    for (const field of validationForm.elements) field.disabled = false
  }
}
