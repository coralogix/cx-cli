use std::fmt::Write;

use chrono::{DateTime, Utc};
use ratatui_core::buffer::Buffer;
use ratatui_core::layout::Rect;
use ratatui_core::style::{Color, Modifier, Style};
use ratatui_core::text::Span as TextSpan;

use super::link::{self, LinkMode};
use super::style::{heat, marker, rgb, to_ansi256, ColorLevel};
use super::view::{
    Cell, Column, Item, QueryInfo, RangeInfo, Series, Span as CardSpan, Tone, View, WfSpan, Widget,
};

pub struct DrawOpts {
    pub width: u16,
    pub color: ColorLevel,
    pub link: LinkMode,
}

const MAX_TABLE_ROWS: usize = 20;
const MIN_STAT_WIDTH: u16 = 18;
const NOT_DRAWN: &str = "not drawn yet";
/// A line chart has this many steps between its lowest and highest row.
const LINE_STEPS: u16 = 10;
const HIST_ROWS: u16 = 6;
const INDENT: u16 = 2;
const LEGEND_GAP: u16 = 3;
const SHADES: [char; 4] = ['█', '▓', '▒', '░'];
const PARTS: [char; 7] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇'];
const HEAT_SHADES: [char; 4] = ['░', '▒', '▓', '█'];
pub(super) const MAX_WF_SPANS: usize = 40;
const WF_NAME: u16 = 38;
const WF_DUR: u16 = 8;

enum Part<'a> {
    Text(String, Style),
    Stats(Vec<&'a Widget>),
    Box(&'a Widget),
}

pub fn draw(view: &View, opts: &DrawOpts) -> String {
    let parts = layout(view, opts);
    let height: u16 = parts.iter().map(|p| part_height(p, opts.width)).sum();
    let mut buf = Buffer::empty(Rect::new(0, 0, opts.width, height));
    let mut y = 0;
    for part in &parts {
        let h = part_height(part, opts.width);
        let area = Rect::new(0, y, opts.width, h);
        match part {
            Part::Text(text, style) => {
                buf.set_stringn(0, y, fit(text, opts.width), opts.width as usize, *style);
            }
            Part::Stats(stats) => render_stats(&mut buf, area, stats, opts),
            Part::Box(widget) => render_widget(&mut buf, area, widget, opts),
        }
        y += h;
    }
    let mut out = buffer_to_ansi(&buf, opts.color);
    if let Some(url) = &view.url {
        out.push('\n');
        for line in link::format_link(url, opts.link, opts.color) {
            out.push_str(&line);
            out.push('\n');
        }
    }
    out
}

fn dim() -> Style {
    Style::new().add_modifier(Modifier::DIM)
}

fn bold() -> Style {
    Style::new().add_modifier(Modifier::BOLD)
}

fn tone_color(tone: Tone) -> Color {
    let (r, g, b) = rgb(tone);
    Color::Rgb(r, g, b)
}

fn text_width(s: &str) -> usize {
    TextSpan::raw(s).width()
}

/// Replaces control characters with spaces and cuts to `width` display columns with `…`.
fn fit(text: &str, width: u16) -> String {
    let clean: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let width = width as usize;
    if text_width(&clean) <= width {
        return clean;
    }
    if width == 0 {
        return String::new();
    }
    let mut out = String::new();
    let mut used = 0;
    for c in clean.chars() {
        let w = text_width(c.encode_utf8(&mut [0; 4]));
        if used + w > width - 1 {
            break;
        }
        used += w;
        out.push(c);
    }
    out.push('…');
    out
}

/// Rounds `m` up to the next half step of its power of ten, so axis labels stay short.
pub(crate) fn nice_max(m: f64) -> f64 {
    if !m.is_finite() || m <= 0.0 {
        return 1.0;
    }
    let p = 10f64.powf(m.log10().floor());
    (m / p * 2.0).ceil() / 2.0 * p
}

fn fmt_dec(v: f64, decimals: usize) -> String {
    let s = format!("{v:.decimals$}");
    let s = if decimals > 0 {
        s.trim_end_matches('0').trim_end_matches('.')
    } else {
        &s
    };
    if s == "-0" { "0" } else { s }.to_string()
}

/// Decimals that keep 3 significant figures, as `0.00412`.
fn sig3_decimals(v: f64) -> usize {
    if v == 0.0 {
        0
    } else {
        (2 - v.abs().log10().floor() as i32).clamp(0, 12) as usize
    }
}

/// Two decimals, or 3 significant figures below 1, so 0.004 does not print as 0.
pub(crate) fn fmt_num(v: f64) -> String {
    let decimals = if v.abs() < 1.0 { sig3_decimals(v) } else { 2 };
    fmt_dec(v, decimals)
}

/// Axis labels with 3 significant figures, as `0.0014` or `2,000`.
fn tick_labels(values: &[f64]) -> Vec<String> {
    values
        .iter()
        .map(|&v| grouped(&fmt_dec(v, sig3_decimals(v))))
        .collect()
}

/// Puts `,` between the thousands of a plain number such as `-4120.5`; other text stays as it is.
pub(crate) fn grouped(text: &str) -> String {
    let plain = text
        .bytes()
        .all(|b| b.is_ascii_digit() || b == b'.' || b == b'-');
    // A leading zero marks an ID such as `00123`, not a number.
    let id_like = text.trim_start_matches('-').starts_with('0')
        && !text.trim_start_matches('-').starts_with("0.")
        && text.trim_start_matches('-').len() > 1;
    if !plain || id_like || text.parse::<f64>().is_err() {
        return text.to_string();
    }
    let (sign, rest) = text.strip_prefix('-').map_or(("", text), |r| ("-", r));
    let (int, frac) = rest
        .split_once('.')
        .map_or((rest, None), |(i, f)| (i, Some(f)));
    let mut out = sign.to_string();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if let Some(f) = frac {
        out.push('.');
        out.push_str(f);
    }
    out
}

/// Microseconds to a short text: `59.85ms`, `2.84s`, `1m 0s`; a value that rounds up to the next unit uses it.
pub(crate) fn fmt_us(us: u64) -> String {
    let ms = (us as f64 / 10.0).round() / 100.0;
    let secs = (us as f64 / 10_000.0).round() / 100.0;
    if us < 1_000 {
        format!("{us}µs")
    } else if ms < 1_000.0 {
        format!("{}ms", fmt_num(ms))
    } else if secs < 60.0 {
        format!("{}s", fmt_num(secs))
    } else {
        let total = us.saturating_add(500_000) / 1_000_000;
        format!("{}m {}s", total / 60, total % 60)
    }
}

/// `11.38K`, `1.5B`: for a number too wide for its tile.
pub(crate) fn compact(v: f64) -> String {
    const UNITS: [(&str, f64); 4] = [("", 1.0), ("K", 1e3), ("M", 1e6), ("B", 1e9)];
    let mut i = UNITS.iter().rposition(|(_, d)| v.abs() >= *d).unwrap_or(0);
    // Rounding can reach 1000 of a unit, as 999_999 gives 1000K; then use the next unit.
    while i < UNITS.len() - 1 && (v / UNITS[i].1 * 100.0).round().abs() >= 100_000.0 {
        i += 1;
    }
    format!("{}{}", fmt_num(v / UNITS[i].1), UNITS[i].0)
}

fn finite(v: Option<f64>) -> Option<f64> {
    v.filter(|v| v.is_finite())
}

/// Splits `n` items into at most `w` groups of near equal size.
fn groups(n: usize, w: usize) -> Vec<std::ops::Range<usize>> {
    let k = n.min(w);
    (0..k).map(|g| g * n / k..(g + 1) * n / k).collect()
}

/// Screen columns of bucket `c` of `n` stretched over `w` columns.
fn stretch(c: usize, n: usize, w: u16) -> std::ops::Range<u16> {
    let at = |i: usize| (i * w as usize / n) as u16;
    at(c)..at(c + 1)
}

/// The first string in a warning, e.g. its `warningMessage`.
fn first_text(v: &serde_json::Value) -> Option<String> {
    match v {
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Object(map) => map
            .get("warningMessage")
            .and_then(|m| m.as_str().map(String::from))
            .or_else(|| map.values().find_map(first_text)),
        serde_json::Value::Array(items) => items.iter().find_map(first_text),
        _ => None,
    }
}

fn header_line(title: &str, range: &RangeInfo, subtitle: Option<&str>) -> String {
    let parse = |s: &str| DateTime::parse_from_rfc3339(s).map(|t| t.with_timezone(&Utc));
    let (start, end) = (parse(&range.start), parse(&range.end));
    let fmt = match (start, end) {
        (Ok(a), Ok(b))
            if b - a >= chrono::Duration::days(1) || a.date_naive() != b.date_naive() =>
        {
            "%b %-d %H:%M"
        }
        _ => "%H:%M",
    };
    let show = |t: Result<DateTime<Utc>, _>, raw: &str| {
        t.map_or_else(|_| raw.to_string(), |t| t.format(fmt).to_string())
    };
    let mut line = format!(
        "{title} · {} → {} UTC ({})",
        show(start, &range.start),
        show(end, &range.end),
        range.label
    );
    if let Some(sub) = subtitle {
        line.push_str(" · ");
        line.push_str(sub);
    }
    line
}

fn query_line(q: &QueryInfo) -> String {
    format!("{}  {}", q.language.label(), q.text)
}

fn layout<'a>(view: &'a View, opts: &DrawOpts) -> Vec<Part<'a>> {
    let mut parts = vec![Part::Text(
        header_line(&view.title, &view.range, view.subtitle.as_deref()),
        Style::new().add_modifier(Modifier::BOLD),
    )];
    if let Some(q) = &view.query {
        parts.push(Part::Text(query_line(q), dim()));
    }
    let per_row = (opts.width / MIN_STAT_WIDTH).max(1) as usize;
    let items = &view.widgets;
    let mut i = 0;
    while i < items.len() {
        let run = items[i..]
            .iter()
            .take_while(|it| matches!(it.widget, Widget::Stat { .. }))
            .count();
        parts.push(Part::Text(String::new(), Style::new()));
        let group: &[Item] = if run > 0 {
            &items[i..i + run.min(per_row)]
        } else {
            &items[i..=i]
        };
        if run > 0 {
            parts.push(Part::Stats(group.iter().map(|it| &it.widget).collect()));
        } else if let Widget::Section { name } = &group[0].widget {
            parts.push(Part::Text(
                format!("▾ {name}"),
                Style::new().add_modifier(Modifier::BOLD),
            ));
        } else {
            parts.push(Part::Box(&group[0].widget));
        }
        i += group.len();
    }
    for line in &view.footer {
        parts.push(Part::Text(line.clone(), dim()));
    }
    if !view.warnings.is_empty() {
        for w in &view.warnings {
            let text = first_text(w).unwrap_or_else(|| w.to_string());
            let first = text.lines().next().unwrap_or_default();
            parts.push(Part::Text(format!("query warning: {first}"), dim()));
        }
    }
    parts
}

