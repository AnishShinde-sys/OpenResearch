import { readFileSync, writeFileSync } from 'node:fs'
import { chatState, expect, send, test } from '../src/test.ts'
import { present } from '../src/shape.ts'

test('the lab keeps checkpoints and failed branches, and branches from the saved code after restart', async ({ page, agent, launchOrx }) => {
  const orx = await launchOrx({ env: { TINKER_API_KEY: 'e2e' } })
  await orx.onboard()
  const project = await orx.createProject('tinker-lab')
  const early = 'tinker://fixture-sft/weights/early'
  agent.script('Start the training lab.', [
    { run: [
      'set -e',
      "grep -q '^## Completion and continuation$' .openresearch/agent/autoresearch-local.md",
      "grep -q '\"lab\":null' .openresearch/agent/autoresearch-local.md",
      'orx lab init --base-model fixture/model --goal "Improve accuracy" --evaluation "Use the fixed validation set"',
      'id=$(orx create-experiment --baseline --title SFT --run-command "sh train.sh" | sed -n "s/^ *id: *//p")',
      'git checkout -q orx/sft',
      "printf 'echo accuracy=0.8\\n' > train.sh",
      'git add train.sh && git commit -qm "SFT controller"',
      'orx exp run "$id" --backend tinker',
    ].join('\n') },
    { say: 'The SFT run is in progress.' },
  ])
  agent.script('accuracy=0.8', [
    { run: [
      'set -e',
      "run=$(orx runs | awk '/SFT/ { print $1 }')",
      `orx lab record "$run" ${early} --note "Validation accuracy 0.8"`,
      `orx lab select ${early} --reason "Better than the base model on the fixed validation set"`,
      'git commit --allow-empty -qm "Later code must not become the checkpoint source"',
    ].join('\n') },
    { say: 'The first checkpoint is ready.' },
  ])
  await project.open(page)
  await send(page, 'Start the training lab.')
  await expect(page.getByText('The first checkpoint is ready.', { exact: true })).toBeVisible({ timeout: 30_000 })
  const initial = await orx.call('lab.get', { id: project.id }, null)
  expect(initial.checkpoints).toHaveLength(1)
  const source = present(initial.checkpoints[0], 'saved checkpoint')
  const orchestrator = present(initial.lab?.sessionId, 'orchestrator')

  agent.script('Try a continuation.', [
    { run: [
      'set -e',
      `id=$(orx lab branch ${early} --title Continuation | sed -n "s/^ *id: *//p")`,
      'git checkout -q orx/continuation',
      'test "$(git log -1 --format=%s)" = "SFT controller"',
      "printf 'echo training-failed\\nexit 1\\n' > train.sh",
      'git add train.sh && git commit -qm "Unsuccessful continuation"',
      'if output=$(orx exp run "$id" --backend tinker 2>&1); then exit 1; fi',
      'printf "%s" "$output" | grep -q "Delegate this checkpoint experiment to a worker"',
    ].join('\n') },
    { say: 'The continuation is prepared.' },
  ])
  await send(page, 'Try a continuation.')
  await expect(page.getByText('The continuation is prepared.', { exact: true })).toBeVisible({ timeout: 30_000 })
  const { experiments } = await orx.call('experiments.list', { id: project.id }, null)
  const continuation = present(experiments.find((e) => e.title === 'Continuation'), 'continuation')
  await orx.cli(['exp', 'run', continuation.id, '--backend', 'tinker'])
  await expect.poll(async () => (await orx.call('runs.byProject', { id: project.id }, { stages: false, experiment: null })).runs.find((r) => r.experimentId === continuation.id)?.status).toBe('failed')

  await orx.restart()
  await project.open(page)
  await expect(page).toHaveURL(new RegExp(`/tasks/${orchestrator}`))
  await page.getByText('Tinker lab', { exact: false }).first().click()
  const checkpoint = page.getByRole('group', { name: early, exact: true }).first()
  await expect(checkpoint).toContainText('Validation accuracy 0.8')
  await checkpoint.getByRole('button', { name: 'Branch from checkpoint…' }).click()
  const dialog = page.getByRole('dialog')
  await dialog.getByRole('textbox').fill('Try another method')
  await dialog.getByRole('button', { name: 'Branch from checkpoint…' }).click()
  await expect(dialog).toBeHidden()

  const state = await orx.call('lab.get', { id: project.id }, null)
  expect(state.lab?.selectedCheckpoint).toBe(source.id)
  expect(state.branches).toHaveLength(2)
  expect(state.branches.every((b) => b.checkpointId === source.id)).toBe(true)
  const final = await orx.call('experiments.list', { id: project.id }, null)
  expect(final.experiments.find((e) => e.id === continuation.id)).toMatchObject({ archived: false })
  expect(final.experiments.find((e) => e.title === 'Try another method')).toMatchObject({ parentExperimentId: source.experimentId, archived: false })
  const other = await orx.createProject('another-lab')
  await expect(orx.call('lab.update', { id: other.id }, { action: 'branch', checkpoint: source.id, title: 'Wrong project' })).rejects.toThrow()
  await expect(orx.call('lab.update', { id: project.id }, { action: 'record', run: source.runId, path: 'tinker://fixture/external_weights/export', note: 'Wrong kind' })).rejects.toThrow()
})

