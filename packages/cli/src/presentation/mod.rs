pub(crate) mod confirmation;
pub(crate) mod console;
mod frame;
pub(crate) mod list;
pub(crate) mod login;
mod modified_time;
pub(crate) mod operation;
pub(crate) mod progress;
pub(crate) mod quota;
pub(crate) mod search;
pub(crate) mod sync;
mod table;
mod terminal_progress;
pub(crate) mod transfer;

use self::console::Console;
use self::transfer::Transfers;

/// 各命令的结果在对应的展示模块实现此接口，由命令入口统一调用。
pub(crate) trait Present {
    fn present(self: Box<Self>, console: Console, transfers: &Transfers) -> anyhow::Result<()>;
}
