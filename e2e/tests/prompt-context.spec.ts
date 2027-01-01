import { readFileSync } from 'node:fs'
import { array, nullish, object, parse, present, string } from '../src/shape.ts'
import { expect, send, test } from '../src/test.ts'

const stateShape = object({
  lab: nullish(object({ projectId: string, sessionId: nullish(string), baseModel: string, goal: string, evaluation: string, selectedCheckpoint: nullish(string) })),
  checkpoints: array(object({})),
  branches: array(object({})),
})

function labState(prompt: string) {
  const after = present(prompt.split('Current lab state:\n')[1], 'injected lab state')
  return parse(stateShape, present(after.split('\n')[0], 'lab JSON'))
}

for (const harness of ['codex', 'claude-code'] as const) {
  test(`${harness} receives the research prompt with project, lab and user context`, async ({ page, agent, launchOrx }) => {
    const orx = await launchOrx({ codex: harness === 'codex', claude: harness === 'claude-code' })
    await orx.onboard('', { harness })
    const project = await orx.createProject(`prompt-${harness}`)
    const instructions = await orx.call('settings.instructions.get', null)
    const personal = 'Keep the researcher\'s custom marker {personal_context} unchanged.'
    await orx.call('settings.instructions.save', null, { content: personal, baseVersion: instructions.version })
    const { dir } = await orx.call('artifacts.list', { id: project.id })
    agent.script('Inspect the initial prompt.', [
      { run: 'cp .openresearch/agent/autoresearch-local.md initial-prompt.md' },
      { say: 'The delivered prompt is in <file path="initial-prompt.md" />.' },
    ])
    await project.open(page)
    await send(page, 'Inspect the initial prompt.')
    await expect(page.getByText('The delivered prompt is in', { exact: false })).toBeVisible()
    const chatUrl = page.url()
    await page.getByRole('button', { name: /initial-prompt\.md/ }).click()
    const file = page.getByRole('region', { name: /^initial-prompt\.md/ })
    await file.getByRole('button', { name: 'View source' }).click()
    const source = file.getByRole('textbox', { name: 'initial-prompt.md' })
    await expect(source).toHaveValue(/## The research loop/)
    const initial = await source.inputValue()
    expect(initial).toContain(`**Project** prompt-${harness} (commands default to \`${project.id}\`)`)
    expect(initial).toContain(`**Artifacts** \`${dir}\``)
    expect(initial).toContain('**Compute** local')
    expect(initial).toContain('**0 experiments** and **0 runs**')
    expect(initial).toContain('GitHub publication is disabled')
    expect(initial).not.toMatch(/\{(?:name|id|paper_line|compute|artifacts|project_state|folder_line|publication)\}/)
    expect(initial).not.toContain('<!--')
    expect(initial.match(/^## The research loop$/gm)).toHaveLength(1)
    expect(initial.match(/^## Evaluation and claims$/gm)).toHaveLength(1)
    expect(initial.match(/^## Tinker post-training lab$/gm)).toHaveLength(1)
    expect(initial).toContain('For a delegated assignment')
    expect(initial).toContain('If confirmation results lead')
    expect(initial).toContain('The app does not enforce a Tinker spending cap.')
    expect(initial.trimEnd().endsWith(personal)).toBe(true)
    expect(labState(initial)).toEqual({ lab: null, checkpoints: [], branches: [] })

    const log = readFileSync(orx.agentLog, 'utf8')
    if (harness === 'codex') {
      const line = present(log.split('\n').find((entry) => entry.includes('←') && entry.includes('"method":"thread/start"')), 'Codex thread setup')
      const request = parse(object({ params: object({ developerInstructions: string }) }), line.slice(line.indexOf('←') + 1).trim())
      expect(request.params.developerInstructions).toBe(initial)
    } else {
      const line = present(log.split('\n').find((entry) => entry.includes('argv') && entry.includes('--append-system-prompt-file')), 'Claude prompt argument')
      const args = parse(array(string), line.slice(line.indexOf('argv ') + 5))
      const promptPath = present(args[args.indexOf('--append-system-prompt-file') + 1], 'Claude prompt path')
      expect(readFileSync(promptPath, 'utf8')).toBe(initial)
    }

    await page.goto(chatUrl)
    agent.script('Initialize the lab without training.', [
      { run: 'orx lab init --base-model fixture/model --goal "Diagnose baseline errors" --evaluation "Frozen paired comparison"' },
      { say: 'The lab is initialized without a run.' },
    ])
    await send(page, 'Initialize the lab without training.')
    await expect(page.getByText('The lab is initialized without a run.', { exact: true })).toBeVisible()
    await orx.restart()
    await project.open(page)
    agent.script('Inspect the resumed prompt.', [
      { run: 'cp .openresearch/agent/autoresearch-local.md resumed-prompt.md' },
      { say: 'The resumed prompt is in <file path="resumed-prompt.md" />.' },
    ])
    await send(page, 'Inspect the resumed prompt.')
    await page.getByRole('button', { name: /resumed-prompt\.md/ }).click()
    const resumedFile = page.getByRole('region', { name: /^resumed-prompt\.md/ })
    await resumedFile.getByRole('button', { name: 'View source' }).click()
    const resumed = await resumedFile.getByRole('textbox', { name: 'resumed-prompt.md' }).inputValue()
    const state = labState(resumed)
    expect(state.lab).toMatchObject({ projectId: project.id, sessionId: chatUrl.split('/tasks/')[1], baseModel: 'fixture/model', goal: 'Diagnose baseline errors', evaluation: 'Frozen paired comparison', selectedCheckpoint: null })
    expect(state.checkpoints).toEqual([])
    expect(state.branches).toEqual([])
    expect(resumed.trimEnd().endsWith(personal)).toBe(true)
    expect(resumed.match(/^## The research loop$/gm)).toHaveLength(1)
    await expect(resumedFile.getByRole('textbox', { name: 'resumed-prompt.md' })).toHaveValue(resumed)
  })
}
