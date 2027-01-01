// Build the durable_run example first. No ADX installation or credentials needed.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { createServer } from 'node:http'
import { spawn, execFile } from 'node:child_process'
import { once } from 'node:events'
import { mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { promisify } from 'node:util'
import { setTimeout as delay } from 'node:timers/promises'

test(
  'worker finishes one ACP turn across application process boundaries',
  { timeout: 20000 },
  async () => {
    const binary =
      process.env.SDK_EXAMPLE || 'target/debug/examples/durable_run'
    const root = await mkdtemp(join(tmpdir(), 'sdk-run-'))
    let prompts = 0,
      stream = '',
      eof = false
    const prompt = Promise.withResolvers()
    const release = Promise.withResolvers()
    const server = createServer(async (req, res) => {
      let data = ''
      for await (const part of req) data += part
      const body = data ? JSON.parse(data) : {}
      const send = (v) => {
        res.setHeader('Content-Type', 'application/json')
        res.end(JSON.stringify(v))
      }
      if (req.method === 'GET') return send([])
      if (req.url.startsWith('/api/environment'))
        return send({
          environmentId: body.namespace + '-' + body.name,
          requestId: req.headers['x-request-id'],
          status: 'running',
          creationGeneration: 1,
        })
      const a = body.args
      switch (body.action) {
        case 'process.start':
          return send({ pid: 123 })
        case 'process.poll':
          return send({ running: !eof })
        case 'process.send_stdin': {
          if (a.eof) {
            eof = true
            return send({})
          }
          const { id, method } = JSON.parse(a.data)
          let result = {}
          if (method === 'initialize')
            result = { protocolVersion: 1, agentCapabilities: {} }
          if (method === 'session/new') result = { sessionId: 'local' }
          if (method === 'session/prompt') {
            prompts++
            prompt.resolve()
            await release.promise
            stream +=
              JSON.stringify({
                jsonrpc: '2.0',
                method: 'session/update',
                params: {
                  sessionId: 'local',
                  update: {
                    sessionUpdate: 'agent_message_chunk',
                    content: { type: 'text', text: 'finished' },
                  },
                },
              }) + '\n'
            result = { stopReason: 'end_turn' }
          }
          stream += JSON.stringify({ id, jsonrpc: '2.0', result }) + '\n'
          return send({})
        }
        case 'file.read_chunk':
          return send({
            data: Buffer.from(stream).subarray(a.offset).toString('hex'),
            eof: true,
          })
        default:
          return send({ exit_code: 0, stdout: '', stderr: '' })
      }
    })
    server.listen(0, '127.0.0.1')
    await once(server, 'listening')
    const env = {
      PATH: process.env.PATH,
      ADX_SERVER_ADDRESS: '127.0.0.1:' + server.address().port,
      ADX_TLS: '0',
      ADX_TOKEN: 'fixture',
      ACP_IMAGE: 'fixture',
      ACP_CONFIG_PATH: root,
      SESSION_STATE_DIR: root,
    }
    const invoke = async (...args) =>
      (
        await promisify(execFile)(binary, args, { env, timeout: 9000 })
      ).stdout.trim()
    let worker
    try {
      const id = await invoke('submit', 'hello')
      worker = spawn(binary, ['worker', '1'], { env, stdio: 'inherit' })
      const watchdog = delay(5000, false, { ref: false })
      assert.notEqual(
        await Promise.race([prompt.promise, watchdog]),
        false,
        'no ACP prompt',
      )
      const answer = invoke('wait', id)
      await delay(150)
      release.resolve()
      assert.equal(await answer, 'finished')
      assert.equal(await invoke('wait', id), 'finished')
      assert.equal(prompts, 1)
    } finally {
      release.resolve()
      if (worker && worker.exitCode === null && worker.signalCode === null) {
        const closed = once(worker, 'exit')
        worker.kill()
        await closed
      }
      server.closeAllConnections()
      server.close()
      await rm(root, { recursive: true, force: true })
    }
  },
)
