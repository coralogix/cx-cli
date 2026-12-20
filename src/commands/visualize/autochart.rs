use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde_json::Value;

use super::draw::{fmt_num, grouped};
use super::range::TimeRange;
use super::view::{Cell, Column, Series, Tone, Widget};

const MAX_GROUPS: usize = 8;
const MAX_BARS: usize = 10;
const MAX_ROWS: usize = 20;

#[derive(PartialEq, Clone, Copy)]
enum Kind {
    Time,
    Num,
    Str,
}

pub(super) fn parse_time(v: &Value) -> Option<DateTime<Utc>> {
    match v {
        Value::String(s) => DateTime::parse_from_rfc3339(s).ok().map(Into::into),
        Value::Number(n) => {
            let f = n.as_f64()?;
            let ms = if f >= 1e18 {
                f / 1e6
            } else if f >= 1e15 {
                f / 1e3
            } else if f >= 1e12 {
                f
            } else {
                return None;
            };
            DateTime::from_timestamp_millis(ms as i64)
        }
        _ => None,
    }
}

/// Rejects big plain numbers (bytes, ns durations) that only look like epochs.
fn near(t: DateTime<Utc>, range: &TimeRange) -> bool {
    let day = chrono::Duration::days(1);
    t >= range.start - day && t <= range.end + day
}

fn kind_of(rows: &[Value], key: &str, range: &TimeRange) -> Kind {
    let vals: Vec<&Value> = rows
        .iter()
        .filter_map(|r| r.get(key))
        .filter(|v| !v.is_null())
        .collect();
    if vals.is_empty() {
        Kind::Str
    } else if vals
        .iter()
        .all(|v| parse_time(v).is_some_and(|t| near(t, range)))
    {
        Kind::Time
    } else if vals.iter().all(|v| v.is_number()) {
        Kind::Num
    } else {
        Kind::Str
    }
}

fn text(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) if n.is_f64() => num_plain(n.as_f64().unwrap_or_default()),
        Some(Value::Number(n)) => n.to_string(),
        Some(other) => other.to_string(),
    }
}

fn num_plain(f: f64) -> String {
    if f.fract() == 0.0 && f.abs() < 1e15 {
        format!("{}", f as i64)
    } else {
        fmt_num(f)
    }
}

pub(super) fn x_labels(times: &[DateTime<Utc>], range: &TimeRange) -> Vec<String> {
    let fmt = if range.end - range.start <= chrono::Duration::days(1) {
        "%H:%M"
    } else {
        "%b %-d"
    };
    let step = times.len().div_ceil(6).max(1);
    times
        .iter()
        .enumerate()
        .map(|(i, t)| {
            if i % step == 0 {
                t.format(fmt).to_string()
            } else {
                String::new()
            }
        })
        .collect()
}

const MAX_POINTS: i64 = 2000;

/// The data's times, with empty buckets put back so that the axis keeps equal time steps.
fn time_axis(mut times: Vec<DateTime<Utc>>) -> Vec<DateTime<Utc>> {
    times.sort();
    times.dedup();
    let Some(step) = times.windows(2).map(|w| w[1] - w[0]).min() else {
        return times;
    };
    let first = times[0];
    let (Some(step_ns), Some(span_ns)) = (
        step.num_nanoseconds(),
        (times[times.len() - 1] - first).num_nanoseconds(),
    ) else {
        return times;
    };
    let count = span_ns / step_ns + 1;
    // Times that are not on one grid (no roundTime) keep their own spacing.
    if count > MAX_POINTS
        || times.iter().any(|t| {
            (*t - first)
                .num_nanoseconds()
                .is_none_or(|d| d % step_ns != 0)
        })
    {
        return times;
    }
    (0..count).map(|i| first + step * i as i32).collect()
}

type Named = (String, Vec<Option<f64>>);