fn part_height(part: &Part, width: u16) -> u16 {
    match part {
        Part::Text(..) => 1,
        Part::Stats(stats) => {
            let has_sub = stats
                .iter()
                .any(|w| matches!(w, Widget::Stat { sub: Some(_), .. }));
            2 + has_sub as u16
        }
        Part::Box(widget) => {
            !untitled(widget) as u16 + inner_height(widget, width.saturating_sub(INDENT))
        }
    }
}

fn inner_height(widget: &Widget, inner_width: u16) -> u16 {
    let legend = legend_layout(&legend_names(widget), inner_width).len() as u16;
    match widget {
        Widget::Line { .. } => LINE_STEPS + 2 + legend,
        Widget::Histogram { .. } => HIST_ROWS + 1 + legend,
        Widget::Share { .. } => 1 + legend,
        Widget::Bars { items, .. } => items.len().max(1) as u16,
        Widget::Heatmap { row_labels, .. } => row_labels.len() as u16 + 3,
        Widget::Table { rows, total, .. } => {
            let shown = rows.len().min(MAX_TABLE_ROWS);
            1 + shown as u16 + (table_total(rows.len(), *total) > shown as u64) as u16
        }
        Widget::Placeholder { url, .. } => 1 + url.is_some() as u16,
        Widget::Stat { sub, .. } => 1 + sub.is_some() as u16,
        Widget::Card { lines, .. } => lines.len().max(1) as u16,
        Widget::Waterfall { spans, .. } => wf_rows(spans.len()) + 1 + legend,
        _ => 1,
    }
}

fn table_total(fetched: usize, total: Option<u64>) -> u64 {
    total.unwrap_or(fetched as u64).max(fetched as u64)
}

/// A trace waterfall has no title: the header already names the trace.
fn untitled(widget: &Widget) -> bool {
    matches!(widget, Widget::Waterfall { title, .. } if title.is_empty())
}

/// Draws the bold title line, if any; returns the indented area under it.
fn titled(buf: &mut Buffer, area: Rect, title: &str) -> Rect {
    let x = area.x + INDENT.min(area.width);
    let w = area.right() - x;
    if area.height == 0 || title.is_empty() {
        return Rect::new(x, area.y, w, area.height);
    }
    buf.set_stringn(x, area.y, fit(title, w), w as usize, bold());
    Rect::new(x, area.y + 1, w, area.height - 1)
}

fn left(buf: &mut Buffer, inner: Rect, row: u16, text: &str, style: Style) {
    if row < inner.height {
        let text = fit(text, inner.width);
        buf.set_stringn(inner.x, inner.y + row, text, inner.width as usize, style);
    }
}

fn render_stats(buf: &mut Buffer, area: Rect, stats: &[&Widget], opts: &DrawOpts) {
    let n = stats.len() as u16;
    let (base, extra) = (area.width / n, area.width % n);
    let mut x = area.x;
    for (i, widget) in stats.iter().enumerate() {
        let width = base + ((i as u16) < extra) as u16;
        render_widget_in(buf, Rect::new(x, area.y, width, area.height), widget, opts);
        x += width;
    }
}

fn render_widget(buf: &mut Buffer, area: Rect, widget: &Widget, opts: &DrawOpts) {
    match widget {
        Widget::Table {
            title,
            columns,
            rows,
            total,
        } => render_table(buf, area, title, columns, rows, *total, opts),
        _ => render_widget_in(buf, area, widget, opts),
    }
}

fn render_widget_in(buf: &mut Buffer, area: Rect, widget: &Widget, opts: &DrawOpts) {
    let color = opts.color != ColorLevel::None;
    match widget {
        Widget::Stat {
            title,
            value,
            tone,
            sub,
        } => {
            let inner = titled(buf, area, title);
            if inner.height == 0 {
                return;
            }
            // Total is the neutral tone, so its value uses the bright default colour.
            let style = match tone {
                Tone::Total => bold(),
                t => bold().fg(tone_color(*t)),
            };
            let mut text = grouped(value);
            if text_width(&text) > inner.width as usize {
                if let Ok(v) = value.parse::<f64>() {
                    text = compact(v);
                }
            }
            left(buf, inner, 0, &text, style);
            if let Some(sub) = sub {
                left(buf, inner, 1, sub, dim());
            }
        }
        Widget::Placeholder { title, reason, url } => {
            render_placeholder(buf, area, title, reason, url.as_deref())
        }
        Widget::Line {
            title,
            x_labels,
            unit,
            series,
        } => {
            let inner = titled(buf, area, title);
            render_line(buf, inner, x_labels, unit.as_deref(), series, color);
            render_legend(buf, inner, LINE_STEPS + 2, widget, color);
        }
        Widget::Histogram {
            title,
            x_labels,
            series,
            columns,
        } => {
            let inner = titled(buf, area, title);
            render_histogram(buf, inner, x_labels, series, columns, color);
            render_legend(buf, inner, HIST_ROWS + 1, widget, color);
        }
        Widget::Share { title, items } => {
            let inner = titled(buf, area, title);
            render_share(buf, inner, items, color);
            render_legend(buf, inner, 1, widget, color);
        }
        Widget::Bars { title, items } => {
            let inner = titled(buf, area, title);
            render_bars(buf, inner, items);
        }
        Widget::Heatmap {
            title,
            x_labels,
            row_labels,
            cells,
        } => {
            let inner = titled(buf, area, title);
            render_heatmap(buf, inner, x_labels, row_labels, cells, color);
        }
        Widget::Waterfall { title, spans, .. } => {
            let inner = titled(buf, area, title);
            render_waterfall(buf, inner, spans, color);
            render_legend(buf, inner, wf_rows(spans.len()) + 1, widget, color);
        }
        Widget::Card { title, lines } => {
            let inner = titled(buf, area, title);
            render_card(buf, inner, lines);
        }
        Widget::Table { title, .. } | Widget::Section { name: title } => {
            render_placeholder(buf, area, title, NOT_DRAWN, None)
        }
    }
}

fn render_card(buf: &mut Buffer, inner: Rect, lines: &[Vec<CardSpan>]) {
    for (row, line) in lines.iter().enumerate().take(inner.height as usize) {
        let y = inner.y + row as u16;
        let mut x = inner.x;
        for span in line {
            if x >= inner.right() {
                break;
            }
            let mut style = Style::new();
            if let Some(tone) = span.tone {
                style = style.fg(tone_color(tone));
            }
            if span.bold {
                style = style.add_modifier(Modifier::BOLD);
            }
            let text = if span.badge {
                format!(" {} ", span.text)
            } else {
                span.text.clone()
            };
            if span.badge {
                style = style.add_modifier(Modifier::REVERSED);
            }
            if span.tone == Some(Tone::Dim) {
                style = style.add_modifier(Modifier::DIM);
            }
            let room = (inner.right() - x) as usize;
            let (end_x, _) = buf.set_stringn(x, y, fit(&text, room as u16), room, style);
            x = end_x;
        }
    }
}

fn render_placeholder(buf: &mut Buffer, area: Rect, title: &str, reason: &str, url: Option<&str>) {
    let inner = titled(buf, area, title);
    if inner.height == 0 {
        return;
    }
    left(buf, inner, 0, reason, bold());
    if let Some(url) = url {
        left(buf, inner, 1, url, dim());
    }
}

fn render_table(
    buf: &mut Buffer,
    area: Rect,
    title: &str,
    columns: &[Column],
    rows: &[Vec<Cell>],
    total: Option<u64>,
    opts: &DrawOpts,
) {
    let inner = titled(buf, area, title);
    let visible: Vec<usize> = (0..columns.len())
        .filter(|&i| columns[i].min_total_width <= opts.width)
        .collect();
    let growing: Vec<usize> = visible
        .iter()
        .copied()
        .filter(|&c| columns[c].grow)
        .collect();
    let fixed: i32 = visible
        .iter()
        .map(|&c| columns[c].width as i32 + 2)
        .sum::<i32>()
        - 2;
    // Free width is split over grow columns; a negative split makes them narrower.
    let free = inner.width as i32 - fixed.max(0);
    let k = growing.len().max(1) as i32;
    let grown = |c: usize| {
        growing
            .iter()
            .position(|&g| g == c)
            .map_or(columns[c].width, |i| {
                let extra = free.div_euclid(k) + ((i as i32) < free.rem_euclid(k)) as i32;
                (columns[c].width as i32 + extra).clamp(1, u16::MAX as i32) as u16
            })
    };
    let mut spans = Vec::with_capacity(visible.len());
    let mut x = inner.x;
    let right_edge = inner.x + inner.width;
    for (n, &c) in visible.iter().enumerate() {
        if x >= right_edge {
            break;
        }
        let left = right_edge - x;
        // Without a grow column, the last visible text column takes the free space.
        let w = if growing.is_empty() && n == visible.len() - 1 && !columns[c].right {
            left
        } else {
            grown(c).min(left)
        };
        spans.push((c, x, w));
        x = x.saturating_add(w).saturating_add(2);
    }
    let put =
        |buf: &mut Buffer, y: u16, (c, x0, w): (usize, u16, u16), text: &str, style: Style| {
            let text = fit(text, w);
            let len = text_width(&text) as u16;
            let x = if columns[c].right { x0 + w - len } else { x0 };
            buf.set_stringn(x, y, text, (x0 + w - x) as usize, style);
        };
    let mut y = inner.y;
    for &span in &spans {
        put(buf, y, span, &columns[span.0].name, dim());
    }
    let shown = rows.len().min(MAX_TABLE_ROWS);
    for row in &rows[..shown] {
        y += 1;
        for &span in &spans {
            let Some(cell) = row.get(span.0) else {
                continue;
            };
            let style = match (cell.tone, cell.badge) {
                (Some(t), true) => Style::new()
                    .bg(tone_color(t))
                    .fg(Color::Rgb(0x10, 0x14, 0x1a)),
                (Some(t), false) => Style::new().fg(tone_color(t)),
                (None, _) => bold(),
            };
            let text = if columns[span.0].right {
                grouped(&cell.text)
            } else {
                cell.text.clone()
            };
            put(buf, y, span, &text, style);
        }
    }
    let total = table_total(rows.len(), total);
    if total > shown as u64 {
        y += 1;
        buf.set_stringn(
            inner.x,
            y,
            fit(&format!("{shown} of {total} rows"), inner.width),
            inner.width as usize,
            dim(),
        );
    }
}

