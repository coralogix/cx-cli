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

use crate::config::OutputFormat;
use crate::execution::{fan_out, ExecutionTarget};

use draw::DrawOpts;
use view::View;

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum ColorChoice {
    #[default]
    Auto,
    Always,
    Never,
}

/// Options of one `-o visualize` run.
#[derive(Clone)]
pub struct CommonArgs {
    pub start: Option<String>,
    pub end: Option<String>,
    pub open: bool,
    pub show_queries: bool,
    pub color: ColorChoice,
}

fn draw_opts(common: &CommonArgs) -> DrawOpts {
    let tty = std::io::stdout().is_terminal();
    let width = tty
        .then(terminal_size::terminal_size)
        .flatten()
        .map_or(100, |(w, _)| w.0)
        .min(160);
    let colorterm = std::env::var("COLORTERM").ok();
    DrawOpts {
        width,
        color: style::detect_color(
            common.color,
            tty,
            std::env::var_os("NO_COLOR").is_some(),
            colorterm.as_deref(),
        ),
        link: link::detect_link_mode(tty, std::env::var("CX_PLAIN_LINKS").is_ok_and(|v| v == "1")),
        show_queries: common.show_queries,
    }
}

async fn present<F, Fut>(
    targets: &[Arc<ExecutionTarget>],
    common: &CommonArgs,
    explicit_output: Option<OutputFormat>,
    build: F,
) -> Result<()>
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
    match explicit_output {
        Some(format @ (OutputFormat::Json | OutputFormat::Toon)) => {
            if !views.is_empty() {
                view::render_data(&views, format)?;
            }
        }
        _ => {
            let opts = draw_opts(common);
            for (profile, v) in &views {
                if targets.len() > 1 {
                    println!("── {profile} ──");
                }
                print!("{}", draw::draw(v, &opts));
            }
        }
    }
    if common.open {
        let urls: Vec<String> = views.iter().filter_map(|(_, v)| v.url.clone()).collect();
        link::open_urls(&urls)?;
    }
    if !failed.is_empty() {
        bail!("profiles failed: {}", failed.join(", "));
    }
    Ok(())
}
