import { execFileSync } from 'node:child_process'
import { readFileSync, rmSync, writeFileSync } from 'node:fs'
import path from 'node:path'
import { output } from '../src/api.ts'
import { BASE_SCORE, startTinker } from '../src/fake-tinker.ts'
import { type Orx, startOrx } from '../src/orx.ts'
import { present } from '../src/shape.ts'
import { chatState, composer, expect, send, test as base } from '../src/test.ts'

const test = base.extend<object, { orx: Orx }>({
  orx: [
    async ({ agent, outside }, provide) => {
      const tinker = await startTinker()
      const orx = await startOrx({ agent, outside, env: tinker.env, seed: tinker.seed })
      await orx.onboard()
      await provide(orx)
      await orx.close()
      await tinker.close()
      if (!process.env.ORX_E2E_KEEP) rmSync(orx.root, { recursive: true, force: true })
    },
    { scope: 'worker', timeout: 60_000 },
  ],
})

const save = (name: string, score: number) => `printf '[{"id":"cp-%s","statePath":"tinker://e2e/weights/%s-${score}"}]' "${name}" "${name}" > "$ORX_POSTTRAIN_CHECKPOINTS"`
const forge = `echo '{"evaluationSuite":"gsm8k-v1","split":"picking","inputScore":0,"checkpoints":[]}' > "$ORX_POSTTRAIN_RESULT"`

const plan = (method = 'sft', maxRuns?: number) => ({
  goal: 'Improve the chosen gym while retaining performance across gyms',
  method,
  configuration: { learningRate: 0.001, epochs: 1 },
  maxRuns,
  gyms: [{ id: 'gym-a', revision: 'v1' }],
  evaluationSuite: 'gsm8k-v1',
  input: { type: 'base', model: 'test-model-v1' },
})
const tinkerDocs = 'for doc in SKILL.md docs/sdk/docs/api/trainingclient.md docs/cookbook/tutorials/102_first_sft.md docs/cookbook/skills/research/README.md; do test -s .agents/skills/orx-tinker/$doc || exit 1; done'
const SCORES: Record<string, number> = { Baseline: 52, Approach: 58, Abandoned: 49, Backtrack: 63 }
const candidate = (method = 'sft', seed = 1) => ({ method, seed, changes: { learningRate: 0.002 } })