fn legend_names(widget: &Widget) -> Vec<String> {
    match widget {
        // One series needs no legend: the title names it.
        Widget::Line { series, .. } if series.len() > 1 => {
            series.iter().map(|s| s.name.clone()).collect()
        }
        Widget::Histogram { series, .. } => series.iter().map(|(n, _)| n.clone()).collect(),
        Widget::Share { items, .. } => {
            let total: f64 = items.iter().map(|i| share_value(i.1)).sum();
            items
                .iter()
                .map(|(label, v, _)| {
                    let pct = if total > 0.0 {
                        share_value(*v) / total * 100.0
                    } else {
                        0.0
                    };
                    format!("{label} {pct:.1}%")
                })
                .collect()
        }
        Widget::Waterfall { legend, .. } => legend.iter().map(|(n, _)| n.clone()).collect(),
        _ => vec![],
    }
}

/// Places `<glyph> <name>` entries left to right, ` · ` between them; returns per row the entries' (index, x).
fn legend_layout(names: &[String], width: u16) -> Vec<Vec<(usize, u16)>> {
    let mut rows: Vec<Vec<(usize, u16)>> = vec![];
    let mut x = 0;
    for (i, name) in names.iter().enumerate() {
        let w = (2 + text_width(name) as u16).min(width);
        if rows.is_empty() || x + LEGEND_GAP + w > width {
            rows.push(vec![]);
            x = 0;
        } else {
            x += LEGEND_GAP;
        }
        if let Some(row) = rows.last_mut() {
            row.push((i, x));
        }
        x += w;
    }
    rows
}

fn render_legend(buf: &mut Buffer, inner: Rect, top: u16, widget: &Widget, color: bool) {
    let names = legend_names(widget);
    let glyph = |i: usize| -> (char, Color) {
        let (plain, tone) = match widget {
            Widget::Line { series, .. } => {
                let g = if series[i].dashed { '-' } else { marker(i) };
                (g, series[i].tone)
            }
            Widget::Histogram { series, .. } => (SHADES[i % 4], series[i].1),
            Widget::Share { items, .. } => (SHADES[i % 4], items[i].2),
            Widget::Waterfall { legend, .. } => (SHADES[i % 4], legend[i].1),
            _ => (' ', Tone::Total),
        };
        (if color { '●' } else { plain }, tone_color(tone))
    };
    for (r, row) in legend_layout(&names, inner.width).iter().enumerate() {
        let y = inner.y + top + r as u16;
        for (n, &(i, x)) in row.iter().enumerate() {
            let (g, fg) = glyph(i);
            let x = inner.x + x;
            if n > 0 {
                buf[(x - 2, y)].set_char('·').set_style(dim());
            }
            buf[(x, y)].set_char(g).set_fg(fg);
            let room = inner.right().saturating_sub(x + 2);
            buf.set_stringn(x + 2, y, fit(&names[i], room), room as usize, dim());
        }
    }
}

/// Draws `hi`, middle and `lo` labels; returns the plot's left x and width.
fn y_axis(
    buf: &mut Buffer,
    inner: Rect,
    rows: u16,
    (lo, hi): (f64, f64),
    unit: Option<&str>,
) -> (u16, u16) {
    let mut texts = tick_labels(&[hi, (hi + lo) / 2.0, lo]);
    if let Some(u) = unit {
        texts[0] = format!("{} {u}", texts[0]);
    }
    let mid = ((rows - 1) as f64 / 2.0).round() as u16;
    let labels = [rows - 1, mid, 0].map(|r| (r, texts.pop().unwrap_or_default()));
    let lw = labels
        .iter()
        .map(|(_, l)| text_width(l) as u16)
        .max()
        .unwrap_or(0)
        .min(inner.width / 3);
    for (r, label) in &labels {
        let label = fit(label, lw);
        let x = inner.x + lw - text_width(&label) as u16;
        buf.set_stringn(x, inner.y + r, label, (inner.x + lw - x) as usize, dim());
    }
    (inner.x + lw + 1, inner.width.saturating_sub(lw + 1))
}

/// Spreads labels over the `span` data columns; a label may spill past them up to `pw`.
fn render_x_labels(buf: &mut Buffer, x0: u16, y: u16, span: u16, pw: u16, labels: &[String]) {
    let k = labels.len();
    let mut next = 0;
    // Empty labels only hold a place; they must not block the next label.
    for (i, label) in labels.iter().enumerate().filter(|(_, l)| !l.is_empty()) {
        let label = fit(label, pw);
        let len = text_width(&label) as u16;
        let centre = if k > 1 {
            (i as f64 * span.saturating_sub(1) as f64 / (k - 1) as f64).round() as u16
        } else {
            0
        };
        let pos = centre
            .saturating_sub(len / 2)
            .min(span.max(len).min(pw) - len);
        if pos < next {
            continue;
        }
        buf.set_stringn(x0 + pos, y, label, (pw - pos) as usize, dim());
        next = pos + len + 1;
    }
}

/// One series draws in the default colour; several keep their palette colours.
fn series_color(all: &[Series], s: &Series) -> Color {
    if all.len() == 1 {
        Color::Reset
    } else {
        tone_color(s.tone)
    }
}

fn render_line(
    buf: &mut Buffer,
    inner: Rect,
    x_labels: &[String],
    unit: Option<&str>,
    series: &[Series],
    color: bool,
) {
    let values = || {
        series
            .iter()
            .flat_map(|s| s.points.iter().filter_map(|&p| finite(p)))
    };
    let (min, max) = (
        values().fold(f64::INFINITY, f64::min),
        values().fold(f64::NEG_INFINITY, f64::max),
    );
    let lo = if min < 0.0 { -nice_max(-min) } else { 0.0 };
    let hi = if max > 0.0 || lo == 0.0 {
        nice_max(max)
    } else {
        0.0
    };
    let steps = LINE_STEPS as usize;
    let level = |v: f64| (((v - lo) / (hi - lo)).clamp(0.0, 1.0) * steps as f64).round() as usize;
    let zero = level(0.0);
    let y_of = |k: usize| inner.y + (steps - k) as u16;
    // Every second row from the zero row gets a label.
    let ticks: Vec<usize> = (0..=steps).filter(|k| k.abs_diff(zero) % 2 == 0).collect();
    let at: Vec<f64> = ticks
        .iter()
        .map(|&k| lo + (hi - lo) * k as f64 / steps as f64)
        .collect();
    let mut texts = if hi.max(-lo) >= 1000.0 {
        at.iter().map(|&v| compact(v)).collect()
    } else {
        tick_labels(&at)
    };
    if let (Some(u), Some(top)) = (unit, texts.last_mut()) {
        *top = format!("{top} {u}");
    }
    let lw = texts
        .iter()
        .map(|t| text_width(t) as u16)
        .max()
        .unwrap_or(0)
        .min(inner.width / 3);
    for (&k, text) in ticks.iter().zip(&texts) {
        let text = fit(text, lw);
        let x = inner.x + lw - text_width(&text) as u16;
        buf.set_stringn(x, y_of(k), text, (inner.x + lw - x) as usize, dim());
    }
    let tick_x = inner.x + lw + 1;
    if tick_x >= inner.right() {
        return;
    }
    for k in 0..=steps {
        let ch = match k {
            k if k == zero => '┼',
            k if ticks.contains(&k) => '┤',
            _ => '│',
        };
        buf[(tick_x, y_of(k))].set_char(ch).set_style(dim());
    }
    let x0 = tick_x + 1;
    let pw = (inner.right() - x0) as usize;
    render_x_labels(buf, x0, y_of(0) + 1, pw as u16, pw as u16, x_labels);
    // Markers tell several series apart without colour; one series keeps the line.
    let lines = color || series.len() == 1;
    let mut grid: Vec<Option<(char, Color)>> = vec![None; pw * (steps + 1)];
    // Dashed reference lines first, so data draws over them.
    let (refs, data): (Vec<_>, Vec<_>) = series.iter().enumerate().partition(|(_, s)| s.dashed);
    for (si, s) in refs.into_iter().chain(data) {
        let fg = series_color(series, s);
        let n = s.points.len();
        let row = |c: usize| {
            s.points
                .get(c * n / pw)
                .copied()
                .and_then(finite)
                .map(level)
        };
        let flat = if s.dashed { '╌' } else { '─' };
        for c in 0..pw {
            let Some(r0) = row(c) else {
                continue;
            };
            let mut put = |r: usize, ch: char| grid[(steps - r) * pw + c] = Some((ch, fg));
            if !lines {
                put(r0, if s.dashed { '-' } else { marker(si) });
                continue;
            }
            let r1 = row(c + 1).unwrap_or(r0);
            for r in r0.min(r1) + 1..r0.max(r1) {
                put(r, '│');
            }
            match r1.cmp(&r0) {
                std::cmp::Ordering::Equal => put(r0, flat),
                std::cmp::Ordering::Greater => {
                    put(r0, '╯');
                    put(r1, '╭');
                }
                std::cmp::Ordering::Less => {
                    put(r0, '╮');
                    put(r1, '╰');
                }
            }
        }
    }
    for (i, cell) in grid.iter().enumerate() {
        let (x, y) = (x0 + (i % pw) as u16, inner.y + (i / pw) as u16);
        match cell {
            Some((ch, fg)) => {
                buf[(x, y)].set_char(*ch).set_fg(*fg);
            }
            None if y == y_of(zero) => {
                buf[(x, y)].set_char('─').set_style(dim());
            }
            None => {}
        }
    }
}

fn render_histogram(
    buf: &mut Buffer,
    inner: Rect,
    x_labels: &[String],
    series: &[(String, Tone)],
    columns: &[Vec<f64>],
    color: bool,
) {
    let rows = HIST_ROWS;
    // More buckets than half the columns: sum neighbours so totals stay true and every bar
    // keeps a one-cell gap. The y labels depend on the merged max, so shrink until it fits.
    let mut width = (inner.width / 2).max(1);
    let (merged, max) = loop {
        // Same bucket count per bar, so bars stay comparable.
        let per = columns.len().div_ceil(width as usize).max(1);
        let merged: Vec<Vec<f64>> = (0..columns.len())
            .step_by(per)
            .map(|at| at..(at + per).min(columns.len()))
            .map(|g| {
                (0..series.len())
                    .map(|s| {
                        g.clone()
                            .map(|c| columns[c].get(s).map_or(0.0, |v| v.max(0.0)))
                            .sum()
                    })
                    .collect()
            })
            .collect();
        let max = nice_max(merged.iter().map(|c| c.iter().sum()).fold(0.0, f64::max));
        let pw = y_axis(&mut Buffer::empty(inner), inner, rows, (0.0, max), None).1;
        if merged.len() <= (pw / 2).max(1) as usize {
            break (merged, max);
        }
        width = (pw / 2).max(1);
    };
    let (x0, pw) = y_axis(buf, inner, rows, (0.0, max), None);
    let n = merged.len().min(pw as usize);
    let span = if n == 0 { 0 } else { pw };
    render_x_labels(buf, x0, inner.y + rows, span, pw, x_labels);
    let eighths = rows as usize * 8;
    let gap = (n > 0 && pw as usize / n >= 2) as u16;
    for (c, col) in merged.iter().enumerate().take(n) {
        let cum: Vec<usize> = col
            .iter()
            .scan(0.0, |acc, v| {
                *acc += v;
                Some((*acc / max * eighths as f64).round() as usize)
            })
            .collect();
        let top = cum.last().copied().unwrap_or(0);
        let covering = |e: usize| cum.iter().position(|&b| b > e).unwrap_or(0);
        for r in 0..rows as usize {
            let lo = r * 8;
            let (ch, s) = if top >= lo + 8 {
                let s = covering(lo + 4);
                (if color { '█' } else { SHADES[s % 4] }, s)
            } else if top > lo {
                (PARTS[top - lo - 1], covering(top - 1))
            } else {
                break;
            };
            let y = inner.y + rows - 1 - r as u16;
            let cells = stretch(c, n, pw + gap);
            for x in cells.start..cells.end - gap {
                buf[(x0 + x, y)]
                    .set_char(ch)
                    .set_fg(tone_color(series[s].1));
            }
        }
    }
}

