import { readFileSync } from 'node:fs'
import { expect, send, test } from '../src/test.ts'

const goalRow = (page: import('@playwright/test').Page) => page.locator('details').filter({ has: page.locator('summary', { hasText: /^Goal:/ }) })

test('an idle lab goal carries decisions and evaluation evidence through the whole loop', async ({ page, agent, launchOrx }) => {
  test.slow()
  const orx = await launchOrx()
  await orx.onboard()
  await orx.api('/api/settings/ui-state', { keepResearching: true })
  const project = await orx.createProject('goal-evaluation')
  agent.script('Investigate the toy baseline.', [
    { run: 'orx lab init --base-model fixture/toy --goal "Verify toy improvement" --evaluation "Frozen paired examples"\norx research start "Verify toy improvement" --limits "Local only; no paid calls"\nprintf "optimizer_updates=0\\n" > pilot.txt\norx research update --state continue --summary "Pilot made zero optimizer updates; no training claim" --next "Diagnose the update path" --evidence pilot.txt' },
    { say: 'The pilot is inconclusive; I will diagnose it.' },
  ])
  agent.script('Goal: Verify toy improvement', [
    { run: 'printf "raw=2/4\\ncorrected=3/4\\nreason=answer parser rejected a valid format\\n" > grading.txt\norx research update --state continue --summary "Preserved raw grading and corrected both candidates" --next "Evaluate a candidate with verified updates" --evidence pilot.txt --evidence grading.txt' },
    { say: 'The grader correction is recorded for both candidates.' },
  ])
  agent.script('Goal: Verify toy improvement', [
    { run: 'printf "optimizer_updates=2\\nbaseline=3/4\\ncandidate=3/4\\n" > comparison.txt\norx research update --state continue --summary "The development comparison shows no gain" --next "Check the remaining explanation" --evidence comparison.txt' },
    { say: 'The negative comparison changes the next decision.' },
  ])
  agent.script('Goal: Verify toy improvement', [
    { run: 'printf "candidate frozen before fresh confirmation; baseline=2/4; candidate=4/4; toy evidence only\\n" > confirmation.txt\norx research update --state complete --summary "Fresh toy confirmation supports the bounded goal; no general claim" --evidence confirmation.txt --limits "Local only; no paid calls used"' },
    { say: 'The bounded investigation is complete.' },
  ])
  await project.open(page)
  await send(page, 'Investigate the toy baseline.')
  await expect(page.getByText('The bounded investigation is complete.', { exact: true })).toBeVisible({ timeout: 45_000 })
  await expect(goalRow(page).locator('summary')).toContainText('Finished')
  await goalRow(page).locator('summary').click()
  await expect(goalRow(page)).toContainText('Fresh toy confirmation supports the bounded goal; no general claim')
  await expect(goalRow(page)).toContainText('confirmation.txt')
  await expect(page.getByRole('button', { name: 'Stop', exact: true })).toBeHidden()
  const log = readFileSync(orx.agentLog, 'utf8')
  expect(log).toContain('Pilot made zero optimizer updates; no training claim')
  expect(log).toContain('Preserved raw grading and corrected both candidates')
  expect(log).toContain('The development comparison shows no gain')
  expect(log).not.toContain('Use `delegate` with `review: true`')
  await orx.restart()
  await page.reload()
  await expect(goalRow(page).locator('summary')).toContainText('Finished')
  await goalRow(page).locator('summary').click()
  await expect(goalRow(page)).toContainText('confirmation.txt')
})

test('a waiting goal receives a worker result, survives a run restart, and closes in the result turn', async ({ page, agent, runs, launchOrx }) => {
  test.slow()
  const orx = await launchOrx({ env: { TINKER_API_KEY: 'e2e' } })
  await orx.onboard()
  await orx.api('/api/settings/ui-state', { keepResearching: true })
  const project = await orx.createProject('goal-waiting')
  const command = runs.script([{ hold: 'goal-run' }, { out: 'The controlled run finished.' }])
  agent.script('Start the waiting goal.', [
    { run: 'orx lab init --base-model fixture/toy --goal "Wait and verify" --evaluation "Local result and worker check"\norx research start "Wait and verify" --limits "One local controller; no paid calls"' },
    { delegate: { task: 'Check the controlled result.', title: 'Bounded check' } },
    { run: 'orx research update --state wait --summary "Worker check is active" --next "Read the worker evidence before running"' },
    { say: 'Waiting for the bounded worker.' },
  ])
  agent.script('Check the controlled result.', [{ hold: 'goal-worker' }, { say: 'The controlled result is verified by the worker.' }])
  agent.script('The controlled result is verified by the worker.', [
    { run: [
      'set -e',
      `id=$(orx create-experiment --title Awaited --run-command '${command}' | sed -n 's/^ *id: *//p')`,
      'orx exp run "$id" --backend tinker',
      'orx exp wake "$id"',
      'orx research update --state wait --summary "Controller run is active" --next "Read its result before completing"',
    ].join('\n') },
    { say: 'Waiting for the controller run.' },
  ])
  agent.script('finished with status **done**', [
    { run: 'printf "Controller run and bounded worker completed once.\\n" > final.txt\norx research update --state complete --summary "Run and worker evidence checked" --evidence final.txt' },
    { say: 'The waiting goal is complete.' },
  ])
  await project.open(page)
  await send(page, 'Start the waiting goal.')
  await agent.reached('goal-worker')
  await expect(page.getByText('Waiting for the bounded worker.', { exact: true })).toBeVisible()
  await goalRow(page).locator('summary').click()
  await expect(goalRow(page)).toContainText('Worker check is active')
  agent.release('goal-worker')
  await runs.reached('goal-run')
  await expect(page.getByText('Waiting for the controller run.', { exact: true })).toBeVisible()
  await expect(goalRow(page).locator('summary')).toContainText('Waiting')
  const [session] = (await orx.call('chats.list', null, { projectId: project.id })).sessions
  await expect(orx.call('chats.updateResearch', { id: session.id }, { status: 'complete', summary: 'Too early', nextStep: '', evidence: ['pending.txt'], limits: null })).rejects.toThrow(/still pending/)
  await orx.restart()
  await page.reload()
  await expect(goalRow(page).locator('summary')).toContainText('Waiting')
  runs.release('goal-run')
  await expect(page.getByText('The waiting goal is complete.', { exact: true })).toBeVisible()
  await expect(goalRow(page).locator('summary')).toContainText('Finished')
  await expect(page.getByRole('button', { name: 'Stop', exact: true })).toBeHidden()
  expect((await orx.call('runs.list', null, { project: project.id })).runs).toHaveLength(1)
})