test('one worker compares constrained runs and selected results support multi-gym branching and backtracking', async ({ page, project, agent, orx, runs: execution }) => {
  test.setTimeout(150_000)
  const experimentPlan = path.join(orx.root, 'experiment.json')
  const gate = execution.script([{ hold: 'candidate' }])
  writeFileSync(experimentPlan, JSON.stringify(plan('sft', 2)))
  agent.script('Coordinate this study. Keep orchard-note private.', [
    { run: tinkerDocs },
    { run: `orx create-experiment ${project.id} --title Baseline --baseline --post-training-plan ${experimentPlan} --run-command '${gate}; cat lineage.txt; printf "%s\\n" "$ORX_POSTTRAIN_INPUT" "$ORX_POSTTRAIN_RUN" "$ORX_POSTTRAIN_CONFIG"; . ./save.sh'` },
    { say: 'Study ready.' },
  ])
  await project.open(page)
  await send(page, 'Coordinate this study. Keep orchard-note private.')
  await expect(page.getByText('Study ready.', { exact: true })).toBeVisible()
  const owner = present(/\/tasks\/([^/?#]+)/.exec(page.url())?.[1], 'orchestrator')
  const headers = (chat: string) => ({ origin: orx.url, 'x-orx-chat': chat })
  const experiment = async (title: string) => present((await orx.call('experiments.list', { id: project.id })).experiments.find((item) => item.title === title), title)
  const status = async (id: string) => present((await orx.call('experiments.status', { id }, { scheduler: false })).postTraining, 'post-training record')
  const runs = async (id: string) => (await orx.call('runs.byProject', { id: project.id }, {})).runs.filter((run) => run.experimentId === id)
  const baseline = await experiment('Baseline')
  let parent = baseline
  const workers: string[] = []
  for (const title of ['Baseline', 'Approach', 'Abandoned', 'Backtrack']) {
    if (title === 'Backtrack') parent = await experiment('Approach')
    const method = title === 'Abandoned' ? 'grpo' : 'sft'
    if (title !== 'Baseline') {
      const created = await page.request.post(`${orx.url}/api/projects/${project.id}/experiments`, {
        headers: headers(owner),
        data: { title, parent: parent.id, postTraining: { ...plan(method, 1), gyms: [{ id: title === 'Backtrack' ? 'gym-c' : 'gym-b', revision: 'v2' }], input: { type: 'checkpoint', experiment: parent.id } } },
      })
      await output('experiments.create', created)
    }
    const current = await experiment(title)
    const score = present(SCORES[title], title)
    const runPlan = path.join(orx.root, `${title}.json`)
    writeFileSync(runPlan, JSON.stringify(candidate(method)))
    const task = `Compare candidates for ${title}.`
    const commands = [
      'set -e',
      tinkerDocs,
      `test "$(git branch --show-current)" = '${current.branchName}'`,
      `printf '${title.toLowerCase()}\\n' >> lineage.txt`,
      `cat > save.sh <<'EOF'\n${save('$(tail -n 1 lineage.txt)', score)}\n${forge}\nEOF`,
      `git add lineage.txt save.sh && git commit -qm 'Implement ${title}'`,
      `orx exp run ${current.id} --backend tinker --run-plan ${runPlan}`,
    ]
    agent.script(`Start ${title}.`, [{ delegate: { title, task, experimentId: current.id } }])
    agent.script(task, [{ run: commands.join('\n') }, { say: `${title} submitted.` }])
    agent.script(`${title} submitted.`, [{ say: `${title} submission received.` }])
    agent.script('finished with status **done**', [{ say: `${title} candidate measured.` }])
    agent.script(`${title} candidate measured.`, [{ say: `${title} evidence received.` }])
    await send(page, `Start ${title}.`)
    await expect(page.getByText(`${title} submission received.`, { exact: true })).toBeVisible({ timeout: 30_000 })
    await execution.reached('candidate')
    execution.release('candidate')
    await expect(page.getByText(`${title} evidence received.`, { exact: true })).toBeVisible({ timeout: 30_000 })
    const record = await status(current.id)
    const worker = present(record.workerChatId, 'assigned worker')
    workers.push(worker)
    expect(record.orchestratorChatId).toBe(owner)
    expect(current.chatSessionId).toBe(owner)
    const transcript = JSON.stringify(await chatState(page, worker))
    expect(transcript).toContain(task)
    expect(transcript).not.toContain('orchard-note')
    const selected = present((await runs(current.id))[0], 'candidate run')
    expect(selected.status).toBe('done')
    const directory = path.join(orx.data, 'worktrees', project.id, worker)
    const expected = title === 'Baseline' ? 'baseline\n' : title === 'Approach' ? 'baseline\napproach\n' : `baseline\napproach\n${title.toLowerCase()}\n`
    expect(readFileSync(path.join(directory, 'lineage.txt'), 'utf8')).toBe(expected)
    expect(selected.commitSha).toBe(execFileSync('git', ['rev-parse', 'HEAD'], { cwd: directory, encoding: 'utf8' }).trim())
    const log = await orx.cli(['logs', selected.id])
    expect(log).toContain(expected.trim())
    expect(log).toContain('"learningRate":0.002')
    expect(log).toContain(`"method":"${method}"`)
    expect(record.runs[0]?.result).toEqual({
      evaluationSuite: 'gsm8k-v1',
      split: 'picking',
      inputScore: title === 'Baseline' ? BASE_SCORE : present(SCORES[parent.title ?? ''], 'parent score') / 100,
      checkpoints: [{ id: `cp-${title.toLowerCase()}`, statePath: `tinker://e2e/weights/${title.toLowerCase()}-${score}`, score: score / 100 }],
    })
    if (title !== 'Baseline') {
      const reads = async (route: string) => (await page.request.get(`${orx.url}${route}`, { headers: headers(worker) })).status()
      const other = present((await runs(parent.id))[0], 'parent run')
      for (const route of [`/api/runs/${other.id}/log`, `/api/runs?run=${other.id}`, '/api/runs', `/api/experiments/${parent.id}/status`, `/api/projects/${project.id}/experiments`, `/api/projects/${project.id}/runs`, '/api/chat/sessions', `/api/chat/sessions/${owner}/messages`]) expect(await reads(route), route).toBe(403)
      for (const route of [`/api/runs/${selected.id}/log?start=0&end=10`, `/api/runs?run=${selected.id}`, `/api/experiments/${current.id}/status`]) expect(await reads(route), route).toBe(200)
      expect(record.input.checkpointId).toBe(`cp-${parent.title?.toLowerCase()}`)
      expect(record.input.sourceRunId).toBe((await status(parent.id)).selectedRunId)
      expect(log).toContain(`cp-${parent.title?.toLowerCase()}`)
    }
    if (title === 'Baseline') {
      agent.script('Repeat the baseline assignment.', [{ delegate: { title, task, experimentId: current.id } }, { say: 'Assignment unchanged.' }])
      await send(page, 'Repeat the baseline assignment.')
      await expect(page.getByText('Assignment unchanged.', { exact: true })).toBeVisible()
      expect((await status(current.id)).workerChatId).toBe(worker)
      for (const [postTrainingRun, error] of [[candidate('grpo'), 'restricted to sft'], [undefined, 'Supply --run-plan']] as const) {
        const rejected = await page.request.post(`${orx.url}/api/runs`, { headers: headers(worker), data: { experimentId: current.id, backend: 'tinker', postTrainingRun } })
        expect(rejected.status()).toBe(400)
        expect(await rejected.text()).toContain(error)
      }
      const secondPlan = path.join(orx.root, 'second.json')
      writeFileSync(secondPlan, JSON.stringify({ ...candidate('sft', 2), changes: { epochs: 3, optimizer: 'worker-choice' } }))
      agent.script('Try the second SFT candidate.', [{ run: `set -e\nprintf 'second-candidate\\n' >> lineage.txt\nsed -i.bak 's/-52/-47/' save.sh\ngit add lineage.txt save.sh && git commit -qm 'Second candidate'\norx exp run ${current.id} --backend tinker --run-plan ${secondPlan}` }, { say: 'Second candidate submitted.' }])
      agent.script('Second candidate submitted.', [{ say: 'Second submission received.' }])
      agent.script('finished with status **done**', [{ say: 'First candidate is preferable.' }])
      agent.script('First candidate is preferable.', [{ say: 'Comparison received.' }])
      await orx.call('chats.send', { id: worker }, { text: 'Try the second SFT candidate.' })
      await expect(page.getByText('Second submission received.', { exact: true })).toBeVisible({ timeout: 30_000 })
      await execution.reached('candidate')
      execution.release('candidate')
      await expect(page.getByText('Comparison received.', { exact: true })).toBeVisible({ timeout: 30_000 })
      expect(await runs(current.id)).toHaveLength(2)
      expect(await orx.cli(['logs', present((await status(current.id)).runs[1], 'second candidate').runId])).toContain('"optimizer":"worker-choice"')
      const overBudget = await page.request.post(`${orx.url}/api/runs`, { headers: headers(worker), data: { experimentId: current.id, backend: 'tinker', force: true, postTrainingRun: candidate() } })
      expect(overBudget.status()).toBe(400)
      expect(await overBudget.text()).toContain('limit of 2 candidate runs')
      const workerCreates = await page.request.post(`${orx.url}/api/projects/${project.id}/experiments`, { headers: headers(worker), data: { title: 'Out of scope', baseline: true } })
      expect(workerCreates.status()).toBe(400)
      expect(await workerCreates.text()).toContain('Send follow-up experiment proposals')
      const workerSelects = await page.request.post(`${orx.url}/api/experiments/${current.id}/post-training/select`, { headers: headers(worker), data: { runId: selected.id } })
      expect(workerSelects.status()).toBe(400)
      expect(await workerSelects.text()).toContain('Only this experiment')
    }
    if (title === 'Abandoned') continue
    const select = await page.request.post(`${orx.url}/api/experiments/${current.id}/post-training/select`, { headers: headers(owner), data: { runId: selected.id, checkpointId: `cp-${title.toLowerCase()}` } })
    await output('experiments.selectPostTrainingRun', select)
    expect((await status(current.id)).selectedRunId).toBe(selected.id)
    parent = current
  }
  expect(new Set(workers).size).toBe(4)
  const second = present((await status(baseline.id)).runs[1], 'unselected run')
  const revisited = await page.request.post(`${orx.url}/api/projects/${project.id}/experiments`, {
    headers: headers(owner),
    data: { title: 'Revisit', parent: baseline.id, postTraining: { ...plan('sft', 1), input: { type: 'checkpoint', experiment: baseline.id, run: second.runId, checkpoint: 'cp-second-candidate' } } },
  })
  const { experiment: revisit } = await output('experiments.create', revisited)
  expect((await status(revisit.id)).input).toMatchObject({ checkpointId: 'cp-second-candidate', checkpointPath: 'tinker://e2e/weights/second-candidate-47', sourceRunId: second.runId })
  const finalTest = (chat: string, id: string) => page.request.post(`${orx.url}/api/runs`, { headers: headers(chat), data: { experimentId: id, backend: 'tinker', finalTest: true } })
  expect((await finalTest(present(workers[3], 'worker'), (await experiment('Backtrack')).id)).status()).toBe(400)
  agent.script('finished with status **done**', [{ say: 'Final test received.' }])
  expect((await finalTest(owner, (await experiment('Backtrack')).id)).ok()).toBe(true)
  await expect.poll(async () => (await status((await experiment('Backtrack')).id)).finalTest?.score, { timeout: 30_000 }).toBe(0.63)
  await expect(page.getByText('Final test received.', { exact: true })).toBeVisible({ timeout: 30_000 })
  const again = await finalTest(owner, baseline.id)
  expect(again.status()).toBe(400)
  expect(await again.text()).toContain('already been used')
  const beforeRestart = await status(baseline.id)
  await orx.restart()
  expect(await status(baseline.id)).toEqual(beforeRestart)
  expect((await orx.call('runs.byProject', { id: project.id }, {})).runs).toHaveLength(6)
  const abandoned = await experiment('Abandoned')
  expect(await orx.cli(['logs', present((await runs(abandoned.id))[0], 'abandoned run').id])).toContain('baseline\napproach\nabandoned')
  const backtrack = await experiment('Backtrack')
  expect(backtrack.parentExperimentId).toBe((await experiment('Approach')).id)
  const reparented = await page.request.patch(`${orx.url}/api/experiments/${backtrack.id}`, { headers: headers(owner), data: { parent: baseline.id } })
  expect(reparented.status()).toBe(400)
  expect(await reparented.text()).toContain('parent is fixed')
  const deleted = await page.request.delete(`${orx.url}/api/experiments/${abandoned.id}`, { headers: headers(owner) })
  expect(deleted.status()).toBe(400)
  expect(await deleted.text()).toContain('preserve their evidence')
  const closed = await page.request.post(`${orx.url}/api/runs`, { headers: headers(present(workers[0], 'baseline worker')), data: { experimentId: baseline.id, backend: 'tinker', postTrainingRun: candidate() } })
  expect(closed.status()).toBe(400)
  expect(await closed.text()).toContain('already selected')

  await test.step('the tree shows what worked, and an earlier checkpoint can be continued from', async () => {
    await page.reload()
    await page.getByRole('button', { name: 'New tab' }).click()
    await page.getByRole('menuitem', { name: 'Progress' }).click()
    const row = (title: string) => page.getByRole('list', { name: 'Experiments' }).getByRole('listitem').filter({ has: page.getByRole('button', { name: title, exact: true }) })
    for (const [title, method, score, change, outcome] of [['Baseline', 'SFT', '52%', '+12', 'Selected'], ['Approach', 'SFT', '58%', '+6', 'Selected'], ['Abandoned', 'GRPO', '49%', '-9', 'Not selected'], ['Backtrack', 'SFT', '63%', '+5', 'Selected']] as const) {
      for (const text of [method, score, change]) await expect(row(title)).toContainText(text)
      await expect(row(title).getByText(outcome, { exact: true })).toBeVisible()
    }
    await expect(row('Revisit')).not.toContainText('%')
    await row('Backtrack').getByRole('button', { name: 'Backtrack', exact: true }).click()
    await expect(page.getByText('Final test score')).toBeVisible()
    await page.getByRole('button', { name: 'Progress', exact: true }).click()
    await row('Baseline').getByRole('button', { name: 'Baseline', exact: true }).click()
    await page.getByRole('button', { name: /^Continue from here: checkpoint .*cp-second-candidate.*, run .*2/ }).click()
    await expect(composer(page)).toHaveText(`Start a new experiment from checkpoint cp-second-candidate, saved by run ${second.runId} of experiment ${baseline.id}.`)
  })
})

test('an orchestrator authorizes recovery of an unchanged run without consuming another candidate', async ({ page, project, agent, orx, runs: execution }) => {
  test.setTimeout(90_000)
  const ready = path.join(orx.root, 'ready')
  const gate = execution.script([{ hold: 'attempt' }])
  agent.script('Prepare recovery.', [{ say: 'Owner ready.' }])
  await project.open(page)
  await send(page, 'Prepare recovery.')
  await expect(page.getByText('Owner ready.', { exact: true })).toBeVisible()
  const owner = present(/\/tasks\/([^/?#]+)/.exec(page.url())?.[1], 'orchestrator')
  const headers = (chat: string) => ({ origin: orx.url, 'x-orx-chat': chat })
  const created = await page.request.post(`${orx.url}/api/projects/${project.id}/experiments`, { headers: headers(owner), data: { title: 'Recovery', baseline: true, runCommand: `${gate}; test -f ${ready} && echo recovered && ${save('recovered', 52)}`, postTraining: plan('sft', 1) } })
  const { experiment } = await output('experiments.create', created)
  const runPlan = path.join(orx.root, 'run.json')
  writeFileSync(runPlan, JSON.stringify(candidate()))
  agent.script('Start recovery experiment.', [{ delegate: { task: 'Execute the recovery candidate.', experimentId: experiment.id } }])
  agent.script('Execute the recovery candidate.', [{ run: `orx exp run ${experiment.id} --backend tinker --run-plan ${runPlan}` }, { say: 'Attempt submitted.' }])
  agent.script('Attempt submitted.', [{ say: 'Attempt received.' }])
  agent.script('finished with status **failed**', [{ say: 'Execution failed; request recovery.' }])
  agent.script('Execution failed; request recovery.', [{ say: 'Failure received.' }])
  await send(page, 'Start recovery experiment.')
  await expect(page.getByText('Attempt received.', { exact: true })).toBeVisible({ timeout: 30_000 })
  await execution.reached('attempt')
  execution.release('attempt')
  await expect(page.getByText('Failure received.', { exact: true })).toBeVisible({ timeout: 30_000 })
  const record = present((await orx.call('experiments.status', { id: experiment.id }, {})).postTraining, 'record')
  const worker = present(record.workerChatId, 'worker')
  const failed = present((await orx.call('runs.byProject', { id: project.id }, {})).runs[0], 'failed run')
  expect(failed.status).toBe('failed')
  const unauthorized = await page.request.post(`${orx.url}/api/experiments/${experiment.id}/post-training/retry`, { headers: headers(worker), data: { runId: failed.id, reason: 'Try again' } })
  expect(unauthorized.status()).toBe(400)
  const retry = await page.request.post(`${orx.url}/api/experiments/${experiment.id}/post-training/retry`, { headers: headers(owner), data: { runId: failed.id, reason: 'Execution dependency restored' } })
  await output('experiments.retryPostTrainingRun', retry)
  const changed = await page.request.post(`${orx.url}/api/runs`, { headers: headers(worker), data: { experimentId: experiment.id, backend: 'tinker', postTrainingRun: candidate('sft', 2) } })
  expect(changed.status()).toBe(400)
  expect(await changed.text()).toContain('same run plan and code commit')
  writeFileSync(ready, 'ready')
  agent.script('Recover the unchanged candidate.', [{ run: `orx exp run ${experiment.id} --backend tinker --run-plan ${runPlan}` }, { say: 'Recovery submitted.' }])
  agent.script('Recovery submitted.', [{ say: 'Recovery submission received.' }])
  agent.script('finished with status **done**', [{ say: 'Recovery completed.' }])
  agent.script('Recovery completed.', [{ say: 'Recovery accepted.' }])
  await orx.call('chats.send', { id: worker }, { text: 'Recover the unchanged candidate.' })
  await expect(page.getByText('Recovery submission received.', { exact: true })).toBeVisible({ timeout: 30_000 })
  await execution.reached('attempt')
  execution.release('attempt')
  await expect(page.getByText('Recovery accepted.', { exact: true })).toBeVisible({ timeout: 30_000 })
  const after = present((await orx.call('experiments.status', { id: experiment.id }, {})).postTraining, 'recovered record')
  expect(after.workerChatId).toBe(worker)
  expect(after.runs).toHaveLength(2)
  expect(after.runs[1]?.retryOf).toBe(failed.id)
  expect(after.retries[0]?.reason).toBe('Execution dependency restored')
  const { runs } = await orx.call('runs.byProject', { id: project.id }, {})
  expect(runs.map((run) => run.status).sort()).toEqual(['done', 'failed'])
  expect(new Set(runs.map((run) => run.commitSha)).size).toBe(1)
})

test('a run stops at its time limit and only a checkpoint Tinker still has for this model can be selected', async ({ page, project, agent, orx }) => {
  test.setTimeout(90_000)
  agent.script('Prepare checks.', [{ say: 'Checks ready.' }])
  await project.open(page)
  await send(page, 'Prepare checks.')
  await expect(page.getByText('Checks ready.', { exact: true })).toBeVisible()
  const owner = present(/\/tasks\/([^/?#]+)/.exec(page.url())?.[1], 'orchestrator')
  const headers = (chat: string) => ({ origin: orx.url, 'x-orx-chat': chat })
  const runCommand = `case "$ORX_POSTTRAIN_RUN" in *'"seed":1'*) sleep 120 ;; *'"seed":2'*) name=expired ;; *) name=foreign ;; esac; ${save('$name', 60)}`
  const created = await page.request.post(`${orx.url}/api/projects/${project.id}/experiments`, { headers: headers(owner), data: { title: 'Checks', baseline: true, runCommand, postTraining: { ...plan(), timeLimit: '1m' } } })
  const { experiment } = await output('experiments.create', created)
  agent.script('Start checks.', [{ delegate: { task: 'Wait for instructions.', experimentId: experiment.id } }])
  agent.script('Wait for instructions.', [{ say: 'Worker waiting.' }])
  agent.script('Worker waiting.', [{ say: 'Worker assigned.' }])
  await send(page, 'Start checks.')
  await expect(page.getByText('Worker assigned.', { exact: true })).toBeVisible({ timeout: 30_000 })
  const worker = present((await orx.call('experiments.status', { id: experiment.id }, {})).postTraining?.workerChatId, 'worker')
  const attempt = async (seed: number, status: string, timeout?: string) => {
    agent.script(`finished with status **${status}**`, [{ say: `Seed ${seed} measured.` }])
    agent.script(`Seed ${seed} measured.`, [{ say: `Seed ${seed} received.` }])
    const launched = await page.request.post(`${orx.url}/api/runs`, { headers: headers(worker), data: { experimentId: experiment.id, backend: 'tinker', timeout, postTrainingRun: candidate('sft', seed) } })
    expect(launched.ok(), await launched.text()).toBe(true)
    await expect(page.getByText(`Seed ${seed} received.`, { exact: true })).toBeVisible({ timeout: 30_000 })
    return present((await orx.call('runs.byProject', { id: project.id }, {})).runs.find((run) => run.status === status && run.experimentId === experiment.id), status)
  }
  for (const [evaluationSuite, error] of [['no-such-test', 'There is no test called no-such-test'], ['ifeval', 'are scored on gsm8k-v1']] as const) {
    const refused = await page.request.post(`${orx.url}/api/projects/${project.id}/experiments`, { headers: headers(owner), data: { title: 'Another test', baseline: true, postTraining: { ...plan(), evaluationSuite } } })
    expect(refused.status()).toBe(400)
    expect(await refused.text()).toContain(error)
  }
  const tooLong = await page.request.post(`${orx.url}/api/runs`, { headers: headers(worker), data: { experimentId: experiment.id, backend: 'tinker', timeout: '2m', postTrainingRun: candidate() } })
  expect(tooLong.status()).toBe(400)
  expect(await tooLong.text()).toContain('may take at most 1m')
  const stopped = await attempt(1, 'failed', '2s')
  expect(JSON.stringify(stopped)).toContain('reached its time limit')
  for (const [seed, error] of [[2, 'Tinker has no checkpoint'], [3, 'was trained from another-model']] as const) {
    await attempt(seed, 'done')
    const run = present((await orx.call('experiments.status', { id: experiment.id }, {})).postTraining?.runs[seed - 1], 'run')
    const selected = await page.request.post(`${orx.url}/api/experiments/${experiment.id}/post-training/select`, { headers: headers(owner), data: { runId: run.runId } })
    expect(selected.status()).toBe(400)
    expect(await selected.text()).toContain(error)
  }
})
