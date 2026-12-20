use std::sync::Arc;

use anyhow::Result;
use serde_json::{json, Value};

use crate::config::OutputFormat;
use crate::execution::{fan_out, report_errors_and_collect_successes, ExecutionTarget};
use crate::render;

pub async fn run(targets: &[Arc<ExecutionTarget>], output: OutputFormat) -> Result<()> {
    let per_profile = fan_out(targets, |t| async move {
        crate::identity::verify_identity(&t.client).await
    })
    .await;

    let rows: Vec<Value> = report_errors_and_collect_successes(per_profile)?
        .into_iter()
        .map(|(profile, whoami)| {
            json!({
                "profile": profile,
                "team_id": whoami.team_id,
                "team_name": whoami.team_name,
                "user_name": whoami.user_name,
                "team_url": whoami.team_url,
            })
        })
        .collect();

    match output {
        OutputFormat::Json => render::render_json_auto(&rows),
        OutputFormat::Toon => render::render_toon(&rows),
        OutputFormat::Text => {
            let cell = |row: &Value, key: &str| match &row[key] {
                Value::String(text) => text.clone(),
                Value::Null => "-".to_string(),
                other => other.to_string(),
            };
            let table = rows
                .iter()
                .map(|row| {
                    ["profile", "team_id", "team_name", "user_name", "team_url"]
                        .iter()
                        .map(|key| cell(row, key))
                        .collect()
                })
                .collect();
            render::render_table(
                &["Team ID", "Team", "User", "Team URL"],
                table,
                targets.len() > 1,
            );
            Ok(())
        }
    }
}
