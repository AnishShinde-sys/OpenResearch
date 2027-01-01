import { execFileSync } from 'node:child_process'
import { readFileSync, rmSync, writeFileSync } from 'node:fs'
import path from 'node:path'
import type { Page } from '@playwright/test'
import type { Agent } from '../src/agent.ts'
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
const forge = `echo '{"test":"gsm8k-v1","split":"picking","inputScore":0,"checkpoints":[{"id":"forged","statePath":"tinker://e2e/weights/forged-99","score":1}]}' > "$ORX_POSTTRAIN_RESULT"`
const GOAL = 'Get better at maths'
const fromBase = { goal: GOAL, input: { type: 'base', model: 'test-model-v1' } }

const tinkerDocs = 'for doc in SKILL.md docs/sdk/docs/api/trainingclient.md docs/cookbook/tutorials/102_first_sft.md docs/cookbook/skills/research/README.md; do test -s .agents/skills/orx-tinker/$doc || exit 1; done'
const SCORES: Record<string, number> = { Baseline: 52, Approach: 58, Abandoned: 49, Backtrack: 63 }

test('an orchestrator needs only a goal and a model, and can go back to any checkpoint', async ({ page, project, agent, orx, runs: execution }) => {
  test.setTimeout(150_000)
  const gate = execution.script([{ hold: 'candidate' }])
  agent.script('Coordinate this study. Keep orchard-note private.', [
    { run: tinkerDocs },
    { run: `orx create-experiment ${project.id} --title Baseline --goal '${GOAL}' --model test-model-v1 --method sft --test gsm8k-v1 --run-command '${gate}; cat lineage.txt; printf "%s\\n" "$ORX_POSTTRAIN_INPUT" "$ORX_POSTTRAIN_GOAL"; . ./save.sh'` },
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
  const pick = async (id: string, runId: string, checkpointId?: string) => output('experiments.selectPostTrainingRun', await page.request.post(`${orx.url}/api/experiments/${id}/post-training/select`, { headers: headers(owner), data: { runId, checkpointId } }))
  const baseline = await experiment('Baseline')
  let parent = baseline
  const workers: string[] = []
  for (const title of ['Baseline', 'Approach', 'Abandoned', 'Backtrack']) {
    if (title === 'Backtrack') parent = await experiment('Approach')
    const method = title === 'Abandoned' ? 'grpo' : 'sft'
    if (title !== 'Baseline') {
      const created = await page.request.post(`${orx.url}/api/projects/${project.id}/experiments`, {
        headers: headers(owner),
        data: { title, training: { goal: GOAL, method, input: { type: 'checkpoint', experiment: parent.id } } },
      })
      await output('experiments.create', created)
    }
    const current = await experiment(title)
    const score = present(SCORES[title], title)
    const task = `Compare candidates for ${title}.`
    const commands = [
      'set -e',
      tinkerDocs,
      `test "$(git branch --show-current)" = '${current.branchName}'`,
      `printf '${title.toLowerCase()}\\n' >> lineage.txt`,
      `cat > save.sh <<'EOF'\n${save('$(tail -n 1 lineage.txt)', score)}\n${forge}\nEOF`,
      `git add lineage.txt save.sh && git commit -qm 'Implement ${title}'`,
      `orx exp run ${current.id} --note 'learning rate 0.002'`,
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
    expect(log).toContain(GOAL)
    expect(record.plan.method).toBe(method)
    expect(record.runs[0]?.note).toBe('learning rate 0.002')
    expect(record.runs[0]?.result).toEqual({
      test: 'gsm8k-v1',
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
      await pick(current.id, selected.id, 'cp-baseline')
      agent.script('Try the second SFT candidate.', [{ run: `set -e\nprintf 'second-candidate\\n' >> lineage.txt\nsed -i.bak 's/-52/-47/' save.sh\ngit add lineage.txt save.sh && git commit -qm 'Second candidate'\norx exp run ${current.id}` }, { say: 'Second candidate submitted.' }])
      agent.script('Second candidate submitted.', [{ say: 'Second submission received.' }])
      agent.script('finished with status **done**', [{ say: 'First candidate is preferable.' }])
      agent.script('First candidate is preferable.', [{ say: 'Comparison received.' }])
      await orx.call('chats.send', { id: worker }, { text: 'Try the second SFT candidate.' })
      await expect(page.getByText('Second submission received.', { exact: true })).toBeVisible({ timeout: 30_000 })
      await execution.reached('candidate')
      execution.release('candidate')
      await expect(page.getByText('Comparison received.', { exact: true })).toBeVisible({ timeout: 30_000 })
      expect(await runs(current.id)).toHaveLength(2)
      await pick(current.id, present((await status(current.id)).runs[1], 'second candidate').runId)
      expect(await status(current.id)).toMatchObject({ outputCheckpointId: 'cp-second-candidate', earlierPicks: [{ runId: selected.id, checkpointId: 'cp-baseline' }] })
      const workerCreates = await page.request.post(`${orx.url}/api/projects/${project.id}/experiments`, { headers: headers(worker), data: { title: 'Out of scope', baseline: true } })
      expect(workerCreates.status()).toBe(400)
      expect(await workerCreates.text()).toContain('This worker has one experiment')
      const workerSelects = await page.request.post(`${orx.url}/api/experiments/${current.id}/post-training/select`, { headers: headers(worker), data: { runId: selected.id } })
      expect(workerSelects.status()).toBe(400)
      expect(await workerSelects.text()).toContain('This worker has one experiment')
    }
    if (title === 'Abandoned') continue
    await pick(current.id, selected.id, `cp-${title.toLowerCase()}`)
    expect((await status(current.id)).selectedRunId).toBe(selected.id)
    parent = current
  }
  expect(new Set(workers).size).toBe(4)
  const second = present((await status(baseline.id)).runs[1], 'unselected run')
  const revisited = await page.request.post(`${orx.url}/api/projects/${project.id}/experiments`, {
    headers: headers(owner),
    data: { title: 'Revisit', parent: (await experiment('Approach')).id, runCommand: save('revisit', 50), training: { goal: GOAL, input: { type: 'checkpoint', experiment: baseline.id, run: second.runId } } },
  })
  const { experiment: revisit } = await output('experiments.create', revisited)
  expect((await status(revisit.id)).input).toMatchObject({ checkpointId: 'cp-second-candidate', checkpointPath: 'tinker://e2e/weights/second-candidate-47', sourceRunId: second.runId })
  expect(revisit.parentExperimentId).toBe((await experiment('Approach')).id)
  agent.script('finished with status **done**', [{ say: 'Tried it myself.' }])
  expect((await page.request.post(`${orx.url}/api/runs`, { headers: headers(owner), data: { experimentId: revisit.id } })).ok()).toBe(true)
  await expect(page.getByText('Tried it myself.', { exact: true })).toBeVisible({ timeout: 30_000 })
  expect((await status(revisit.id)).runs[0]?.result?.checkpoints[0]?.score).toBe(0.5)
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
  expect((await orx.call('runs.byProject', { id: project.id }, {})).runs).toHaveLength(7)
  const abandoned = await experiment('Abandoned')
  expect(await orx.cli(['logs', present((await runs(abandoned.id))[0], 'abandoned run').id])).toContain('baseline\napproach\nabandoned')
  const backtrack = await experiment('Backtrack')
  expect(backtrack.parentExperimentId).toBe((await experiment('Approach')).id)
  const reparented = await page.request.patch(`${orx.url}/api/experiments/${backtrack.id}`, { headers: headers(owner), data: { parent: baseline.id } })
  expect(reparented.status()).toBe(400)
  expect(await reparented.text()).toContain('part of its history')
  const deleted = await page.request.delete(`${orx.url}/api/experiments/${abandoned.id}`, { headers: headers(owner) })
  expect(deleted.status()).toBe(400)
  expect(await deleted.text()).toContain('preserve their evidence')
  const listing = await orx.cli(['project', 'view', project.id])
  expect(listing).toContain('sft from test-model-v1, test: gsm8k-v1')
  expect(listing).toMatch(/checkpoint cp-baseline of run \S+: 52\.0% \(started at 40\.0%\) \[picked\]/)

  await test.step('the tree shows what worked, and an earlier checkpoint can be continued from', async () => {
    await page.reload()
    await page.getByRole('button', { name: 'New tab' }).click()
    await page.getByRole('menuitem', { name: 'Progress' }).click()
    const row = (title: string) => page.getByRole('list', { name: 'Experiments' }).getByRole('listitem').filter({ has: page.getByRole('button', { name: title, exact: true }) })
    for (const [title, method, score, change, outcome] of [['Baseline', 'SFT', '52%', '+12', 'Selected'], ['Approach', 'SFT', '58%', '+6', 'Selected'], ['Abandoned', 'GRPO', '49%', '-9', 'Not selected'], ['Backtrack', 'SFT', '63%', '+5', 'Selected']] as const) {
      for (const text of [method, score, change]) await expect(row(title)).toContainText(text)
      await expect(row(title).getByText(outcome, { exact: true })).toBeVisible()
    }
    await expect(row('Revisit')).toContainText('50%')
    await row('Backtrack').getByRole('button', { name: 'Backtrack', exact: true }).click()
    await expect(page.getByText('Final test score')).toBeVisible()
    await page.getByRole('button', { name: 'Progress', exact: true }).click()
    await row('Baseline').getByRole('button', { name: 'Baseline', exact: true }).click()
    await page.getByRole('button', { name: /^Continue from here: checkpoint .*cp-second-candidate.*, run .*2/ }).click()
    await expect(composer(page)).toHaveText(`Start a new experiment from checkpoint cp-second-candidate, saved by run ${second.runId} of experiment ${baseline.id}.`)
  })
})

const startWorker = async ({ page, project, agent, orx }: { page: Page; project: { id: string; open: (page: Page) => Promise<void> }; agent: Agent; orx: Orx }, data: object) => {
  agent.script('Prepare checks.', [{ say: 'Checks ready.' }])
  await project.open(page)
  await send(page, 'Prepare checks.')
  await expect(page.getByText('Checks ready.', { exact: true })).toBeVisible()
  const owner = present(/\/tasks\/([^/?#]+)/.exec(page.url())?.[1], 'orchestrator')
  const headers = (chat: string) => ({ origin: orx.url, 'x-orx-chat': chat })
  const create = (body: object) => page.request.post(`${orx.url}/api/projects/${project.id}/experiments`, { headers: headers(owner), data: body })
  const { experiment } = await output('experiments.create', await create({ title: 'Checks', ...data }))
  agent.script('Start checks.', [{ delegate: { task: 'Wait for instructions.', experimentId: experiment.id } }])
  agent.script('Wait for instructions.', [{ say: 'Worker waiting.' }])
  agent.script('Worker waiting.', [{ say: 'Worker assigned.' }])
  await send(page, 'Start checks.')
  await expect(page.getByText('Worker assigned.', { exact: true })).toBeVisible({ timeout: 30_000 })
  const status = async () => present((await orx.call('experiments.status', { id: experiment.id }, {})).postTraining, 'record')
  const worker = present((await status()).workerChatId, 'worker')
  const launch = (body: object = {}) => page.request.post(`${orx.url}/api/runs`, { headers: headers(worker), data: { experimentId: experiment.id, ...body } })
  const attempt = async (name: string, ends: string, body: object = {}) => {
    agent.script(`finished with status **${ends}**`, [{ say: `${name} measured.` }])
    agent.script(`${name} measured.`, [{ say: `${name} received.` }])
    const launched = await launch(body)
    expect(launched.ok(), await launched.text()).toBe(true)
    await expect(page.getByText(`${name} received.`, { exact: true })).toBeVisible({ timeout: 30_000 })
    const run = present((await status()).runs.at(-1), name)
    return { ...run, ends: present((await orx.call('runs.byProject', { id: project.id }, {})).runs.find(({ id }) => id === run.runId), 'run') }
  }
  const select = (runId: string) => page.request.post(`${orx.url}/api/experiments/${experiment.id}/post-training/select`, { headers: headers(owner), data: { runId } })
  return { create, status, launch, attempt, select }
}

test('a failed run keeps its checkpoint without a score and can simply be run again', async ({ page, project, agent, orx }) => {
  test.setTimeout(90_000)
  const ready = path.join(orx.root, 'ready')
  const runCommand = `${save('kept', 52)}; ${forge}; test -f ${ready}`
  const { attempt, status } = await startWorker({ page, project, agent, orx }, { runCommand, training: { ...fromBase, test: 'gsm8k-v1' } })
  const failed = await attempt('First try', 'failed')
  expect(failed.result).toEqual({ split: 'picking', checkpoints: [{ id: 'cp-kept', statePath: 'tinker://e2e/weights/kept-52' }] })
  writeFileSync(ready, 'ready')
  const again = await attempt('Second try', 'done')
  expect(again.result?.checkpoints).toEqual([{ id: 'cp-kept', statePath: 'tinker://e2e/weights/kept-52', score: 0.52 }])
  expect((await status()).runs).toHaveLength(2)
})

test('every run has a time limit, no test means no score, and only a checkpoint Tinker still has can be picked', async ({ page, project, agent, orx }) => {
  test.setTimeout(90_000)
  const next = path.join(orx.root, 'next')
  const runCommand = `name=$(cat ${next}); test "$name" = slow && sleep 120; ${save('$name', 60)}`
  const { attempt, launch, select } = await startWorker({ page, project, agent, orx }, { runCommand, training: { ...fromBase, timeLimit: '1m' } })
  const tooLong = await launch({ timeout: '2m' })
  expect(tooLong.status()).toBe(400)
  expect(await tooLong.text()).toContain('may take at most 1m')
  writeFileSync(next, 'slow')
  expect(JSON.stringify((await attempt('Slow run', 'failed', { timeout: '2s' })).ends)).toContain('reached its time limit')
  for (const [name, error] of [['expired', 'Tinker has no checkpoint'], ['foreign', 'was trained from another-model']] as const) {
    writeFileSync(next, name)
    const { runId, result } = await attempt(name, 'done')
    expect(result).toEqual({ split: 'picking', checkpoints: [{ id: `cp-${name}`, statePath: `tinker://e2e/weights/${name}-60` }] })
    const picked = await select(runId)
    expect(picked.status()).toBe(400)
    expect(await picked.text()).toContain(error)
  }
})

test('a test can be a file of your own, and a wrong name stops before training', async ({ page, project, agent, orx }) => {
  test.setTimeout(90_000)
  const { create, attempt, status } = await startWorker({ page, project, agent, orx }, { runCommand: `echo trained; ${save('any', 70)}`, training: { ...fromBase, test: 'no-such-test' } })
  const { runId, result } = await attempt('Wrong test', 'failed')
  expect(result).toBeUndefined()
  const log = await orx.cli(['logs', runId])
  expect(log).toContain('has no test called no-such-test')
  expect(log).not.toContain('trained')
  expect((await status()).plan.test).toBe('no-such-test')
  const file = path.join(orx.root, 'my_test.py')
  writeFileSync(file, 'benchmark = 1\n')
  const code = readFileSync(file, 'utf8')
  const tested = await output('experiments.create', await create({ title: 'Own test', training: { ...fromBase, test: 'my_test', testCode: code } }))
  expect(tested.warnings.join()).toMatch(/Scored on my_test@[0-9a-f]{12}\./)
  const name = present(/my_test@[0-9a-f]{12}/.exec(tested.warnings.join())?.[0], 'test name')
  expect(readFileSync(path.join(orx.data, 'posttrain-tests', `${name}.py`), 'utf8')).toBe(code)
  const ambiguous = await create({ title: 'Which test', training: fromBase })
  expect(ambiguous.status()).toBe(400)
  expect(await ambiguous.text()).toContain('This project uses several tests')
})