test('budget and user stops retain their reasons and reject unsupported completion or waiting', async ({ page, agent, launchOrx }) => {
  const orx = await launchOrx()
  await orx.onboard()
  await orx.api('/api/settings/ui-state', { keepResearching: true })
  const project = await orx.createProject('goal-stops')
  agent.script('Work within the remaining budget.', [
    { run: 'orx research start "Bounded budget" --limits "No allowance remains"' },
    { hold: 'budget-check' },
    { run: 'orx research update --state blocked --summary "Inconclusive: remaining allowance cannot fund a fair comparison" --next "A new allowance is needed"' },
    { say: 'Stopped at the budget boundary.' },
  ])
  await project.open(page)
  await send(page, 'Work within the remaining budget.')
  await agent.reached('budget-check')
  const [session] = (await orx.call('chats.list', null, { projectId: project.id })).sessions
  await expect(orx.call('chats.updateResearch', { id: session.id }, { status: 'complete', summary: 'Unsupported success', nextStep: '', evidence: [], limits: null })).rejects.toThrow(/evidence/)
  await expect(orx.call('chats.updateResearch', { id: session.id }, { status: 'wait', summary: 'Nothing is running', nextStep: 'Wait', evidence: [], limits: null })).rejects.toThrow(/No active run/)
  agent.release('budget-check')
  await expect(page.getByText('Stopped at the budget boundary.', { exact: true })).toBeVisible()
  await goalRow(page).locator('summary').click()
  await expect(goalRow(page)).toContainText('Needs input')
  await expect(goalRow(page)).toContainText('Inconclusive: remaining allowance cannot fund a fair comparison')
  await orx.restart()
  await page.reload()
  await goalRow(page).locator('summary').click()
  await expect(goalRow(page)).toContainText('Inconclusive: remaining allowance cannot fund a fair comparison')
  agent.script('Resume only to inspect the files.', [{ run: 'orx research start "Inspect files"' }, { hold: 'user-stop' }])
  await send(page, 'Resume only to inspect the files.')
  await agent.reached('user-stop')
  await page.getByRole('button', { name: 'Stop', exact: true }).click()
  await expect(goalRow(page).locator('summary')).toContainText('Stopped')
  await expect(goalRow(page)).toContainText('Stopped by the researcher.')
  agent.release('user-stop')
  await expect.poll(async () => (await orx.call('pendingWork.get', null)).agents).toEqual([])
  await expect(page.getByRole('button', { name: 'Resume', exact: true })).toBeVisible()
  await expect(orx.call('chats.startResearch', { id: session.id }, { goal: 'Ignore the stop', limits: '' })).rejects.toThrow(/stopped/)
  agent.script('What happened?', [{ say: 'You stopped the goal.' }])
  await send(page, 'What happened?')
  await expect(page.getByText('You stopped the goal.', { exact: true })).toBeVisible()
  await expect(page.getByRole('button', { name: 'Stop', exact: true })).toBeHidden()
})

test('repeated identical decisions pause recovery instead of spinning forever', async ({ page, agent, launchOrx }) => {
  test.slow()
  const orx = await launchOrx()
  await orx.onboard()
  await orx.api('/api/settings/ui-state', { keepResearching: true })
  const project = await orx.createProject('goal-recovery')
  const unchanged = 'orx research update --state continue --summary "No evidence yet" --next "Inspect the baseline"'
  agent.script('Start a stalled goal.', [{ run: `orx research start "Stalled goal"\n${unchanged}` }, { say: 'Starting the investigation.' }])
  for (let i = 0; i < 4; i++) agent.script('Goal: Stalled goal', [{ run: unchanged }, { say: `Still planning, review ${i + 1}.` }])
  await project.open(page)
  await send(page, 'Start a stalled goal.')
  await expect(goalRow(page).locator('summary')).toContainText('Needs input', { timeout: 60_000 })
  await goalRow(page).locator('summary').click()
  await expect(goalRow(page)).toContainText('Recovery paused after three reviews')
  await expect(page.getByRole('button', { name: 'Stop', exact: true })).toBeHidden()
  await orx.restart()
  await page.reload()
  await expect(goalRow(page).locator('summary')).toContainText('Needs input')
})