/// The line, the number of groups not drawn, and the note on buckets that the range cuts.
/// None when two rows fall on the same series and time: a sum of them is not the query's number.
fn line(
    title: &str,
    rows: &[Value],
    range: &TimeRange,
    time: &str,
    nums: &[&str],
    group: Option<&str>,
) -> Option<(Widget, usize, Option<&'static str>)> {
    let times = time_axis(
        rows.iter()
            .filter_map(|r| r.get(time).and_then(parse_time))
            .collect(),
    );
    let idx: BTreeMap<_, _> = times.iter().enumerate().map(|(i, t)| (*t, i)).collect();

    let fill = |name: String, num: &str, pick: &dyn Fn(&Value) -> bool| {
        let mut pts: Vec<Option<f64>> = vec![None; times.len()];
        for r in rows.iter().filter(|r| pick(r)) {
            let (Some(t), Some(v)) = (
                r.get(time).and_then(parse_time),
                r.get(num).and_then(Value::as_f64),
            ) else {
                continue;
            };
            if pts[idx[&t]].replace(v).is_some() {
                return None;
            }
        }
        Some((name, pts))
    };
    let (named, hidden): (Vec<Named>, usize) = match group {
        None => (
            nums.iter()
                .map(|n| fill((*n).into(), n, &|_| true))
                .collect::<Option<_>>()?,
            0,
        ),
        Some(g) => {
            // The ranking only picks which groups to draw; its sum is not drawn.
            let mut totals: BTreeMap<String, f64> = BTreeMap::new();
            for r in rows {
                *totals.entry(text(r.get(g))).or_default() +=
                    r.get(nums[0]).and_then(Value::as_f64).unwrap_or(0.0);
            }
            let mut ranked: Vec<_> = totals.into_iter().collect();
            ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
            let named = ranked
                .iter()
                .take(MAX_GROUPS)
                .map(|(k, _)| fill(k.clone(), nums[0], &|r| &text(r.get(g)) == k))
                .collect::<Option<_>>()?;
            (named, ranked.len().saturating_sub(MAX_GROUPS))
        }
    };
    let multi = named.len() > 1;
    let series = named
        .into_iter()
        .enumerate()
        .map(|(i, (name, points))| Series {
            name,
            tone: if multi {
                Tone::Series(i as u8)
            } else {
                Tone::Total
            },
            points,
            dashed: false,
        })
        .collect();
    // A bucket that the range cuts has less data, so it looks like a drop.
    let partial = match times.as_slice() {
        [a, b, ..] => {
            let step = *b - *a;
            let first = *a < range.start;
            let last = times[times.len() - 1] + step > range.end;
            match (first, last) {
                (true, true) => Some("the first and last points are not complete"),
                (true, false) => Some("the first point is not complete"),
                (false, true) => Some("the last point is not complete"),
                (false, false) => None,
            }
        }
        _ => None,
    };
    let widget = Widget::Line {
        title: title.into(),
        x_labels: x_labels(&times, range),
        unit: None,
        series,
    };
    Some((widget, hidden, partial))
}

fn table(title: &str, rows: &[Value], fields: &[(String, Kind)]) -> Widget {
    let columns = fields
        .iter()
        .map(|(name, kind)| {
            let width = rows
                .iter()
                .take(MAX_ROWS)
                .map(|r| {
                    let t = text(r.get(name));
                    match kind {
                        Kind::Num => grouped(&t).chars().count(),
                        _ => t.chars().count(),
                    }
                })
                .chain([name.chars().count()])
                .max()
                .unwrap_or(0)
                .min(40) as u16;
            Column {
                name: name.clone(),
                width,
                right: *kind == Kind::Num,
                min_total_width: 0,
                grow: false,
            }
        })
        .collect();
    Widget::Table {
        title: title.into(),
        columns,
        rows: rows
            .iter()
            .take(MAX_ROWS)
            .map(|r| {
                fields
                    .iter()
                    .map(|(f, _)| Cell {
                        text: text(r.get(f)),
                        tone: None,
                        badge: false,
                    })
                    .collect()
            })
            .collect(),
        total: Some(rows.len() as u64),
    }
}

