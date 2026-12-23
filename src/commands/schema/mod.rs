use anyhow::Result;
use clap::{ArgAction, Command};
use serde_json::{json, Value};

use crate::{safety, update_check};

pub fn run(cmd: Command) -> Result<()> {
    let mut schema = build_schema(&cmd);
    // Include cached update info so agents that call `cx schema` at startup
    // can surface a nudge without running a real command first.
    if let Some(meta) = update_check::build_meta_block() {
        schema["_meta"] = meta;
    }
    println!("{}", serde_json::to_string_pretty(&schema)?);
    Ok(())
}

pub fn build_schema(cmd: &Command) -> Value {
    let version = cmd.get_version().unwrap_or("unknown");
    json!({
        "name": cmd.get_name(),
        "version": version,
        // Accepted before or after any command.
        "global_arguments": build_arguments(cmd),
        "commands": cmd.get_subcommands()
            .filter(|sub| !sub.is_hide_set() && sub.get_name() != "help")
            .map(|sub| build_command(sub, &[]))
            .collect::<Vec<_>>()
    })
}

fn build_command(cmd: &Command, parents: &[&str]) -> Value {
    let path = [parents, &[cmd.get_name()]].concat();
    let subcommands: Vec<Value> = cmd
        .get_subcommands()
        .filter(|sub| !sub.is_hide_set() && sub.get_name() != "help")
        .map(|sub| build_command(sub, &path))
        .collect();
    let arguments = build_arguments(cmd);

    let mut obj = json!({
        "name": cmd.get_name(),
    });
    if let Some(about) = cmd.get_about() {
        obj["description"] = json!(about.to_string());
    }
    if subcommands.is_empty() {
        // What read-only mode allows, so a caller can tell before running it.
        obj["read_only"] = json!(safety::is_read_only_command(&path));
    } else {
        obj["subcommands"] = json!(subcommands);
    }
    if !arguments.is_empty() {
        obj["arguments"] = json!(arguments);
    }
    obj
}

fn build_arguments(cmd: &Command) -> Vec<Value> {
    cmd.get_arguments()
        .filter(|arg| arg.get_id() != "help" && arg.get_id() != "version")
        .map(|arg| {
            let positional = arg.is_positional();
            let mut obj = json!({
                "name": arg.get_id().as_str(),
                "positional": positional,
                "required": arg.is_required_set(),
            });
            if let Some(help) = arg.get_help() {
                obj["description"] = json!(help.to_string());
            }
            if let Some(vals) = arg.get_default_values().first() {
                obj["default"] = json!(vals.to_string_lossy());
            }
            // For options, tell agents exactly how to pass the argument.
            if let Some(long) = arg.get_long() {
                obj["flag"] = json!(format!("--{long}"));
            }
            if let Some(short) = arg.get_short() {
                obj["short"] = json!(format!("-{short}"));
            }
            // Boolean flags (e.g. `--yes`) take no value; everything else
            // carries a value hint from its placeholder name.
            let takes_no_value =
                matches!(arg.get_action(), ArgAction::SetTrue | ArgAction::SetFalse);
            if takes_no_value {
                obj["type"] = json!("boolean");
            } else if let Some(value_names) = arg.get_value_names() {
                let type_name = value_names
                    .first()
                    .map(|v| v.to_lowercase())
                    .unwrap_or_else(|| "string".to_string());
                obj["type"] = json!(type_name);
            } else {
                obj["type"] = json!("string");
            }
            obj
        })
        .collect()
}
