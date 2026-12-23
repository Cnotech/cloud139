pub(crate) mod console;
pub(crate) mod error;
mod format;
mod operation;
pub(crate) mod output;
pub(crate) mod progress;
pub(crate) mod prompt;

use self::console::Console;
use self::progress::transfer::Transfers;

/// 各命令的结果在对应的展示模块实现此接口，由命令入口统一调用。
pub(crate) trait Present {
    fn present(self: Box<Self>, console: Console, transfers: &Transfers) -> anyhow::Result<()>;
}