/// Keypaths (`$l.subsystemname`) and `as <alias>` names of a query, with their byte offsets.
fn query_names(query: &str) -> Vec<(usize, &str, bool)> {
    let mut out = vec![];
    let mut prev = "";
    let word = |c: char| c.is_ascii_alphanumeric() || "_.$".contains(c);
    let mut rest = query;
    while let Some(start) = rest.find(word) {
        let tail = &rest[start..];
        let len = tail.find(|c: char| !word(c)).unwrap_or(tail.len());
        let w = &tail[..len];
        let offset = query.len() - tail.len();
        if prev == "as" {
            out.push((offset, w, true));
        } else if w.starts_with('$') && w.contains('.') {
            out.push((offset, w, false));
        }
        prev = w;
        rest = &tail[len..];
    }
    out
}

/// The query name of result key `key`: an alias stays `key`, a keypath gives the full path.
fn key_name<'a>(names: &[(usize, &'a str, bool)], key: &str) -> Option<(usize, &'a str)> {
    names.iter().find_map(|&(at, w, alias)| {
        let hit = if alias {
            w == key
        } else {
            w.rsplit('.').next() == Some(key)
        };
        hit.then_some((at, w))
    })
}

/// The chart for the rows, and a note when groups are left out.
pub fn auto_widget(query: &str, rows: &[Value], range: &TimeRange) -> (Widget, Option<String>) {
    if rows.is_empty() {
        let widget = Widget::Placeholder {
            title: "Results".into(),
            reason: "No data in this time range.".into(),
            url: None,
        };
        return (widget, None);
    }
    let mut keys: Vec<String> = Vec::new();
    for k in rows
        .iter()
        .filter_map(Value::as_object)
        .flat_map(|o| o.keys())
    {
        if !keys.contains(k) {
            keys.push(k.clone());
        }
    }
    let names = query_names(query);
    // Rows come back with sorted keys; the query gives the order the user wrote.
    keys.sort_by_key(|k| key_name(&names, k).map_or(usize::MAX, |(at, _)| at));
    let shown = |k: &str| key_name(&names, k).map_or(k, |(_, w)| w).to_string();
    let fields: Vec<(String, Kind)> = keys
        .into_iter()
        .map(|k| {
            let kind = kind_of(rows, &k, range);
            (k, kind)
        })
        .collect();
    let of = |kind: Kind| -> Vec<&str> {
        fields
            .iter()
            .filter(|(_, k)| *k == kind)
            .map(|(n, _)| n.as_str())
            .collect()
    };
    let (times, nums, strs) = (of(Kind::Time), of(Kind::Num), of(Kind::Str));
    let join = |ks: &[&str]| ks.iter().map(|k| shown(k)).collect::<Vec<_>>().join(", ");

    if rows.len() == 1 && fields.len() == 1 && nums.len() == 1 {
        if let Some(v) = rows[0].get(nums[0]).and_then(Value::as_f64) {
            let widget = Widget::Stat {
                title: shown(nums[0]),
                value: fmt_num(v),
                tone: Tone::Total,
                sub: None,
            };
            return (widget, None);
        }
    }
    if let Some(&time) = times.first() {
        let drawn = match (strs.as_slice(), nums.as_slice()) {
            ([], [_, ..]) => {
                let title = format!("{} over time", join(&nums));
                line(&title, rows, range, time, &nums, None)
            }
            ([g], [_]) => {
                let title = format!("{} by {} over time", join(&nums), shown(g));
                line(&title, rows, range, time, &nums, Some(g))
            }
            _ => None,
        };
        if let Some((widget, hidden, partial)) = drawn {
            let notes: Vec<String> = [
                (hidden > 0).then(|| format!("+{hidden} groups not drawn")),
                partial.map(str::to_string),
            ]
            .into_iter()
            .flatten()
            .collect();
            return (widget, (!notes.is_empty()).then(|| notes.join(" · ")));
        }
    }
    if !strs.is_empty() && nums.len() == 1 && times.is_empty() {
        let mut items: Vec<(String, f64)> = rows
            .iter()
            .filter_map(|r| {
                let v = r.get(nums[0]).and_then(Value::as_f64)?;
                let label = strs
                    .iter()
                    .map(|s| text(r.get(*s)))
                    .collect::<Vec<_>>()
                    .join(" / ");
                Some((label, v))
            })
            .collect();
        items.sort_by(|a, b| b.1.total_cmp(&a.1));
        let hidden = items.len().saturating_sub(MAX_BARS);
        items.truncate(MAX_BARS);
        let widget = Widget::Bars {
            title: format!("{} by {}", shown(nums[0]), join(&strs)),
            items,
        };
        return (
            widget,
            (hidden > 0).then(|| format!("+{hidden} groups not drawn")),
        );
    }
    (table("Results", rows, &fields), None)
}

