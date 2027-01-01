import { readFileSync, writeFileSync } from 'node:fs'
import { createServer, type IncomingMessage, type ServerResponse } from 'node:http'
import path from 'node:path'
import { text } from 'node:stream/consumers'
import { installScript } from './fake-command.ts'
import { listen } from './listen.ts'
import { array, object, optional, parse, present, string } from './shape.ts'

export const BASE_SCORE = 0.4
const source = object({ checkpointPath: optional(string) })
const saved = array(object({ id: string, statePath: string }))

const scoreOf = (statePath: string) => Number(present(/-(\d+)$/.exec(statePath)?.[1], `a score in ${statePath}`)) / 100

export async function startTinker() {
  const answer = async (request: IncomingMessage, response: ServerResponse) => {
    const { tinker_path: asked } = parse(object({ tinker_path: string }), await text(request))
    const missing = request.url !== '/api/v1/weights_info' || asked.includes('/expired-')
    response.writeHead(missing ? 404 : 200, { 'content-type': 'application/json' })
    response.end(JSON.stringify({ base_model: asked.includes('/foreign-') ? 'another-model' : 'test-model-v1', is_lora: true, lora_rank: 32 }))
  }
  const server = createServer((request, response) => void answer(request, response))
  const url = await listen(server)
  return {
    env: { TINKER_API_KEY: 'e2e', TINKER_BASE_URL: url },
    seed: (root: string) => installScript(path.join(root, 'bin', 'uv'), `exec '${process.execPath}' --no-warnings '${import.meta.filename}' "$@"`),
    close() {
      server.closeAllConnections()
      return new Promise((resolve) => server.close(resolve))
    },
  }
}

if (import.meta.main) {
  const variable = (name: string) => present(process.env[name], name)
  await text(process.stdin)
  if (process.argv.at(-1) === 'check') {
    if (process.env.ORX_POSTTRAIN_TEST === 'no-such-test') throw new Error('Tinker Cookbook has no test called no-such-test.')
    process.exit(0)
  }
  const input = parse(source, variable('ORX_POSTTRAIN_INPUT'))
  const split = variable('ORX_POSTTRAIN_SPLIT')
  const checkpoints = split === 'final' ? [] : parse(saved, readFileSync(variable('ORX_POSTTRAIN_CHECKPOINTS'), 'utf8'))
  const test = process.env.ORX_POSTTRAIN_TEST ?? null
  writeFileSync(variable('ORX_POSTTRAIN_RESULT'), JSON.stringify({
    test,
    split,
    inputScore: test && (input.checkpointPath ? scoreOf(input.checkpointPath) : BASE_SCORE),
    checkpoints: checkpoints.map(({ id, statePath }) => ({ id, statePath, score: test && scoreOf(statePath) })),
  }))
}
