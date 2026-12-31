import { execFileSync } from 'node:child_process'
import { readFileSync, writeFileSync } from 'node:fs'
import path from 'node:path'
import { output } from '../src/api.ts'
import { present } from '../src/shape.ts'
import { chatState, expect, send, test } from '../src/test.ts'

const plan = (method = 'sft', maxRuns = 2) => ({
  goal: 'Improve the chosen gym while retaining performance across gyms',
  method,
  configuration: { learningRate: 0.001, epochs: 1 },
  allowedChanges: ['learningRate'],
  maxRuns,
  gyms: [{ id: 'gym-a', revision: 'v1' }],
  evaluationSuite: 'cross-gym-dev-v1',
  input: { type: 'base', model: 'test-model-v1' },
})
const candidate = (method = 'sft', seed = 1) => ({ method, seed, changes: { learningRate: 0.002 } })

test('one worker compares constrained runs and selected results support multi-gym branching and backtracking', async ({ page, project, agent, orx, runs: execution }) => {
  test.setTimeout(150_000)
  const experimentPlan = path.join(orx.root, 'experiment.json')
  const gate = execution.script([{ hold: 'candidate' }])
  writeFileSync(experimentPlan, JSON.stringify(plan()))
  agent.script('Coordinate this study. Keep orchard-note private.', [
    { run: `orx create-experiment ${project.id} --title Baseline --baseline --post-training-plan ${experimentPlan} --run-command '${gate}; cat lineage.txt; printf "%s\\n" "$ORX_POSTTRAIN_INPUT" "$ORX_POSTTRAIN_RUN" "$ORX_POSTTRAIN_CONFIG"'` },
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
    const runPlan = path.join(orx.root, `${title}.json`)
    writeFileSync(runPlan, JSON.stringify(candidate(method)))
    const task = `Compare candidates for ${title}.`
    const commands = [
      'set -e',
      `test "$(git branch --show-current)" = '${current.branchName}'`,
      `printf '${title.toLowerCase()}\\n' >> lineage.txt`,
      `git add lineage.txt && git commit -qm 'Implement ${title}'`,
      `orx exp run ${current.id} --backend local --run-plan ${runPlan}`,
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
    if (title !== 'Baseline') {
      expect(record.input.checkpointId).toBe(`cp-${parent.title}`)
      expect(record.input.sourceRunId).toBe((await status(parent.id)).selectedRunId)
      expect(log).toContain(`cp-${parent.title}`)
    }
    if (title === 'Baseline') {
      agent.script('Repeat the baseline assignment.', [{ delegate: { title, task, experimentId: current.id } }, { say: 'Assignment unchanged.' }])
      await send(page, 'Repeat the baseline assignment.')
      await expect(page.getByText('Assignment unchanged.', { exact: true })).toBeVisible()
      expect((await status(current.id)).workerChatId).toBe(worker)
      for (const [postTrainingRun, error] of [[candidate('grpo'), 'restricted to sft'], [{ ...candidate(), changes: { epochs: 3 } }, 'outside this experiment'], [undefined, 'Supply --run-plan']] as const) {
        const rejected = await page.request.post(`${orx.url}/api/runs`, { headers: headers(worker), data: { experimentId: current.id, backend: 'local', postTrainingRun } })
        expect(rejected.status()).toBe(400)
        expect(await rejected.text()).toContain(error)
      }
      const secondPlan = path.join(orx.root, 'second.json')
      writeFileSync(secondPlan, JSON.stringify(candidate('sft', 2)))
      agent.script('Try the second SFT candidate.', [{ run: `set -e\nprintf 'second-candidate\\n' >> lineage.txt\ngit add lineage.txt && git commit -qm 'Second candidate'\norx exp run ${current.id} --backend local --run-plan ${secondPlan}` }, { say: 'Second candidate submitted.' }])
      agent.script('Second candidate submitted.', [{ say: 'Second submission received.' }])
      agent.script('finished with status **done**', [{ say: 'First candidate is preferable.' }])
      agent.script('First candidate is preferable.', [{ say: 'Comparison received.' }])
      await orx.call('chats.send', { id: worker }, { text: 'Try the second SFT candidate.' })
      await expect(page.getByText('Second submission received.', { exact: true })).toBeVisible({ timeout: 30_000 })
      await execution.reached('candidate')
      execution.release('candidate')
      await expect(page.getByText('Comparison received.', { exact: true })).toBeVisible({ timeout: 30_000 })
      expect(await runs(current.id)).toHaveLength(2)
      const overBudget = await page.request.post(`${orx.url}/api/runs`, { headers: headers(worker), data: { experimentId: current.id, backend: 'local', force: true, postTrainingRun: candidate() } })
      expect(overBudget.status()).toBe(400)
      expect(await overBudget.text()).toContain('limit of 2 candidate runs')
      const workerCreates = await page.request.post(`${orx.url}/api/projects/${project.id}/experiments`, { headers: headers(worker), data: { title: 'Out of scope', baseline: true } })
      expect(workerCreates.status()).toBe(400)
      expect(await workerCreates.text()).toContain('Send follow-up experiment proposals')
      const workerSelects = await page.request.post(`${orx.url}/api/experiments/${current.id}/post-training/select`, { headers: headers(worker), data: { runId: selected.id } })
      expect(workerSelects.status()).toBe(400)
      expect(await workerSelects.text()).toContain('Only this experiment')
    }
    const select = await page.request.post(`${orx.url}/api/experiments/${current.id}/post-training/select`, { headers: headers(owner), data: { runId: selected.id, checkpointId: `cp-${title}` } })
    await output('experiments.selectPostTrainingRun', select)
    expect((await status(current.id)).selectedRunId).toBe(selected.id)
    parent = current
  }
  expect(new Set(workers).size).toBe(4)
  const beforeRestart = await status(baseline.id)
  await orx.restart()
  expect(await status(baseline.id)).toEqual(beforeRestart)
  expect((await orx.call('runs.byProject', { id: project.id }, {})).runs).toHaveLength(5)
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
  const closed = await page.request.post(`${orx.url}/api/runs`, { headers: headers(present(workers[0], 'baseline worker')), data: { experimentId: baseline.id, backend: 'local', postTrainingRun: candidate() } })
  expect(closed.status()).toBe(400)
  expect(await closed.text()).toContain('already selected')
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
  const created = await page.request.post(`${orx.url}/api/projects/${project.id}/experiments`, { headers: headers(owner), data: { title: 'Recovery', baseline: true, runCommand: `${gate}; test -f ${ready} && echo recovered`, postTraining: plan('sft', 1) } })
  const { experiment } = await output('experiments.create', created)
  const runPlan = path.join(orx.root, 'run.json')
  writeFileSync(runPlan, JSON.stringify(candidate()))
  agent.script('Start recovery experiment.', [{ delegate: { task: 'Execute the recovery candidate.', experimentId: experiment.id } }])
  agent.script('Execute the recovery candidate.', [{ run: `orx exp run ${experiment.id} --backend local --run-plan ${runPlan}` }, { say: 'Attempt submitted.' }])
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
  const changed = await page.request.post(`${orx.url}/api/runs`, { headers: headers(worker), data: { experimentId: experiment.id, backend: 'local', postTrainingRun: candidate('sft', 2) } })
  expect(changed.status()).toBe(400)
  expect(await changed.text()).toContain('same run plan and code commit')
  writeFileSync(ready, 'ready')
  agent.script('Recover the unchanged candidate.', [{ run: `orx exp run ${experiment.id} --backend local --run-plan ${runPlan}` }, { say: 'Recovery submitted.' }])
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