#[cfg(test)]
mod tests {
    use super::super::range::resolve;
    use super::*;
    use chrono::TimeZone;
    use serde_json::json;

    fn range() -> TimeRange {
        let now = Utc.with_ymd_and_hms(2026, 12, 16, 10, 41, 0).unwrap();
        resolve("now-1h", "now", now).unwrap()
    }

    fn chart(query: &str, rows: &[Value], range: &TimeRange) -> Widget {
        auto_widget(query, rows, range).0
    }

    fn ts(min: u32) -> String {
        format!("2026-12-16T10:{min:02}:00Z")
    }

    #[test]
    fn single_number_is_stat() {
        let w = chart("T", &[json!({"total": 11380})], &range());
        let Widget::Stat { value, .. } = w else {
            panic!("not stat")
        };
        assert_eq!(value, "11380");
    }

    #[test]
    fn time_and_number_is_line() {
        let rows: Vec<_> = (0..3)
            .map(|i| json!({"t": ts(i), "count": i * 2}))
            .collect();
        let Widget::Line {
            series, x_labels, ..
        } = chart("T", &rows, &range())
        else {
            panic!("not line")
        };
        assert_eq!(series.len(), 1);
        assert_eq!(series[0].tone, Tone::Total);
        assert_eq!(series[0].points, vec![Some(0.0), Some(2.0), Some(4.0)]);
        assert_eq!(x_labels[0], "10:00");
    }

    #[test]
    fn empty_buckets_keep_their_place_on_the_time_axis() {
        let rows = [
            json!({"t": ts(0), "n": 1}),
            json!({"t": ts(5), "n": 2}),
            json!({"t": ts(25), "n": 3}),
        ];
        let Widget::Line { series, .. } = chart("T", &rows, &range()) else {
            panic!("not line")
        };
        let mut want = vec![None; 6];
        want[0] = Some(1.0);
        want[1] = Some(2.0);
        want[5] = Some(3.0);
        assert_eq!(series[0].points, want);
    }

    #[test]
    fn times_off_one_grid_keep_their_own_spacing() {
        let rows = [
            json!({"t": ts(0), "n": 1}),
            json!({"t": ts(2), "n": 2}),
            json!({"t": ts(5), "n": 3}),
        ];
        let Widget::Line { series, .. } = chart("T", &rows, &range()) else {
            panic!("not line")
        };
        assert_eq!(series[0].points, vec![Some(1.0), Some(2.0), Some(3.0)]);
    }

    #[test]
    fn times_under_a_millisecond_apart_keep_their_own_points() {
        let rows = [
            json!({"t": "2026-12-16T10:00:00.000000Z", "n": 1}),
            json!({"t": "2026-12-16T10:00:00.000500Z", "n": 2}),
            json!({"t": "2026-12-16T10:00:00.001500Z", "n": 3}),
        ];
        let Widget::Line { series, .. } = chart("T", &rows, &range()) else {
            panic!("not line")
        };
        assert_eq!(
            series[0].points,
            vec![Some(1.0), Some(2.0), None, Some(3.0)]
        );
    }

    #[test]
    fn epoch_ms_is_time() {
        let rows = [
            json!({"t": 1_797_415_200_000_i64, "n": 1}),
            json!({"t": 1_797_415_260_000_i64, "n": 2}),
        ];
        assert!(matches!(chart("T", &rows, &range()), Widget::Line { .. }));
    }

