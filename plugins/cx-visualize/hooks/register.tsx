import type { Register } from 'claude-code'
import { parseAnsi } from './sgr.ts'

const VISUALIZE = /(^|\s)-o\s*visualize\b|--output[=\s]visualize\b/

export const register: Register = on => {
  on('ui.render', { component: 'ToolUse', props: { tool: 'Bash' } }, async ($, e, next) => {
    const row = await next(e)
    const command = (e.props.input as { command?: unknown } | undefined)?.command
    const stdout = (e.props.output as { stdout?: unknown } | undefined)?.stdout
    if (e.props.isRunning || e.props.isErrored || e.props.isExpanded) return row
    if (typeof command !== 'string' || !VISUALIZE.test(command)) return row
    if (typeof stdout !== 'string' || !stdout.includes('\x1b[')) return row

    const { Box, Text } = $.ui.resolve(e)
    return (
      <Box flexDirection="column">
        {row}
        <Box flexDirection="column" borderStyle="round" paddingX={1}>
          {parseAnsi(stdout).map(line => (
            <Text wrap="truncate-end">
              {line.length === 0 ? ' ' : line.map(({ text, ...style }) => <Text {...style}>{text}</Text>)}
            </Text>
          ))}
        </Box>
      </Box>
    )
  }).catch(($, e, next) => next(e))

  // A folded run hides its ToolUse rows, so unfold any run that holds a chart.
  on('ui.render', { component: 'ToolGroup' }, ($, e, next) => {
    const hasChart = e.props.calls.some(call => {
      const command = (call.input as { command?: unknown } | undefined)?.command
      return call.tool === 'Bash' && typeof command === 'string' && VISUALIZE.test(command)
    })
    return next(hasChart ? { ...e, props: { ...e.props, isExpanded: true } } : e)
  }).catch(($, e, next) => next(e))
}
