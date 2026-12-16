export type Segment = {
  text: string
  color?: string
  backgroundColor?: string
  bold?: boolean
  dimColor?: boolean
}

type Style = Omit<Segment, 'text'>

const SGR = /\x1b\[([0-9;]*)m/g
const hex = (r: number, g: number, b: number) =>
  '#' + [r, g, b].map(v => v.toString(16).padStart(2, '0')).join('')

function apply(style: Style, params: string): Style {
  const codes = params === '' ? [0] : params.split(';').map(Number)
  let next: Style = { ...style }
  for (let i = 0; i < codes.length; i++) {
    const code = codes[i]
    if (code === 0) next = {}
    else if (code === 1) next.bold = true
    else if (code === 2) next.dimColor = true
    else if (code === 22) (next.bold = undefined), (next.dimColor = undefined)
    else if (code === 39) next.color = undefined
    else if (code === 49) next.backgroundColor = undefined
    else if ((code === 38 || code === 48) && codes[i + 1] === 2) {
      const color = hex(codes[i + 2] ?? 0, codes[i + 3] ?? 0, codes[i + 4] ?? 0)
      if (code === 38) next.color = color
      else next.backgroundColor = color
      i += 4
    }
    // shortcut: 16/256-colour codes are dropped, add them if cx ever emits them
  }
  return next
}

/** Splits ANSI text into lines of styled segments; other escapes are removed. */
export function parseAnsi(input: string): Segment[][] {
  const lines: Segment[][] = []
  let style: Style = {}
  for (const raw of input.replace(/\r/g, '').split('\n')) {
    const line: Segment[] = []
    let last = 0
    for (const m of raw.matchAll(SGR)) {
      if (m.index > last) line.push({ text: raw.slice(last, m.index), ...style })
      style = apply(style, m[1] ?? '')
      last = m.index + m[0].length
    }
    if (last < raw.length) line.push({ text: raw.slice(last), ...style })
    lines.push(line.map(s => ({ ...s, text: s.text.replace(/\x1b\[[0-9;?]*[A-Za-z]/g, '') })))
  }
  while (lines.length > 0 && lines[lines.length - 1]!.length === 0) lines.pop()
  return lines
}