    #[test]
    fn time_group_and_number_is_multi_series_line() {
        let mut rows = vec![];
        for g in ["a", "b", "c"] {
            for i in 0..2 {
                rows.push(json!({"t": ts(i), "svc": g, "n": 1}));
            }
        }
        let Widget::Line { series, .. } = chart("T", &rows, &range()) else {
            panic!("not line")
        };
        let names: Vec<_> = series.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["a", "b", "c"]);
        assert_eq!(series[1].tone, Tone::Series(1));
        assert_eq!(series[2].points, vec![Some(1.0), Some(1.0)]);
    }

    #[test]
    fn group_and_number_is_bars_sorted() {
        let rows = [
            json!({"svc": "a", "n": 1}),
            json!({"svc": "b", "n": 9}),
            json!({"svc": "c", "n": 5}),
        ];
        let Widget::Bars { items, title } = chart("T", &rows, &range()) else {
            panic!("not bars")
        };
        assert_eq!(title, "n by svc");
        assert_eq!(items[0], ("b".to_string(), 9.0));
        assert_eq!(items[2].0, "a");
    }

    #[test]
    fn more_than_10_groups_cut_to_10() {
        let rows: Vec<_> = (0..15)
            .map(|i| json!({"svc": format!("s{i}"), "n": i}))
            .collect();
        let Widget::Bars { items, .. } = chart("T", &rows, &range()) else {
            panic!("not bars")
        };
        let names: Vec<_> = items.iter().map(|i| i.0.as_str()).collect();
        assert_eq!(
            names,
            ["s14", "s13", "s12", "s11", "s10", "s9", "s8", "s7", "s6", "s5"]
        );
    }

    #[test]
    fn anything_else_is_table() {
        let rows: Vec<_> = (0..25)
            .map(|i| json!({"a": i, "b": i + 1, "c": "x"}))
            .collect();
        let Widget::Table {
            rows: r,
            total,
            columns,
            ..
        } = chart("T", &rows, &range())
        else {
            panic!("not table")
        };
        assert_eq!(r.len(), 20);
        assert_eq!(total, Some(25));
        assert_eq!(columns.len(), 3);
    }

    #[test]
    fn empty_rows_is_placeholder() {
        assert!(matches!(
            chart("T", &[], &range()),
            Widget::Placeholder { .. }
        ));
    }

    #[test]
    fn big_plain_numbers_are_not_time() {
        let Widget::Stat { value, .. } = chart("T", &[json!({"bytes": 1.5e12})], &range()) else {
            panic!("not stat")
        };
        assert_eq!(value, "1500000000000");
        let rows = [
            json!({"svc": "a", "bytes": 2e12}),
            json!({"svc": "b", "bytes": 3e12}),
        ];
        assert!(matches!(chart("T", &rows, &range()), Widget::Bars { .. }));
    }

    #[test]
    fn more_than_8_groups_are_left_out_with_a_note() {
        let mut rows = vec![];
        for g in 0..11 {
            for i in 0..2 {
                rows.push(json!({"t": ts(i), "svc": format!("g{g}"), "n": 100 - g}));
            }
        }
        let (Widget::Line { series, .. }, note) = auto_widget("T", &rows, &range()) else {
            panic!("not line")
        };
        assert_eq!(series.len(), 8);
        assert_eq!(series[0].name, "g0");
        assert!(series.iter().all(|s| s.name != "other"));
        assert_eq!(note.as_deref(), Some("+3 groups not drawn"));
    }

    #[test]
    fn a_last_bucket_that_ends_after_the_range_has_a_note() {
        let rows = [0, 20, 40].map(|m| json!({"t": ts(m), "n": 5}));
        let (_, note) = auto_widget("T", &rows, &range());
        assert_eq!(note.as_deref(), Some("the last point is not complete"));
    }

    #[test]
    fn a_first_bucket_that_starts_before_the_range_has_a_note() {
        let rows = [
            json!({"t": "2026-12-16T09:40:00Z", "n": 5}),
            json!({"t": ts(0), "n": 5}),
        ];
        let (_, note) = auto_widget("T", &rows, &range());
        assert_eq!(note.as_deref(), Some("the first point is not complete"));
    }

    #[test]
    fn more_than_10_bars_are_left_out_with_a_note() {
        let rows: Vec<_> = (0..25)
            .map(|i| json!({"svc": format!("s{i}"), "n": 100 - i}))
            .collect();
        let (Widget::Bars { items, .. }, note) = auto_widget("T", &rows, &range()) else {
            panic!("not bars")
        };
        assert_eq!(items.len(), 10);
        assert_eq!(note.as_deref(), Some("+15 groups not drawn"));
    }

    #[test]
    fn a_number_column_is_as_wide_as_its_grouped_text() {
        let rows = [json!({"svc": "a", "spans": 704512, "max_ms": 5})];
        let Widget::Table { columns, .. } = chart("T", &rows, &range()) else {
            panic!("not table")
        };
        let spans = columns.iter().find(|c| c.name == "spans").unwrap();
        assert_eq!(spans.width, "704,512".len() as u16);
    }

    #[test]
    fn two_rows_on_one_series_and_time_are_a_table() {
        let rows = [
            json!({"t": ts(0), "n": 1}),
            json!({"t": ts(0), "n": 2}),
            json!({"t": ts(1), "n": 3}),
        ];
        assert!(matches!(chart("T", &rows, &range()), Widget::Table { .. }));
    }

    #[test]
    fn small_floats_keep_three_significant_figures() {
        assert_eq!(text(Some(&json!(0.004123))), "0.00412");
        assert_eq!(text(Some(&json!(2.5))), "2.5");
    }

    #[test]
    fn missing_group_bucket_is_none() {
        let rows = [
            json!({"t": ts(0), "svc": "a", "n": 5}),
            json!({"t": ts(1), "svc": "a", "n": 5}),
            json!({"t": ts(1), "svc": "b", "n": 1}),
        ];
        let Widget::Line { series, .. } = chart("T", &rows, &range()) else {
            panic!("not line")
        };
        assert_eq!(series[1].points, vec![None, Some(1.0)]);
    }
    #[test]
    fn multi_key_bar_title_joins_keys() {
        let rows = [
            json!({"app": "a", "sub": "x", "errors": 3}),
            json!({"app": "b", "sub": "y", "errors": 1}),
        ];
        let Widget::Bars { title, .. } = chart("q", &rows, &range()) else {
            panic!("not bars")
        };
        assert_eq!(title, "errors by app, sub");
    }

    #[test]
    fn titles_use_query_keypaths_in_groupby_order() {
        let q = "groupby $l.subsystemname, $l.applicationname aggregate count() as errors";
        let rows = [
            json!({"applicationname": "shop", "errors": 4, "subsystemname": "cart"}),
            json!({"applicationname": "shop", "errors": 9, "subsystemname": "ad"}),
        ];
        let Widget::Bars { title, items } = chart(q, &rows, &range()) else {
            panic!("not bars")
        };
        assert_eq!(title, "errors by $l.subsystemname, $l.applicationname");
        assert_eq!(items[0].0, "ad / shop");
        let aliased = "groupby $l.subsystemname as sub aggregate count() as n";
        let rows = [json!({"sub": "a", "n": 1}), json!({"sub": "b", "n": 2})];
        let Widget::Bars { title, .. } = chart(aliased, &rows, &range()) else {
            panic!("not bars")
        };
        assert_eq!(title, "n by sub");
    }

    #[test]
    fn line_stat_and_table_titles() {
        let q = "groupby roundTime($m.timestamp, 1m) as t, $l.subsystemname aggregate count() as n";
        let rows: Vec<_> = (0..2)
            .flat_map(|i| ["a", "b"].map(|g| json!({"t": ts(i), "subsystemname": g, "n": 1})))
            .collect();
        let title_of = |w: Widget| match w {
            Widget::Line { title, .. }
            | Widget::Stat { title, .. }
            | Widget::Table { title, .. }
            | Widget::Placeholder { title, .. } => title,
            _ => panic!("unexpected widget"),
        };
        assert_eq!(
            title_of(chart(q, &rows, &range())),
            "n by $l.subsystemname over time"
        );
        let rows: Vec<_> = (0..2).map(|i| json!({"t": ts(i), "n": i})).collect();
        assert_eq!(title_of(chart(q, &rows, &range())), "n over time");
        let stat = chart(
            "aggregate count() as total",
            &[json!({"total": 5})],
            &range(),
        );
        assert_eq!(title_of(stat), "total");
        let rows = [json!({"a": 1, "b": 2}), json!({"a": 3, "b": 4})];
        assert_eq!(title_of(chart("x", &rows, &range())), "Results");
        assert_eq!(title_of(chart("x", &[], &range())), "Results");
    }
}
