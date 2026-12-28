use crate::{cli::OutputFormat, error::CommandExit, presentation::prompt::clean};
use cloud139_interactive::clean::{Kind, discover};
use std::io::{self, IsTerminal};

#[derive(Default)]
pub(crate) struct CleanOutput {
    pub cancelled: bool,
    pub removed: usize,
    pub bytes: Option<u64>,
    pub config_removed: bool,
    pub errors: Vec<String>,
}

pub(super) fn execute(format: OutputFormat, custom_config: bool) -> anyhow::Result<CleanOutput> {
    if format != OutputFormat::Text || custom_config {
        return Err(CommandExit::new(
            2,
            "clean 仅支持 --format text 和默认配置位置，请省略 --config",
        )
        .into());
    }
    if !io::stdin().is_terminal() || !io::stderr().is_terminal() {
        return Err(CommandExit::new(2, "clean 需要交互式终端，未执行清理").into());
    }
    let scan = discover();
    let mut result = CleanOutput {
        errors: scan.errors,
        bytes: Some(0),
        ..Default::default()
    };
    if scan.items.iter().all(|i| i.blocked.is_some()) {
        for item in scan.items {
            if let Some(reason) = &item.blocked {
                result.errors.push(format!(
                    "{} · {reason}",
                    cloud139::display_native_path(item.path())
                ));
            }
        }
        return Ok(result);
    }
    let Some(selected) = clean::select(&scan.items)? else {
        result.cancelled = true;
        return Ok(result);
    };
    let total = selected.iter().filter(|&&on| on).count();
    for (index, (item, _)) in scan
        .items
        .iter()
        .zip(selected)
        .filter(|(_, chosen)| *chosen)
        .enumerate()
    {
        let bar = clean::progress(item, index + 1, total);
        let outcome = item.remove();
        bar.finish_and_clear();
        match outcome {
            Ok(()) => {
                result.removed += 1;
                result.config_removed |= item.kind() != Kind::Instances;
                result.bytes = result.bytes.and_then(|n| n.checked_add(item.size?));
            }
            Err(error) => result.errors.push(format!(
                "{} · {error:#}",
                cloud139::display_native_path(item.path())
            )),
        }
    }
    Ok(result)
}