/// Span rows plus the "more spans" line.
fn wf_rows(n: usize) -> u16 {
    (n.min(MAX_WF_SPANS) + (n > MAX_WF_SPANS) as usize) as u16
}

fn render_waterfall(buf: &mut Buffer, inner: Rect, spans: &[WfSpan], color: bool) {
    let iw = inner.width;
    // Keep at least 10 bar columns on a narrow terminal.
    let name_w = WF_NAME.min(iw.saturating_sub(WF_DUR + 4 + 10));
    let bw = iw.saturating_sub(name_w + WF_DUR + 4);
    let total = spans
        .iter()
        .map(|s| s.start_us.saturating_add(s.duration_us))
        .max()
        .unwrap_or(0)
        .max(1) as f64;
    let put = |buf: &mut Buffer, x: u16, y: u16, text: &str, style: Style| {
        let room = inner.right().saturating_sub(x);
        buf.set_stringn(x, y, fit(text, room), room as usize, style);
    };
    for (r, s) in spans.iter().take(MAX_WF_SPANS).enumerate() {
        let y = inner.y + r as u16;
        let indent = match s.depth {
            0 => String::new(),
            d => format!("{}└ ", "  ".repeat(d as usize)),
        };
        let name = fit(&format!("{indent}{}", s.name), name_w);
        put(buf, inner.x, y, &name, Style::new());
        let dur = fmt_us(s.duration_us);
        let dx = inner.x + name_w + 1 + WF_DUR.saturating_sub(text_width(&dur) as u16);
        put(buf, dx, y, &dur, dim());
        if bw == 0 {
            continue;
        }
        let offset = ((s.start_us as f64 / total * bw as f64).round() as u16).min(bw - 1);
        let len = ((s.duration_us as f64 / total * bw as f64).round() as u16)
            .max(1)
            .min(bw - offset);
        let tone = if s.error { Tone::Error } else { s.tone };
        let glyph = match (color, s.tone) {
            (true, _) => '━',
            (false, Tone::Series(i)) => SHADES[i as usize % 4],
            (false, _) => SHADES[0],
        };
        let track = inner.x + name_w + WF_DUR + 2;
        put(buf, track, y, &"·".repeat(bw as usize), dim());
        // The bar draws over the dim dots, so it must drop their DIM.
        let bright = |t: Tone| {
            Style::new()
                .fg(tone_color(t))
                .remove_modifier(Modifier::DIM)
        };
        let bx = track + offset;
        put(
            buf,
            bx,
            y,
            &glyph.to_string().repeat(len as usize),
            bright(tone),
        );
        if s.error {
            put(buf, bx + len, y, " ✕", bright(Tone::Error));
        }
    }
    if spans.len() > MAX_WF_SPANS {
        let more = format!("+{} more spans in -o json", spans.len() - MAX_WF_SPANS);
        put(buf, inner.x, inner.y + MAX_WF_SPANS as u16, &more, dim());
    }
}

fn share_value(v: f64) -> f64 {
    v.max(0.0)
}

fn render_share(buf: &mut Buffer, inner: Rect, items: &[(String, f64, Tone)], color: bool) {
    let total: f64 = items.iter().map(|i| share_value(i.1)).sum();
    if total <= 0.0 || !total.is_finite() {
        return;
    }
    let w = inner.width as f64;
    let mut acc = 0.0;
    let mut start = 0;
    for (i, (_, v, tone)) in items.iter().enumerate() {
        acc += share_value(*v);
        let end = (acc / total * w).round() as u16;
        let ch = if color { '█' } else { SHADES[i % 4] };
        for x in start..end {
            buf[(inner.x + x, inner.y)]
                .set_char(ch)
                .set_fg(tone_color(*tone));
        }
        start = end;
    }
}

fn render_bars(buf: &mut Buffer, inner: Rect, items: &[(String, f64)]) {
    let values: Vec<String> = items.iter().map(|(_, v)| grouped(&fmt_num(*v))).collect();
    let lw = items
        .iter()
        .map(|(l, _)| text_width(l) as u16)
        .max()
        .unwrap_or(0)
        .min(inner.width / 3);
    let vw = values
        .iter()
        .map(|v| text_width(v) as u16)
        .max()
        .unwrap_or(0)
        .min(inner.width.saturating_sub(lw + 1));
    let bw = inner.width.saturating_sub(lw + vw + 2);
    let max = items
        .iter()
        .map(|i| i.1)
        .filter(|v| v.is_finite())
        .fold(0.0, f64::max);
    for (i, ((label, v), value)) in items.iter().zip(&values).enumerate() {
        let y = inner.y + i as u16;
        buf.set_stringn(inner.x, y, fit(label, lw), lw as usize, Style::new());
        let len = if v.is_finite() && *v > 0.0 {
            ((v / max * bw as f64).round() as u16).max(1)
        } else {
            0
        };
        let tone = Tone::Rank(i.min(u8::MAX as usize) as u8);
        // 7/8 height leaves a thin gap between bar rows.
        let bar = "▇".repeat(len.min(bw) as usize);
        buf.set_stringn(
            inner.x + lw + 1,
            y,
            bar,
            bw as usize,
            Style::new().fg(tone_color(tone)),
        );
        let value = fit(value, vw);
        let x = inner.right().saturating_sub(text_width(&value) as u16);
        buf.set_stringn(x, y, value, (inner.right() - x) as usize, bold());
    }
}

fn render_heatmap(
    buf: &mut Buffer,
    inner: Rect,
    x_labels: &[String],
    row_labels: &[String],
    cells: &[Vec<f64>],
    color: bool,
) {
    let lw = row_labels
        .iter()
        .map(|l| text_width(l) as u16)
        .max()
        .unwrap_or(0)
        .min(inner.width / 3);
    let (x0, pw) = (inner.x + lw + 1, inner.width.saturating_sub(lw + 1));
    let ncols = cells.iter().map(Vec::len).max().unwrap_or(0);
    let cols = groups(ncols, pw as usize);
    // `max` drops NaN and negatives, which count as 0.
    let merged: Vec<Vec<f64>> = cells
        .iter()
        .map(|row| {
            cols.iter()
                .map(|g| {
                    g.clone()
                        .filter_map(|c| row.get(c))
                        .map(|v| v.max(0.0))
                        .sum()
                })
                .collect()
        })
        .collect();
    let max = merged.iter().flatten().copied().fold(0.0, f64::max);
    for (r, (label, row)) in row_labels.iter().zip(&merged).enumerate() {
        let y = inner.y + r as u16;
        let label = fit(label, lw);
        let x = inner.x + lw - text_width(&label) as u16;
        buf.set_stringn(x, y, label, (inner.x + lw - x) as usize, dim());
        for (c, &v) in row.iter().enumerate() {
            let t = if max > 0.0 { v / max } else { 0.0 };
            for x in stretch(c, cols.len(), pw) {
                let cell = &mut buf[(x0 + x, y)];
                if t <= 0.0 {
                    cell.set_char('·').set_style(dim());
                } else if color {
                    let (r, g, b) = heat((t * 5.0) as usize);
                    cell.set_char('█').set_fg(Color::Rgb(r, g, b));
                } else {
                    cell.set_char(HEAT_SHADES[((t * 4.0) as usize).min(3)]);
                }
            }
        }
    }
    let y = inner.y + row_labels.len() as u16;
    let span = if cols.is_empty() { 0 } else { pw };
    render_x_labels(buf, x0, y, span, pw, x_labels);
    let y = y + 2;
    let room = |x: u16| inner.right().saturating_sub(x) as usize;
    let (mut x, _) = buf.set_stringn(x0, y, "Less", room(x0), dim());
    let scale: Vec<(char, Color)> = if color {
        (0..5)
            .map(|i| {
                let (r, g, b) = heat(i);
                ('█', Color::Rgb(r, g, b))
            })
            .collect()
    } else {
        HEAT_SHADES.iter().map(|&c| (c, Color::Reset)).collect()
    };
    for (ch, fg) in scale {
        if x + 1 < inner.right() {
            buf[(x + 1, y)].set_char(ch).set_fg(fg);
        }
        x += 2;
    }
    buf.set_stringn(x + 1, y, "More", room(x + 1), dim());
}

fn color_code(out: &mut String, color: Color, level: ColorLevel, base: u8) {
    let _ = match (color, level) {
        (Color::Rgb(r, g, b), ColorLevel::TrueColor) => write!(out, "\x1b[{base};2;{r};{g};{b}m"),
        (Color::Rgb(r, g, b), _) => write!(out, "\x1b[{base};5;{}m", to_ansi256(r, g, b)),
        (Color::Indexed(n), _) => write!(out, "\x1b[{base};5;{n}m"),
        _ => Ok(()),
    };
}

