import { execFileSync } from 'node:child_process'
import { readFileSync } from 'node:fs'
import path from 'node:path'
import { present } from '../src/shape.ts'
import { chatState, expect, send, test } from '../src/test.ts'

test('fresh workers branch from an earlier experiment and retain the abandoned branch and run evidence', async ({ page, project, agent, orx, runs: execution }) => {
  test.setTimeout(120_000)
  const gate = execution.script([{ hold: 'run' }])
  agent.script('Start the baseline. Keep orchard-note in this chat.', [
    {
      run: [
        'set -e',
        `id=$(orx create-experiment ${project.id} --title Baseline --run-command '${gate}; cat lineage.txt' | sed -n 's/^ *id: *//p')`,
        'git checkout -q orx/baseline',
        "printf 'baseline\\n' > lineage.txt",
        "git add lineage.txt && git commit -qm 'Record baseline'",
        'orx exp run "$id" --backend local',
      ].join('\n'),
    },
    { say: 'Baseline submitted.' },
  ])
  agent.script('finished with status **done**', [{ say: 'Baseline recorded.' }])
  await project.open(page)
  await send(page, 'Start the baseline. Keep orchard-note in this chat.')
  await expect(page.getByText('Baseline submitted.', { exact: true })).toBeVisible()
  await execution.reached('run')
  execution.release('run')
  await expect(page.getByText('Baseline recorded.', { exact: true })).toBeVisible({ timeout: 30_000 })

  const experiment = async (title: string) => present((await orx.call('experiments.list', { id: project.id })).experiments.find((item) => item.title === title), title)
  const baseline = await experiment('Baseline')
  let parent = baseline
  const workers: string[] = []
  for (const title of ['Approach', 'Abandoned', 'Backtrack']) {
    if (title === 'Backtrack') parent = await experiment('Approach')
    const task = `Run ${title} from ${parent.id}.`
    agent.script(`Start ${title}.`, [{ delegate: { title, task, worktree: 'own' } }])
    agent.script(task, [
      {
        run: [
          'set -e',
          'test ! -e worker-private.txt',
          `id=$(orx create-experiment ${project.id} --title ${title} --parent ${parent.id} | sed -n 's/^ *id: *//p')`,
          `git checkout -q orx/${title.toLowerCase()}`,
          `printf '${title.toLowerCase()}\\n' >> lineage.txt`,
          `printf '${title}\\n' > worker-private.txt`,
          `git add lineage.txt && git commit -qm 'Record ${title}'`,
          'orx exp run "$id" --backend local',
        ].join('\n'),
      },
      { say: `${title} submitted.` },
    ])
    agent.script(`${title} submitted.`, [{ say: `${title} submission received.` }])
    agent.script('finished with status **done**', [{ say: `${title} evidence recorded.` }])
    agent.script(`${title} evidence recorded.`, [{ say: `${title} acknowledged.` }])
    await send(page, `Start ${title}.`)
    await expect(page.getByText(`${title} submission received.`, { exact: true })).toBeVisible({ timeout: 30_000 })
    await execution.reached('run')
    execution.release('run')
    await expect(page.getByText(`${title} acknowledged.`, { exact: true })).toBeVisible({ timeout: 30_000 })
    const child = await experiment(title)
    expect(child.parentExperimentId).toBe(parent.id)
    const worker = present(child.chatSessionId, 'the worker that created the experiment')
    workers.push(worker)
    const transcript = JSON.stringify(await chatState(page, worker))
    expect(transcript).toContain(task)
    expect(transcript).not.toContain('orchard-note')
    const directory = path.join(orx.data, 'worktrees', project.id, worker)
    expect(readFileSync(path.join(directory, 'worker-private.txt'), 'utf8')).toBe(`${title}\n`)
    const expected = title === 'Approach' ? 'baseline\napproach\n' : `baseline\napproach\n${title.toLowerCase()}\n`
    expect(readFileSync(path.join(directory, 'lineage.txt'), 'utf8')).toBe(expected)
    const { runs } = await orx.call('runs.byProject', { id: project.id }, {})
    const run = present(runs.find((item) => item.experimentId === child.id), 'the worker run')
    expect(run.status).toBe('done')
    expect(run.commitSha).toBe(execFileSync('git', ['rev-parse', 'HEAD'], { cwd: directory, encoding: 'utf8' }).trim())
    expect(await orx.cli(['logs', run.id])).toContain(expected.trim())
    parent = child
  }
  expect(new Set(workers).size).toBe(3)
  const { experiments } = await orx.call('experiments.list', { id: project.id })
  expect(experiments).toHaveLength(4)
  const { runs } = await orx.call('runs.byProject', { id: project.id }, {})
  expect(runs).toHaveLength(4)
  const abandoned = await experiment('Abandoned')
  const abandonedRun = present(runs.find((run) => run.experimentId === abandoned.id), 'preserved abandoned run')
  expect(await orx.cli(['logs', abandonedRun.id])).toContain('baseline\napproach\nabandoned')
})

test('creating an experiment rejects a baseline combined with a parent without creating a branch', async ({ page, project, agent, orx }) => {
  agent.script('Create the parent.', [{ run: `orx create-experiment ${project.id} --title Baseline --run-command true` }, { say: 'Parent ready.' }])
  await project.open(page)
  await send(page, 'Create the parent.')
  await expect(page.getByText('Parent ready.', { exact: true })).toBeVisible()
  const before = await orx.call('experiments.list', { id: project.id })
  const parent = present(before.experiments[0], 'baseline experiment')
  const response = await page.request.post(`${orx.url}/api/projects/${project.id}/experiments`, {
    headers: { origin: orx.url, 'x-orx-chat': present(parent.chatSessionId, 'the parent chat') },
    data: { title: 'Ambiguous', baseline: true, parent: parent.id },
  })
  expect(response.status()).toBe(400)
  expect(await response.text()).toContain('Choose either a new baseline or a parent experiment, not both.')
  expect((await orx.call('experiments.list', { id: project.id })).experiments).toEqual(before.experiments)
  expect(execFileSync('git', ['branch', '--list', 'orx/ambiguous'], { cwd: before.project.repoPath, encoding: 'utf8' }).trim()).toBe('')
})
