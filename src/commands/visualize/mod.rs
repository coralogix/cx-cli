pub mod alert;
pub mod autochart;
pub mod case;
pub mod dashboard;
pub mod draw;
pub mod entry;
pub mod link;
pub mod logs;
pub mod metrics;
pub mod range;
pub mod saved_view;
pub mod spans;
pub mod style;
pub mod trace;
pub mod view;

use std::future::Future;
use std::io::IsTerminal;
use std::sync::Arc;

use anyhow::{bail, Result};

use crate::execution::{fan_out, ExecutionTarget};

use draw::DrawOpts;
use view::View;

/// The terminal's width; else `COLUMNS`; else 80, which fits chat apps that show tool output.
fn chart_width(terminal: Option<u16>, columns: Option<&str>) -> u16 {
    terminal
        .or_else(|| {
            // Some agent shells set COLUMNS=0.
            columns
                .and_then(|c| c.trim().parse().ok())
                .filter(|w| *w > 0)
        })
        .unwrap_or(80)
        .clamp(40, 160)
}

fn draw_opts() -> DrawOpts {
    let tty = std::io::stdout().is_terminal();
    let width = chart_width(
        tty.then(terminal_size::terminal_size)
            .flatten()
            .map(|(w, _)| w.0),
        std::env::var("COLUMNS").ok().as_deref(),
    );
    let colorterm = std::env::var("COLORTERM").ok();
    DrawOpts {
        width,
        color: style::detect_color(
            tty || style::color_forced(std::env::var("CLICOLOR_FORCE").ok().as_deref()),
            std::env::var_os("NO_COLOR").is_some(),
            colorterm.as_deref(),
        ),
        link: link::detect_link_mode(tty, std::env::var("CX_PLAIN_LINKS").is_ok_and(|v| v == "1")),
    }
}

async fn present<F, Fut>(targets: &[Arc<ExecutionTarget>], open: bool, build: F) -> Result<()>
where
    F: Fn(Arc<ExecutionTarget>) -> Fut,
    Fut: Future<Output = Result<View>>,
{
    let single = targets.len() == 1;
    let mut views = Vec::new();
    let mut failed = Vec::new();
    for (profile, result) in fan_out(targets, build).await {
        match result {
            Ok(v) => views.push((profile, v)),
            // One target: return only its real error and print nothing first.
            Err(e) if single => return Err(e),
            Err(e) => {
                eprintln!("{profile}: {e:#}");
                failed.push(profile);
            }
        }
    }
    let opts = draw_opts();
    for (profile, v) in &views {
        if targets.len() > 1 {
            println!("── {profile} ──");
        }
        print!("{}", draw::draw(v, &opts));
    }
    if open {
        let urls: Vec<String> = views.iter().filter_map(|(_, v)| v.url.clone()).collect();
        link::open_urls(&urls)?;
    }
    if !failed.is_empty() {
        bail!("profiles failed: {}", failed.join(", "));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::chart_width;

    #[test]
    fn width_comes_from_terminal_then_columns_then_80() {
        assert_eq!(chart_width(Some(120), Some("90")), 120);
        assert_eq!(chart_width(None, Some("90")), 90);
        assert_eq!(chart_width(None, Some("wide")), 80);
        assert_eq!(chart_width(None, None), 80);
        assert_eq!(chart_width(None, Some("0")), 80);
        assert_eq!(chart_width(None, Some("10")), 40);
        assert_eq!(chart_width(Some(500), None), 160);
    }
}