fn buffer_to_ansi(buf: &Buffer, color: ColorLevel) -> String {
    let area = buf.area;
    let mut out = String::new();
    for y in area.top()..area.bottom() {
        let row: Vec<_> = (area.left()..area.right()).map(|x| &buf[(x, y)]).collect();
        let end = row
            .iter()
            .rposition(|c| c.symbol() != " " || c.bg != Color::Reset)
            .map_or(0, |i| i + 1);
        let plain = (Color::Reset, Color::Reset, Modifier::empty());
        let mut cur = plain;
        let mut skip: usize = 0;
        for cell in &row[..end] {
            if skip > 0 {
                skip -= 1;
                continue;
            }
            let style = (cell.fg, cell.bg, cell.modifier);
            if color != ColorLevel::None && style != cur {
                if cur != plain {
                    out.push_str("\x1b[0m");
                }
                if cell.modifier.contains(Modifier::BOLD) {
                    out.push_str("\x1b[1m");
                }
                if cell.modifier.contains(Modifier::DIM) {
                    out.push_str("\x1b[2m");
                }
                color_code(&mut out, cell.fg, color, 38);
                color_code(&mut out, cell.bg, color, 48);
                cur = style;
            }
            out.push_str(cell.symbol());
            // A wide character fills two cells; the buffer keeps a blank cell after it.
            skip = TextSpan::raw(cell.symbol()).width().saturating_sub(1);
        }
        if cur != plain {
            out.push_str("\x1b[0m");
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::visualize::view::{
        Cell, Column, Item, Language, QueryInfo, RangeInfo, Series, Tone, WfSpan, Widget,
    };

    fn opts(width: u16, color: ColorLevel) -> DrawOpts {
        DrawOpts {
            width,
            color,
            link: LinkMode::Plain,
        }
    }

    fn stat(title: &str, value: &str, tone: Tone) -> Item {
        Widget::Stat {
            title: title.into(),
            value: value.into(),
            tone,
            sub: Some("vs 1h ago".into()),
        }
        .into()
    }

    fn col(name: &str, width: u16, min_total_width: u16) -> Column {
        Column {
            name: name.into(),
            width,
            right: false,
            min_total_width,
            grow: false,
        }
    }

    fn table(rows: usize, total: Option<u64>) -> Item {
        let rows = (0..rows)
            .map(|i| {
                vec![
                    Cell {
                        text: format!("12:{i:02}:00"),
                        tone: None,
                        badge: false,
                    },
                    Cell {
                        text: "ERROR".into(),
                        tone: Some(Tone::Error),
                        badge: true,
                    },
                    Cell {
                        text: format!("row-{i} {}", "a very long log message ".repeat(8)),
                        tone: None,
                        badge: false,
                    },
                    Cell {
                        text: "checkout-service-with-a-long-name".into(),
                        tone: None,
                        badge: false,
                    },
                ]
            })
            .collect();
        Widget::Table {
            title: "Latest logs".into(),
            columns: vec![
                col("Time", 8, 0),
                col("Severity", 8, 0),
                col("Message", 40, 0),
                col("Wide", 20, 100),
            ],
            rows,
            total,
        }
        .into()
    }

    fn view(query: &str) -> View {
        View {
            title: "Logs".into(),
            subtitle: Some("2 profiles".into()),
            range: RangeInfo {
                start: "2026-12-16T10:00:00Z".into(),
                end: "2026-12-16T11:00:00Z".into(),
                label: "last 1h".into(),
            },
            query: Some(QueryInfo {
                language: Language::DataPrime,
                text: query.into(),
            }),
            widgets: vec![
                stat("Total", "1,204", Tone::Total),
                stat("Errors", "87", Tone::Error),
                stat("Warnings", "301", Tone::Warning),
                stat("Info", "816", Tone::Info),
                table(30, Some(95)),
                Widget::Placeholder {
                    title: "Trace map".into(),
                    reason: "The terminal cannot draw this widget.".into(),
                    url: Some("https://eu1.coralogix.com/#/tracing".into()),
                }
                .into(),
            ],
            footer: vec!["Data from profile ob.".into()],
            warnings: vec![],
            url: Some("https://eu1.coralogix.com/#/query-new/logs".into()),
        }
    }

    fn assert_fits(out: &str, width: usize) {
        for line in out.lines() {
            assert!(
                line.chars().count() <= width,
                "line wider than {width}: {line:?}"
            );
        }
    }

    #[test]
    fn no_line_wider_than_width() {
        let out = draw(
            &view("filter $m.severity == ERROR"),
            &opts(78, ColorLevel::None),
        );
        assert_fits(&out, 78);
        assert!(out.contains("Logs · 10:00 → 11:00 UTC (last 1h) · 2 profiles"));
        assert!(out.contains("DataPrime  filter $m.severity == ERROR"));
        assert!(out.contains("1,204"));
        assert!(out.contains("The terminal cannot draw this widget."));
        assert!(out.contains("Data from profile ob."));
        assert!(out
            .lines()
            .any(|l| l == "https://eu1.coralogix.com/#/query-new/logs"));
    }

    #[test]
    fn table_caps_at_20_rows_and_counts() {
        let out = draw(&view("x"), &opts(78, ColorLevel::None));
        assert_eq!(out.lines().filter(|l| l.contains("row-")).count(), 20);
        assert!(out.contains("20 of 95 rows"));
    }

    #[test]
    fn narrow_width_still_fits() {
        let out = draw(
            &view("filter $m.severity == ERROR"),
            &opts(50, ColorLevel::None),
        );
        assert_fits(&out, 50);
        assert!(out.contains("1,204") && out.contains("816"));
    }

    #[test]
    fn query_line_is_cut_and_single_line() {
        let query = format!("source logs\n| filter {}", "x".repeat(300));
        let out = draw(&view(&query), &opts(78, ColorLevel::None));
        let line = out
            .lines()
            .find(|l| l.starts_with("DataPrime  "))
            .expect("query line");
        assert!(line.starts_with("DataPrime  source logs | filter xxx"));
        assert!(line.ends_with('…'));
        assert_eq!(line.chars().count(), 78);
    }

    #[test]
    fn no_escape_codes_without_color() {
        let out = draw(&view("x"), &opts(78, ColorLevel::None));
        assert!(!out.contains('\x1b'));
    }

    #[test]
    fn truecolor_emits_rgb_escape() {
        let out = draw(&view("x"), &opts(78, ColorLevel::TrueColor));
        assert!(out.contains("\x1b[38;2;"));
        assert!(out.contains("\x1b[48;2;"), "badge background");
    }

    #[test]
    fn ansi256_emits_indexed_escape() {
        let out = draw(&view("x"), &opts(78, ColorLevel::Ansi256));
        assert!(out.contains("\x1b[38;5;"));
        assert!(!out.contains("\x1b[38;2;"));
    }

    #[test]
    fn hidden_column_below_min_width() {
        let has_wide = |w| {
            draw(&view("x"), &opts(w, ColorLevel::None))
                .lines()
                .any(|l| l.contains("Wide"))
        };
        assert!(!has_wide(78));
        assert!(has_wide(120));
    }

    #[test]
    fn section_draws_its_name() {
        let mut v = view("x");
        v.widgets = vec![Widget::Section {
            name: "Errors".into(),
        }
        .into()];
        let out = draw(&v, &opts(78, ColorLevel::None));
        assert!(out.contains("▾ Errors") && !out.contains("not drawn yet"));
    }

    fn one(widget: Widget) -> View {
        let mut v = view("x");
        v.widgets = vec![widget.into()];
        v.footer = vec![];
        v.url = None;
        v
    }

    fn series(name: &str, i: u8, points: Vec<Option<f64>>) -> Series {
        Series {
            name: name.into(),
            tone: Tone::Series(i),
            points,
            dashed: false,
        }
    }

    fn line(series: Vec<Series>) -> Widget {
        Widget::Line {
            title: "Volume".into(),
            x_labels: vec!["10:00".into(), "10:30".into(), "11:00".into()],
            unit: None,
            series,
        }
    }

    fn ramp(n: usize, k: f64) -> Vec<Option<f64>> {
        (0..n).map(|i| Some((i as f64 * k) % 17.0)).collect()
    }

    #[test]
    fn line_draws_steps_with_rounded_corners() {
        let points = [1.0, 1.0, 9.0, 9.0, 1.0, 1.0].map(Some).to_vec();
        for color in [ColorLevel::None, ColorLevel::TrueColor] {
            let out = strip(&draw(
                &one(line(vec![series("a", 0, points.clone())])),
                &opts(78, color),
            ));
            assert_fits(&out, 78);
            for c in ['─', '╯', '╭', '╮', '╰', '│', '┼', '┤'] {
                assert!(out.contains(c), "{color:?} {c}: {out}");
            }
            let up = out.lines().find(|l| l.contains('╭')).unwrap();
            let down = out.lines().find(|l| l.contains('╮')).unwrap();
            assert_eq!(up, down, "both top corners on the top row: {out}");
            assert!(!out.contains("* a"), "one series has no legend: {out}");
        }
    }

    #[test]
    fn line_dashed_uses_dashed_box_line_with_color() {
        let mut s = series("limit", 2, vec![Some(5.0); 60]);
        s.dashed = true;
        let w = line(vec![series("a", 0, vec![Some(9.0); 60]), s]);
        let out = strip(&draw(&one(w), &opts(78, ColorLevel::TrueColor)));
        assert!(out.contains("╌╌╌╌") && out.contains("────"), "{out}");
        assert!(out.contains("● a · ● limit"), "{out}");
    }

    #[test]
    fn line_uses_markers_without_color() {
        let w = line(vec![
            series("a", 0, ramp(60, 3.0)),
            series("b", 1, ramp(60, 5.0)),
        ]);
        let out = draw(&one(w), &opts(78, ColorLevel::None));
        assert_fits(&out, 78);
        assert!(out.contains('*') && out.contains('+'));
        assert!(out.contains("* a") && out.contains("+ b"));
    }

    #[test]
    fn line_dashed_uses_dashes_without_color() {
        let mut s = series("limit", 2, vec![Some(5.0); 60]);
        s.dashed = true;
        let w = line(vec![series("a", 0, ramp(60, 3.0)), s]);
        let out = draw(&one(w), &opts(78, ColorLevel::None));
        assert!(out.contains("- limit"));
        assert!(out.contains("----"));
    }

    #[test]
    fn line_all_zero_does_not_panic() {
        for color in [ColorLevel::None, ColorLevel::TrueColor] {
            let w = line(vec![series("a", 0, vec![Some(0.0); 60])]);
            let out = draw(&one(w), &opts(78, color));
            assert_fits(&strip(&out), 78);
        }
    }

    #[test]
    fn line_skips_nan() {
        for color in [ColorLevel::None, ColorLevel::TrueColor] {
            let w = line(vec![series("a", 0, vec![None, Some(f64::NAN)])]);
            draw(&one(w), &opts(78, color));
            let points = vec![Some(1.0), None, Some(f64::NAN), Some(1.0)];
            let out = strip(&draw(
                &one(line(vec![series("a", 0, points)])),
                &opts(78, color),
            ));
            let plotted = |c: char| c == '─';
            let row: Vec<char> = out
                .lines()
                .find(|l| l.chars().any(plotted))
                .unwrap()
                .chars()
                .collect();
            let first = row.iter().position(|&c| plotted(c)).unwrap();
            let last = row.iter().rposition(|&c| plotted(c)).unwrap();
            let gap = row[first..last].iter().filter(|&&c| c == ' ').count();
            assert!(
                gap >= 20,
                "{color:?} gap {gap}: {}",
                row.iter().collect::<String>()
            );
        }
    }

    #[test]
    fn nice_max_values() {
        assert_eq!(nice_max(341.0), 350.0);
        assert_eq!(nice_max(0.0), 1.0);
        assert_eq!(nice_max(7.2), 7.5);
        assert_eq!(nice_max(f64::NAN), 1.0);
        assert_eq!(nice_max(-3.0), 1.0);
    }

    #[test]
    fn bars_longest_is_full() {
        let w = Widget::Bars {
            title: "Top services".into(),
            items: vec![
                ("checkout".into(), 300.0),
                ("cart".into(), 150.0),
                ("ad".into(), 1.0),
            ],
        };
        let out = draw(&one(w), &opts(78, ColorLevel::None));
        assert_fits(&out, 78);
        // inner 76 - label 8 - value 3 - 2 gaps
        let bar_width = 76 - 8 - 3 - 2;
        let count = |name: &str| {
            let l = out.lines().find(|l| l.contains(name)).unwrap();
            l.chars().filter(|&c| c == '▇').count()
        };
        assert_eq!(count("checkout"), bar_width);
        assert_eq!(count("cart"), (bar_width as f64 / 2.0).round() as usize);
        assert_eq!(count(" ad "), 1);
        assert!(out.lines().any(|l| l.ends_with(" 300")), "{out}");
    }

    #[test]
    fn share_percentages() {
        let w = Widget::Share {
            title: "Severity share".into(),
            items: vec![
                ("info".into(), 52.08, Tone::Info),
                ("warning".into(), 40.63, Tone::Warning),
                ("error".into(), 7.29, Tone::Error),
            ],
        };
        let out = draw(&one(w), &opts(78, ColorLevel::None));
        assert_fits(&out, 78);
        assert!(out.contains("52.1%") && out.contains("40.6%") && out.contains("7.3%"));
    }

    #[test]
    fn histogram_stacks_in_order() {
        let w = Widget::Histogram {
            title: "Severity".into(),
            x_labels: vec!["10:00".into()],
            series: vec![
                ("warning".into(), Tone::Warning),
                ("error".into(), Tone::Error),
            ],
            columns: vec![vec![2.0, 2.0]],
        };
        let out = draw(&one(w), &opts(78, ColorLevel::TrueColor));
        let rows: Vec<&str> = out
            .lines()
            .filter(|l| l.contains('█') && !l.contains("warning"))
            .collect();
        assert_eq!(rows.len(), HIST_ROWS as usize);
        let warning = "\x1b[38;2;245;181;68m█";
        let error = "\x1b[38;2;240;82;90m█";
        assert!(
            rows[rows.len() - 1].contains(warning),
            "bottom row is series 0"
        );
        assert!(rows[0].contains(error), "top row is series 1");
    }

    #[test]
    fn heatmap_dots_empty_cells_and_explains_levels() {
        let w = Widget::Heatmap {
            title: "Latency".into(),
            x_labels: vec!["10:00".into(), "11:00".into()],
            row_labels: vec!["fast".into(), "slow".into()],
            cells: vec![vec![0.0, 1.0, 2.0], vec![4.0, 0.0, f64::NAN]],
        };
        let out = draw(&one(w.clone()), &opts(78, ColorLevel::None));
        assert_fits(&out, 78);
        let row = |name: &str| out.lines().find(|l| l.contains(name)).unwrap().to_string();
        // 71 plot columns split as 23, 24 and 24; empty cells are dots.
        let run = |c: &str, n: usize| c.repeat(n);
        assert_eq!(
            row("slow"),
            format!("  slow {}{}", run("█", 23), run("·", 48))
        );
        assert_eq!(
            row("fast"),
            format!("  fast {}{}{}", run("·", 23), run("▒", 24), run("▓", 24))
        );
        let lines: Vec<&str> = out.lines().collect();
        let legend = lines.iter().position(|l| l.contains("Less")).unwrap();
        assert_eq!(lines[legend], "       Less ░ ▒ ▓ █ More", "{out}");
        assert_eq!(lines[legend - 1], "", "blank line above the legend");
        let color = strip(&draw(&one(w), &opts(78, ColorLevel::TrueColor)));
        assert!(
            color.contains("Less █ █ █ █ █ More") && color.contains('·'),
            "{color}"
        );
    }

    #[test]
    fn charts_fit_narrow_widths() {
        let widgets = vec![
            line(vec![series("a", 0, ramp(60, 3.0))]),
            Widget::Bars {
                title: "b".into(),
                items: vec![("a-very-long-label-for-a-bar".into(), 3.0)],
            },
            Widget::Heatmap {
                title: "h".into(),
                x_labels: vec![],
                row_labels: vec!["a-very-long-row-label".into()],
                cells: vec![vec![1.0; 200]],
            },
            Widget::Histogram {
                title: "h".into(),
                x_labels: vec![],
                series: vec![("a".into(), Tone::Info)],
                columns: vec![vec![1.0]; 200],
            },
        ];
        for w in widgets {
            for width in [4, 12, 30, 78] {
                let out = draw(&one(w.clone()), &opts(width, ColorLevel::None));
                assert_fits(&out, width as usize);
            }
        }
    }

    fn strip(s: &str) -> String {
        let mut out = String::new();
        let mut esc = false;
        for c in s.chars() {
            match (esc, c) {
                (false, '\x1b') => esc = true,
                (true, 'm') => esc = false,
                (true, _) => {}
                (false, c) => out.push(c),
            }
        }
        out
    }

    #[test]
    fn wide_text_stays_inside_width() {
        let mut v = view("x");
        v.widgets.insert(
            0,
            stat("Errors", "エラー😀エラー😀エラー😀エラー😀", Tone::Error),
        );
        if let Widget::Table { rows, .. } = &mut v.widgets[5].widget {
            rows[0][2].text = "日本語のログメッセージ😀".repeat(10);
        }
        let out = draw(&v, &opts(78, ColorLevel::None));
        for line in out.lines() {
            assert!(TextSpan::raw(line).width() <= 78, "too wide: {line:?}");
        }
        assert!(out.contains("日本語"));
    }

    #[test]
    fn escaped_lines_reset_and_have_no_trailing_space() {
        let mut v = view("x");
        v.widgets
            .push(line(vec![series("a", 0, ramp(60, 3.0))]).into());
        let out = draw(&v, &opts(78, ColorLevel::TrueColor));
        for line in out.lines().filter(|l| l.contains('\x1b')) {
            let last = line.rfind('\x1b').unwrap();
            assert!(line[last..].starts_with("\x1b[0m"), "no reset: {line:?}");
            assert!(!line.trim_end_matches("\x1b[0m").ends_with(' '), "{line:?}");
        }
    }

    #[test]
    fn stat_tiles_differ_by_at_most_one() {
        let mut v = view("x");
        v.widgets.truncate(4);
        let out = draw(&v, &opts(79, ColorLevel::None));
        let titles = out.lines().find(|l| l.contains("Total")).unwrap();
        let starts: Vec<usize> = ["Total", "Errors", "Warnings", "Info"]
            .iter()
            .map(|t| titles.find(t).unwrap())
            .collect();
        // 79 columns: tiles of 20, 20, 20 and 19, each title indented by 2.
        assert_eq!(starts, [2, 22, 42, 62], "{out}");
        let values = out.lines().find(|l| l.contains("1,204")).unwrap();
        assert!(values.starts_with("  1,204"), "value left-aligned: {out}");
    }

    fn last_label_end_and_last_data_col(out: &str, label: &str) -> (usize, usize) {
        let label_row = out.lines().rfind(|l| l.contains(label)).unwrap();
        let start = label_row.find(label).unwrap();
        let end = label_row[..start].chars().count() + label.chars().count() - 1;
        let data = out
            .lines()
            .filter_map(|l| {
                l.chars()
                    .collect::<Vec<_>>()
                    .iter()
                    .rposition(|&c| c == '█')
            })
            .max()
            .unwrap();
        (end, data)
    }

    #[test]
    fn histogram_labels_end_at_last_bucket() {
        let w = Widget::Histogram {
            title: "h".into(),
            x_labels: vec!["10:00".into(), "10:30".into(), "11:00".into()],
            series: vec![("a".into(), Tone::Info)],
            columns: vec![vec![1.0]; 60],
        };
        let out = draw(&one(w), &opts(78, ColorLevel::None));
        let (end, data) = last_label_end_and_last_data_col(&out, "11:00");
        assert_eq!(end, data, "{out}");
    }

    #[test]
    fn histogram_stretches_few_buckets_to_the_plot_width() {
        let labels = (0..36)
            .map(|i| {
                if i % 7 == 0 {
                    format!("{:02}:00", i / 6)
                } else {
                    String::new()
                }
            })
            .collect();
        let w = Widget::Histogram {
            title: "h".into(),
            x_labels: labels,
            series: vec![("a".into(), Tone::Info)],
            columns: vec![vec![1.0]; 36],
        };
        let out = draw(&one(w), &opts(100, ColorLevel::None));
        assert_fits(&out, 100);
        let (_, data) = last_label_end_and_last_data_col(&out, "05:00");
        // 100 columns minus the indent: the plot ends at column 99.
        assert!(data >= 95, "bars end at {data}:\n{out}");
        let label_row = out.lines().find(|l| l.contains("05:00")).unwrap();
        assert!(label_row.matches(':').count() >= 3, "{label_row}");
    }

    #[test]
    fn view_warnings_draw_one_line_each() {
        let mut v = one(Widget::Section { name: "s".into() });
        v.warnings = vec![
            serde_json::json!("too many rows"),
            serde_json::json!({"b": 2}),
            serde_json::json!({"timeRangeWarning": {"warningMessage": "adjusted", "startDate": "2026-01-01T00:00:00Z"}}),
        ];
        let out = draw(&v, &opts(78, ColorLevel::None));
        assert!(out.contains("query warning: too many rows"), "{out}");
        assert!(out.contains("query warning: {\"b\":2}"), "{out}");
        assert!(out.contains("query warning: adjusted"), "{out}");
        assert!(!draw(
            &one(Widget::Section { name: "s".into() }),
            &opts(78, ColorLevel::None)
        )
        .contains("query warning"));
    }

    #[test]
    fn heatmap_row_labels_are_right_aligned_and_dim() {
        let w = Widget::Heatmap {
            title: "h".into(),
            x_labels: vec![],
            row_labels: vec!["+Inf".into(), "5".into()],
            cells: vec![vec![1.0], vec![0.0]],
        };
        let out = draw(&one(w.clone()), &opts(40, ColorLevel::None));
        assert!(out.lines().any(|l| l.starts_with("     5 ·")), "{out}");
        let color = draw(&one(w), &opts(40, ColorLevel::TrueColor));
        assert!(color.contains("\x1b[2m+Inf"), "{color:?}");
    }

    #[test]
    fn heatmap_labels_end_at_last_column() {
        let w = Widget::Heatmap {
            title: "h".into(),
            x_labels: vec!["10:00".into(), "10:30".into(), "11:00".into()],
            row_labels: vec!["a".into()],
            cells: vec![vec![1.0; 60]],
        };
        let out = draw(&one(w), &opts(78, ColorLevel::None));
        let (end, data) = last_label_end_and_last_data_col(&out, "11:00");
        assert_eq!(end, data, "{out}");
    }

    #[test]
    fn bars_tiny_width_does_not_panic() {
        for width in [4, 10] {
            let w = Widget::Bars {
                title: "b".into(),
                items: vec![("checkout".into(), 341.0)],
            };
            let out = draw(&one(w), &opts(width, ColorLevel::None));
            assert_fits(&out, width as usize);
        }
    }

    #[test]
    fn bars_negative_value_has_no_bar() {
        let w = Widget::Bars {
            title: "b".into(),
            items: vec![("up".into(), 10.0), ("down".into(), -5.0)],
        };
        let out = draw(&one(w), &opts(78, ColorLevel::None));
        let row = out.lines().find(|l| l.contains("down")).unwrap();
        assert!(!row.contains('▇'), "{row}");
        assert!(row.contains("-5"));
    }

    fn wf(n: usize, error_at: Option<usize>) -> Widget {
        let spans = (0..n)
            .map(|i| WfSpan {
                depth: (i % 4) as u16,
                name: format!("span-{i} {}", "with a long operation name ".repeat(3)),
                start_us: i as u64 * 1_000,
                duration_us: 5_000,
                error: error_at == Some(i),
                tone: Tone::Series((i % 2) as u8),
            })
            .collect();
        Widget::Waterfall {
            title: "Waterfall".into(),
            spans,
            legend: vec![
                ("frontend".into(), Tone::Series(0)),
                ("checkout".into(), Tone::Series(1)),
            ],
        }
    }

    #[test]
    fn waterfall_marks_errors() {
        let out = draw(&one(wf(3, Some(1))), &opts(78, ColorLevel::None));
        let row = out.lines().find(|l| l.contains("span-1")).unwrap();
        assert!(row.contains("▓ ✕"), "{out}");
        assert_eq!(out.matches('✕').count(), 1, "{out}");
        assert!(out.contains("█ frontend") && out.contains("▓ checkout"));
        assert!(out.contains("└ span-1") && out.contains("5ms"), "{out}");
        let color = draw(&one(wf(3, Some(1))), &opts(78, ColorLevel::TrueColor));
        assert!(color.contains("\x1b[38;2;240;82;90m━"), "red error bar");
    }

    #[test]
    fn waterfall_fits_width() {
        for width in [78, 50] {
            let out = draw(&one(wf(6, Some(5))), &opts(width, ColorLevel::None));
            assert_fits(&out, width as usize);
            let bar = |l: &&str| l.contains('█') || l.contains('▓');
            assert_eq!(out.lines().filter(bar).count(), 6 + 1);
            assert!(out.contains('✕'), "{out}");
        }
    }

    #[test]
    fn waterfall_dots_fill_the_bar_track() {
        for color in [ColorLevel::None, ColorLevel::TrueColor] {
            let raw = draw(&one(wf(3, Some(2))), &opts(78, color));
            assert!(
                !raw.contains("\x1b[2m\x1b[38;2;"),
                "bar is not dim: {raw:?}"
            );
            let out = strip(&raw);
            let row = |name: &str| out.lines().find(|l| l.contains(name)).unwrap().to_string();
            let bar = |shade: &'static str| {
                if color == ColorLevel::None {
                    shade
                } else {
                    "━"
                }
            };
            // 7ms over a 26-column track: span-1 starts at column 4 and fills 19.
            let track = format!("{}{}{}", "·".repeat(4), bar("▓").repeat(19), "·".repeat(3));
            assert!(row("span-1").ends_with(&track), "{color:?}: {out}");
            let error = row("span-2");
            assert!(
                error.ends_with(&format!("·{} ✕", bar("█").repeat(19))),
                "{out}"
            );
            assert!(error.starts_with("      └ span-2"), "{out}");
        }
    }

    #[test]
    fn table_has_no_frame_and_uses_the_full_width() {
        for width in [78, 140] {
            let out = draw(&view("x"), &opts(width, ColorLevel::None));
            assert_fits(&out, width as usize);
            assert!(!out.contains(['┌', '│', '└']), "{out}");
            let header = out.lines().find(|l| l.contains("Severity")).unwrap();
            assert!(header.starts_with("  Time"), "{header}");
            let row = out.lines().find(|l| l.contains("row-0")).unwrap();
            if width == 78 {
                assert_eq!(row.chars().count(), 78, "message fills the row: {row}");
            } else {
                assert!(row.ends_with("checkout-service-with-a-long-name"), "{row}");
            }
        }
    }

    #[test]
    fn a_last_number_column_stays_next_to_its_numbers() {
        let cell = |text: &str| Cell {
            text: text.into(),
            tone: None,
            badge: false,
        };
        let right = |name: &str, width: u16| Column {
            right: true,
            ..col(name, width, 0)
        };
        let out = draw(
            &one(Widget::Table {
                title: "Results".into(),
                columns: vec![col("svc", 3, 0), right("spans", 7), right("max_ms", 6)],
                rows: vec![vec![cell("cart"), cell("704512"), cell("500")]],
                total: None,
            }),
            &opts(100, ColorLevel::None),
        );
        let row = out.lines().find(|l| l.contains("704,512")).unwrap();
        assert!(row.trim_end().ends_with("704,512     500"), "{row}");
    }

    #[test]
    fn waterfall_caps_at_40_spans() {
        let out = draw(&one(wf(45, None)), &opts(100, ColorLevel::None));
        assert_eq!(out.lines().filter(|l| l.contains("span-")).count(), 40);
        assert!(out.contains("+5 more spans in -o json"), "{out}");
    }

    #[test]
    fn fmt_us_picks_unit() {
        assert_eq!(fmt_us(885), "885µs");
        assert_eq!(fmt_us(9_730), "9.73ms");
        assert_eq!(fmt_us(45_400), "45.4ms");
        assert_eq!(fmt_us(59_850), "59.85ms");
        assert_eq!(fmt_us(2_840_000), "2.84s");
        assert_eq!(fmt_us(250_000_000), "4m 10s");
        assert_eq!(fmt_us(999_994), "999.99ms");
        assert_eq!(fmt_us(999_996), "1s");
        assert_eq!(fmt_us(999_600), "999.6ms");
        assert_eq!(fmt_us(60_000_000), "1m 0s");
        assert_eq!(fmt_us(59_999_999), "1m 0s");
        assert_eq!(fmt_us(59_994_000), "59.99s");
        assert_eq!(fmt_us(119_600_000), "2m 0s");
    }

    #[test]
    fn blank_lines_split_header_widgets_and_link() {
        let mut v = view("x");
        v.widgets.truncate(5);
        let out = draw(&v, &opts(100, ColorLevel::None));
        let lines: Vec<&str> = out.lines().collect();
        assert!(lines[1].starts_with("DataPrime  "), "{out}");
        assert_eq!(lines[2], "", "{out}");
        assert!(lines[3].starts_with("  Total"), "{out}");
        let table_top = lines.iter().position(|l| *l == "  Latest logs");
        let table_top = table_top.expect("table title");
        assert_eq!(lines[table_top - 1], "", "{out}");
        assert!(lines[table_top + 1].starts_with("  Time"), "{out}");
        let footer = lines
            .iter()
            .position(|l| *l == "Data from profile ob.")
            .unwrap();
        assert!(lines[footer - 1].contains("20 of 95 rows"), "{out}");
        assert!(!out.contains(['┌', '┐', '└', '┘', '│']), "no frames: {out}");
        assert_eq!(lines[footer + 1], "", "{out}");
        assert_eq!(
            lines[footer + 2],
            "https://eu1.coralogix.com/#/query-new/logs"
        );
        assert_eq!(lines.len(), footer + 3, "{out}");
    }

    #[test]
    fn bars_round_to_whole_cells_with_gap_glyph() {
        let w = Widget::Bars {
            title: "b".into(),
            items: vec![
                ("big".into(), 4120.0),
                ("tiny".into(), 1.0),
                ("none".into(), 0.0),
            ],
        };
        let out = draw(&one(w), &opts(78, ColorLevel::None));
        let row = |name: &str| out.lines().find(|l| l.contains(name)).unwrap().to_string();
        assert!(!out.contains('█'), "{out}");
        assert_eq!(row("tiny").matches('▇').count(), 1, "{out}");
        assert_eq!(row("none").matches('▇').count(), 0, "{out}");
        assert!(row("big").ends_with(" 4,120"), "{out}");
    }

    #[test]
    fn stat_values_and_numeric_cells_get_thousands_separators() {
        let mut v = one(Widget::Stat {
            title: "Total".into(),
            value: "839527".into(),
            tone: Tone::Total,
            sub: None,
        });
        let mut right = col("Count", 10, 0);
        right.right = true;
        let cell = |t: &str| Cell {
            text: t.into(),
            tone: None,
            badge: false,
        };
        v.widgets.push(
            Widget::Table {
                title: "t".into(),
                columns: vec![col("Id", 14, 0), right],
                rows: vec![vec![cell("123456789012"), cell("4120.5")]],
                total: None,
            }
            .into(),
        );
        let out = draw(&v, &opts(78, ColorLevel::None));
        assert!(out.contains("839,527"), "{out}");
        assert!(
            out.contains("4,120.5") && out.contains("123456789012"),
            "{out}"
        );
    }

    #[test]
    fn grouped_numbers() {
        assert_eq!(grouped("4120"), "4,120");
        assert_eq!(grouped("-1234567.25"), "-1,234,567.25");
        assert_eq!(grouped("999"), "999");
        assert_eq!(grouped("12ms"), "12ms");
        assert_eq!(grouped("1,204"), "1,204");
        assert_eq!(grouped("1e9"), "1e9");
        assert_eq!(grouped("00123"), "00123");
        assert_eq!(grouped("0.5"), "0.5");
    }

    #[test]
    fn line_draws_negative_values_below_zero() {
        let points = (0..=10).map(|i| Some(i as f64 - 5.0)).collect();
        let out = draw(
            &one(line(vec![series("a", 0, points)])),
            &opts(78, ColorLevel::None),
        );
        let lines: Vec<&str> = out.lines().collect();
        let zero = lines
            .iter()
            .position(|l| l.trim_start().starts_with("0 ┼"))
            .expect("zero row");
        assert!(lines[zero].contains("──"), "zero baseline: {out}");
        assert!(lines.iter().any(|l| l.contains("-4 ┤")), "{out}");
        let plotted = |l: &&str| l.contains('╭') || l.contains('╯');
        assert!(lines[zero + 1..zero + 6].iter().any(plotted), "{out}");
        assert!(lines[..zero].iter().any(plotted), "{out}");
    }

    #[test]
    fn small_tick_labels_differ() {
        assert_eq!(tick_labels(&[0.002, 0.001, 0.0]), ["0.002", "0.001", "0"]);
        assert_eq!(tick_labels(&[100.0, 50.0, 0.0]), ["100", "50", "0"]);
        assert_eq!(
            tick_labels(&[0.00002, 0.00001, 0.0]),
            ["0.00002", "0.00001", "0"]
        );
        assert_eq!(
            tick_labels(&[2000.0, 1234.6, 0.0014]),
            ["2,000", "1,235", "0.0014"]
        );
        let w = Widget::Line {
            title: "t".into(),
            x_labels: vec![],
            unit: None,
            series: vec![series("a", 0, vec![Some(0.0), Some(0.007)])],
        };
        let out = draw(&one(w), &opts(78, ColorLevel::None));
        assert!(
            out.contains("0.0014 ┤") && out.contains("0.0028 ┤"),
            "{out}"
        );
        let w = Widget::Line {
            title: "t".into(),
            x_labels: vec![],
            unit: Some("s".into()),
            series: vec![series("a", 0, vec![Some(0.0), Some(0.0013)])],
        };
        let out = draw(&one(w), &opts(78, ColorLevel::None));
        assert!(out.contains("0.001") && !out.contains(" 0 s"), "{out}");
    }

    #[test]
    fn waterfall_without_color_shades_services() {
        let out = draw(&one(wf(2, None)), &opts(78, ColorLevel::None));
        let row = |name: &str| out.lines().find(|l| l.contains(name)).unwrap().to_string();
        assert!(
            row("span-0").contains('█') && !row("span-0").contains('━'),
            "{out}"
        );
        assert!(row("span-1").contains('▓'), "{out}");
        assert!(
            out.contains("█ frontend") && out.contains("▓ checkout"),
            "{out}"
        );
        let color = draw(&one(wf(2, None)), &opts(78, ColorLevel::TrueColor));
        assert!(
            color.contains('━') && color.contains("●\x1b[0m \x1b[2mfrontend"),
            "{color}"
        );
    }

    #[test]
    fn zero_duration_span_gets_one_cell() {
        let w = Widget::Waterfall {
            title: "w".into(),
            spans: vec![
                WfSpan {
                    depth: 0,
                    name: "root".into(),
                    start_us: 0,
                    duration_us: 1_000,
                    error: false,
                    tone: Tone::Series(0),
                },
                WfSpan {
                    depth: 1,
                    name: "instant".into(),
                    start_us: u64::MAX,
                    duration_us: 0,
                    error: false,
                    tone: Tone::Series(1),
                },
            ],
            legend: vec![],
        };
        let out = draw(&one(w), &opts(78, ColorLevel::None));
        let row = out.lines().find(|l| l.contains("instant")).unwrap();
        assert_eq!(row.matches('▓').count(), 1, "{out}");
    }

    #[test]
    fn drawn_glyphs_are_safe_for_all_terminals() {
        let allowed = |c: char| {
            c.is_ascii()
                || ('\u{2500}'..='\u{257F}').contains(&c)
                || ('\u{2580}'..='\u{259F}').contains(&c)
                || "→←↗✕·…µ●▲▾".contains(c)
        };
        let mut v = view("x");
        v.widgets.extend([
            line(vec![series("a", 0, ramp(60, 3.0))]).into(),
            Widget::Share {
                title: "s".into(),
                items: vec![
                    ("a".into(), 1.0, Tone::Info),
                    ("b".into(), 2.0, Tone::Error),
                ],
            }
            .into(),
            Widget::Histogram {
                title: "h".into(),
                x_labels: vec![],
                series: vec![("a".into(), Tone::Info)],
                columns: vec![vec![1.0]; 10],
            }
            .into(),
            wf(3, Some(1)).into(),
            line(vec![
                series("a", 0, ramp(60, 3.0)),
                series("b", 1, ramp(60, 5.0)),
            ])
            .into(),
            Widget::Heatmap {
                title: "h".into(),
                x_labels: vec![],
                row_labels: vec!["a".into()],
                cells: vec![vec![0.0, 1.0]],
            }
            .into(),
            Widget::Section { name: "s".into() }.into(),
        ]);
        for color in [ColorLevel::None, ColorLevel::Ansi256] {
            let out = strip(&draw(&v, &opts(100, color)));
            let bad: String = out.chars().filter(|&c| !allowed(c)).collect();
            assert!(bad.is_empty(), "{color:?}: {bad:?}");
        }
    }

    #[test]
    fn data_is_bold_and_chrome_dim() {
        let mut v = one(Widget::Stat {
            title: "total".into(),
            value: "5".into(),
            tone: Tone::Total,
            sub: None,
        });
        v.widgets.extend([
            Widget::Bars {
                title: "b".into(),
                items: vec![("cart".into(), 4120.0)],
            }
            .into(),
            table(1, None),
            Widget::Placeholder {
                title: "Results".into(),
                reason: "No data in this time range.".into(),
                url: None,
            }
            .into(),
            line(vec![
                series("a", 0, ramp(10, 1.0)),
                series("b", 1, ramp(10, 2.0)),
            ])
            .into(),
        ]);
        let out = draw(&v, &opts(100, ColorLevel::TrueColor));
        for data in ["5", "4,120", "12:00:00", "No data in this time range."] {
            assert!(out.contains(&format!("\x1b[1m{data}")), "{data}: {out:?}");
        }
        assert!(out.contains("\x1b[2mTime"), "header row is dim");
        assert!(
            out.contains("\x1b[2ma\x1b[0m"),
            "legend text is dim: {out:?}"
        );
        assert!(
            out.contains("\x1b[48;2;240;82;90m"),
            "severity badge keeps its colour"
        );
    }

    #[test]
    fn single_series_line_uses_default_foreground() {
        let mut s = series("a", 0, ramp(60, 3.0));
        s.tone = Tone::Total;
        let out = draw(&one(line(vec![s])), &opts(78, ColorLevel::TrueColor));
        assert!(strip(&out).contains('─'), "{out}");
        assert!(!out.contains("\x1b[38;2;"), "{out:?}");
        let multi = draw(
            &one(line(vec![
                series("a", 0, ramp(60, 3.0)),
                series("b", 1, ramp(60, 5.0)),
            ])),
            &opts(78, ColorLevel::TrueColor),
        );
        assert!(multi.contains("\x1b[38;2;110;159;255m"), "palette kept");
    }

    #[test]
    fn header_shows_dates_for_long_or_cross_day_ranges() {
        let range = |start: &str, end: &str, label: &str| RangeInfo {
            start: start.into(),
            end: end.into(),
            label: label.into(),
        };
        assert_eq!(
            header_line(
                "Logs",
                &range("2026-12-15T11:38:00Z", "2026-12-16T11:38:00Z", "last 24h"),
                None
            ),
            "Logs · Dec 15 11:38 → Dec 16 11:38 UTC (last 24h)"
        );
        assert_eq!(
            header_line(
                "Logs",
                &range("2026-12-15T23:30:00Z", "2026-12-16T00:30:00Z", "last 1h"),
                None
            ),
            "Logs · Dec 15 23:30 → Dec 16 00:30 UTC (last 1h)"
        );
        assert_eq!(
            header_line(
                "Logs",
                &range("2026-12-16T10:00:00Z", "2026-12-16T11:00:00Z", "last 1h"),
                None
            ),
            "Logs · 10:00 → 11:00 UTC (last 1h)"
        );
    }

    #[test]
    fn wide_stat_falls_back_to_compact() {
        let stat = |value: &str| {
            one(Widget::Stat {
                title: "t".into(),
                value: value.into(),
                tone: Tone::Total,
                sub: None,
            })
        };
        let out = draw(&stat("1500000000"), &opts(14, ColorLevel::None));
        assert!(out.contains("1.5B") && !out.contains("1,500"), "{out}");
        let out = draw(&stat("1500000000"), &opts(40, ColorLevel::None));
        assert!(out.contains("1,500,000,000"), "{out}");
    }

    #[test]
    fn small_numbers_keep_three_significant_figures() {
        assert_eq!(fmt_num(0.004), "0.004");
        assert_eq!(fmt_num(-0.0123456), "-0.0123");
        assert_eq!(fmt_num(0.5), "0.5");
        assert_eq!(fmt_num(12.345), "12.35");
        assert_eq!(fmt_num(0.0), "0");
        assert_eq!(compact(0.004), "0.004");
    }

    #[test]
    fn compact_numbers() {
        assert_eq!(compact(11380.0), "11.38K");
        assert_eq!(compact(999_999.0), "1M");
        assert_eq!(compact(-1500.0), "-1.5K");
        assert_eq!(compact(1.5e9), "1.5B");
    }

    fn card(lines: Vec<Vec<CardSpan>>) -> Widget {
        Widget::Card {
            title: "Case X".into(),
            lines,
        }
    }

    fn cs(text: &str, tone: Option<Tone>, bold: bool) -> CardSpan {
        CardSpan {
            text: text.into(),
            tone,
            bold,
            badge: false,
        }
    }

    #[test]
    fn card_fits_width() {
        let long = "w".repeat(200);
        let w = card(vec![
            vec![cs(&long, None, true)],
            vec![
                cs("● Open", Some(Tone::Warning), true),
                cs(&long, None, false),
            ],
        ]);
        for width in [40, 78] {
            let out = draw(&one(w.clone()), &opts(width, ColorLevel::None));
            assert_fits(&out, width as usize);
            assert!(out.contains("● Open"), "{out}");
        }
    }

    #[test]
    fn card_draws_one_row_per_line_and_tones_spans() {
        let w = card(vec![
            vec![cs("title", None, true)],
            vec![cs("● Open", Some(Tone::Warning), true)],
        ]);
        let plain = draw(&one(w.clone()), &opts(60, ColorLevel::None));
        let rows: Vec<&str> = plain.lines().skip(2).filter(|l| !l.is_empty()).collect();
        assert_eq!(rows.len(), 3, "{plain}");
        assert!(rows[1].contains("title") && rows[2].contains("● Open"));
        let coloured = draw(&one(w), &opts(60, ColorLevel::TrueColor));
        assert!(coloured.contains("38;2;245;181;68"), "{coloured:?}");
    }

    #[test]
    fn section_is_one_bold_line_without_a_box() {
        let out = draw(
            &one(Widget::Section {
                name: "Alert".into(),
            }),
            &opts(60, ColorLevel::None),
        );
        let rows: Vec<&str> = out.lines().skip(2).filter(|l| !l.is_empty()).collect();
        assert_eq!(rows, ["▾ Alert"], "{out}");
    }
}
