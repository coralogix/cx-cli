import { expect, test } from 'claude-code/testing'
import { parseAnsi } from './sgr.ts'

const CHART = '\x1b[1mCPU\x1b[0m\n\x1b[38;2;255;0;0m██\x1b[48;2;0;0;255m x\x1b[0m end\n'

const ROW = (command: string) => ({
  plugin: 'cx-visualize',
  component: 'ToolUse',
  props: {
    tool_use_id: 't1',
    tool: 'Bash',
    input: { command },
    isRunning: false,
    isErrored: false,
    isInterrupted: false,
    output: { stdout: CHART, stderr: '', interrupted: false },
  },
}) as const

test('parseAnsi keeps truecolor, bold and reset', () => {
  expect(parseAnsi(CHART)).toEqual([
    [{ text: 'CPU', bold: true }],
    [
      { text: '██', color: '#ff0000' },
      { text: ' x', color: '#ff0000', backgroundColor: '#0000ff' },
      { text: ' end' },
    ],
  ])
})

test('a visualize call gets a coloured card on every surface', async ($, on) => {
  on('ui.render', ($, e) => $.ui.resolve(e).Text({ children: 'Bash row' }))
  for (const surface of ['terminal', 'desktop', 'vscode', 'mobile'] as const) {
    const ui = await $.ui.mount({ ...ROW('cx metrics query-range up -o visualize'), surface })
    expect(await ui.find({ type: 'Text', text: 'Bash row' })).toBeDefined()
    const texts = await ui.findAll({ type: 'Text' })
    const colours = texts.map(t => [surface, t.text, t.props.color ?? null, t.props.backgroundColor ?? null])
    expect(colours).toContainEqual([surface, '██', '#ff0000', null])
    expect(colours).toContainEqual([surface, ' x', '#ff0000', '#0000ff'])
    await ui.unmount()
  }
})

test('any other Bash call keeps its row alone', async ($, on) => {
  on('ui.render', ($, e) => $.ui.resolve(e).Text({ children: 'Bash row' }))
  const ui = await $.ui.mount({ ...ROW('ls -la'), surface: 'terminal' })
  expect(await ui.find({ type: 'Text', text: '██' })).toBeUndefined()
  await ui.unmount()
})