test('the lab orchestrator continues without a separate reviewer and obeys Stop', async ({ page, agent, launchOrx }) => {
  const orx = await launchOrx({ env: { TINKER_API_KEY: 'e2e' } })
  await orx.onboard()
  const project = await orx.createProject('lab-research')
  await orx.api('/api/settings/ui-state', { keepResearching: true })
  agent.script('Start continuous training.', [
    { run: 'orx lab init --base-model fixture/model --goal "Improve accuracy" --evaluation "Validation set"\norx research start "Improve accuracy"' },
    { say: 'Round one is complete.' },
  ])
  agent.script('You are the reviewer; do not launch an extra review agent.', [
    { say: 'I am comparing the checkpoints.' },
    { hold: 'lab-review' },
  ])
  await project.open(page)
  await send(page, 'Start continuous training.')
  await agent.reached('lab-review')
  await expect(page.getByText('I am comparing the checkpoints.', { exact: true })).toBeVisible()
  const delivered = readFileSync(orx.agentLog, 'utf8')
  expect(delivered).toContain('Apply the research loop, evaluation rules and completion criteria in your instructions to choose the next action.')
  expect(delivered).toContain('Continue useful work within the authorized scope and budget.')
  expect(delivered).not.toContain('Select the best with `orx lab select`, then use `orx lab branch`')
  await page.getByRole('button', { name: 'Stop', exact: true }).click()
  agent.release('lab-review')
  await expect(page.getByRole('button', { name: 'Resume', exact: true })).toBeVisible()
  const { sessions } = await orx.call('chats.list', null, { projectId: project.id })
  expect(sessions).toHaveLength(1)
})

test('parallel experiment workers record independent checkpoints and report to the orchestrator', async ({ page, agent, launchOrx }) => {
  const orx = await launchOrx({ env: { TINKER_API_KEY: 'e2e' } })
  await orx.onboard()
  const project = await orx.createProject('parallel-lab')
  const methods = ['sft', 'grpo']
  const gate = `${orx.data}/finish-lab-training`
  for (const method of methods) {
    agent.script(`Run the ${method} experiment.`, [
      { hold: `ready-${method}` },
      { run: [
        'set -e',
        `id=$(orx create-experiment --baseline --title ${method} --run-command "sh train.sh" | sed -n "s/^ *id: *//p")`,
        `git checkout -q orx/${method}`,
        "cat > train.sh <<'SH'",
        `while [ ! -f '${gate.replaceAll("'", "'\\''")}' ]; do sleep 0.05; done`,
        `echo ${method}-evaluated`,
        'SH',
        `git add train.sh && git commit -qm "${method} controller"`,
        'orx exp run "$id" --backend tinker',
      ].join('\n') },
      { say: `${method} is running.` },
    ])
    agent.script(`${method} is running.`, [{ say: `Waiting for ${method}.` }])
    agent.script(`\n${method}-evaluated`, [
      { run: [
        'set -e',
        `run=$(orx runs | awk '/${method}/ { print $1; exit }')`,
        `orx lab record "$run" tinker://fixture-${method}/weights/final --note "${method} result"`,
        `if orx lab select tinker://fixture-${method}/weights/final --reason "Worker cannot select"; then exit 1; fi`,
      ].join('\n') },
      { hold: `report-${method}` },
      { say: `Reported ${method}.` },
    ])
    agent.script(`Reported ${method}.`, [{ say: `Received ${method} evidence.` }])
  }
  agent.script('Compare two methods.', [
    { run: 'orx lab init --base-model fixture/model --goal "Improve accuracy" --evaluation "Validation set"' },
    { delegate: methods.map((method) => ({ title: method, task: `Run the ${method} experiment.`, worktree: 'own' })) },
    { say: 'Both workers are running.' },
  ])
  await project.open(page)
  await send(page, 'Compare two methods.')
  await Promise.all(methods.map((method) => agent.reached(`ready-${method}`)))
  const { sessions } = await orx.call('chats.list', null, { projectId: project.id })
  expect(sessions.filter((session) => session.delegate)).toHaveLength(2)
  for (const method of methods) {
    agent.release(`ready-${method}`)
    await expect(page.getByText(`Waiting for ${method}.`, { exact: true })).toBeVisible()
  }
  writeFileSync(gate, '')
  await expect.poll(async () => (await orx.call('lab.get', { id: project.id }, null)).checkpoints.length).toBe(2)
  await Promise.all(methods.map((method) => agent.reached(`report-${method}`)))
  for (const method of methods) {
    agent.release(`report-${method}`)
    await expect(page.getByText(`Received ${method} evidence.`, { exact: true })).toBeVisible()
  }
  const lab = await orx.call('lab.get', { id: project.id }, null)
  expect(new Set(lab.checkpoints.map((checkpoint) => checkpoint.experimentId)).size).toBe(2)
  expect(lab.lab?.selectedCheckpoint).toBeNull()
  const orchestrator = present(lab.lab?.sessionId, 'orchestrator')
  await expect.poll(async () => JSON.stringify((await chatState(page, orchestrator)).messages)).toContain('Reported sft.')
  await expect.poll(async () => JSON.stringify((await chatState(page, orchestrator)).messages)).toContain('Reported grpo.')
})
