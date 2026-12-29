//! 将 Clap 的实际命令树与 E2E 参数矩阵对照，包含全局选项、位置参数和默认值。

use crate::cli::Cli;
use clap::{Command, CommandFactory};
use std::collections::{BTreeMap, BTreeSet};

type Schema = BTreeMap<String, BTreeSet<String>>;

fn collect(command: &Command, path: &str, schema: &mut Schema) {
    let mut fields = BTreeSet::new();
    for arg in command.get_arguments() {
        if path != "global" && arg.is_global_set() {
            continue;
        }
        let mut key = arg
            .get_long()
            .map(|name| format!("--{name}"))
            .unwrap_or_else(|| arg.get_id().to_string());
        if let Some(short) = arg.get_short() {
            key = format!("-{short} {key}");
        }
        if arg.is_required_set() {
            key.push('!');
        }
        for value in arg.get_default_values() {
            key.push_str(&format!("={}", value.to_string_lossy()));
        }
        for value in arg.get_possible_values() {
            key.push_str(&format!("|{}", value.get_name()));
        }
        fields.insert(key);
    }
    schema.insert(path.to_owned(), fields);
    for sub in command.get_subcommands().filter(|c| c.get_name() != "help") {
        let name = if path == "global" {
            sub.get_name().to_owned()
        } else {
            format!("{path} {}", sub.get_name())
        };
        collect(sub, &name, schema);
    }
}

#[test]
fn e2e_command_coverage() {
    let mut command = Cli::command();
    command.build();
    let mut actual = Schema::new();
    collect(&command, "global", &mut actual);
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.agents/skills/cloud139-e2e-test/cases/cli.json");
    let matrix: BTreeMap<String, BTreeMap<String, Vec<String>>> =
        serde_json::from_str(&std::fs::read_to_string(path).expect("未找到 E2E 命令矩阵"))
            .expect("请维护 E2E 命令覆盖矩阵");
    let expected = matrix
        .into_iter()
        .map(|(name, mut fields)| {
            assert!(fields.values().all(|ids| !ids.is_empty()));
            assert!(fields.remove("@").is_some(), "命令缺少用例 {name}");
            (name, fields.into_keys().collect())
        })
        .collect();
    assert_eq!(actual, expected, "命令参数变化后请同步 E2E 场景");
}
