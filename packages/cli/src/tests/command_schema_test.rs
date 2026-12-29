//! 校验 Clap 命令定义，供外部测试通过 --show-output 读取实际参数。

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
        assert!(fields.insert(key.clone()), "{path} 参数重复：{key}");
    }
    assert!(
        schema.insert(path.to_owned(), fields).is_none(),
        "命令重复：{path}"
    );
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
fn command_schema() {
    let mut command = Cli::command();
    command.build();
    let mut actual = Schema::new();
    collect(&command, "global", &mut actual);
    println!(
        "CLOUD139_CLI_SCHEMA={}",
        serde_json::to_string(&actual).unwrap()
    );
}
