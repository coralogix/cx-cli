//! The insights names the skills teach must be ones `cx ai-center insights` accepts.

use clap::ValueEnum;
use coralogix_cli::commands::ai_center::insights::{InsightArea, InsightDashboard};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

const SKILLS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/skills");

fn names<T: ValueEnum>() -> BTreeSet<String> {
    T::value_variants()
        .iter()
        .filter_map(|v| v.to_possible_value())
        .map(|v| v.get_name().to_string())
        .collect()
}

fn ticked(text: &str) -> Vec<String> {
    text.split('`')
        .skip(1)
        .step_by(2)
        .map(String::from)
        .collect()
}

fn markdown_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            markdown_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "md") {
            out.push(path);
        }
    }
}

/// Area names a line gives: `--area x`, area `x`, and (area `x`, `y`).
fn area_mentions(line: &str) -> Vec<String> {
    let mut found = Vec::new();
    for part in line.split("--area ").skip(1) {
        let name: String = part
            .chars()
            .take_while(|c| {
                c.is_ascii_alphanumeric() || *c == '-' || *c == '_' || *c == '<' || *c == '>'
            })
            .collect();
        found.push(name);
    }
    for part in line.split("area `").skip(1) {
        found.extend(part.split('`').next().map(String::from));
    }
    for part in line.split("(area ").skip(1) {
        found.extend(ticked(part.split(')').next().unwrap_or_default()));
    }
    found
}

#[test]
fn insights_reference_lists_the_command_names() {
    let text = fs::read_to_string(format!("{SKILLS}/cx-ai-center/references/insights.md")).unwrap();
    let mut areas = BTreeSet::new();
    let mut dashboards = BTreeSet::new();
    for line in text.lines().filter(|l| l.starts_with("| `")) {
        let cells: Vec<&str> = line.trim_matches('|').split('|').collect();
        areas.extend(ticked(cells[0]));
        dashboards.extend(ticked(cells[1]));
    }
    assert_eq!(areas, names::<InsightArea>());
    assert_eq!(dashboards, names::<InsightDashboard>());
}

#[test]
fn skills_name_only_valid_insights_areas() {
    let areas = names::<InsightArea>();
    let mut files = Vec::new();
    markdown_files(Path::new(SKILLS), &mut files);
    let mut wrong = Vec::new();
    for path in files {
        let text = fs::read_to_string(&path).unwrap();
        for (number, line) in text.lines().enumerate() {
            if !line.contains("insights") {
                continue;
            }
            for name in area_mentions(line) {
                if name != "<area>" && !areas.contains(&name) {
                    wrong.push(format!("{}:{}: {name}", path.display(), number + 1));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
