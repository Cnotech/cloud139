//! `cloud139-cli` 的内部组件，提供终端界面和后台服务。
//!
//! 本包随 CLI 一同发布，公开接口供同版本 CLI 调用，不承诺面向第三方的 API 稳定性。
//! 开发个人云应用请使用 [`cloud139`](https://docs.rs/cloud139)。
//!
//! [`run_client`] 在自动连接模式下找不到已有实例时，会用当前可执行文件启动
//! `interactive --server --config <路径>`。宿主程序须实现该子命令和服务就绪输出。
use std::{net::IpAddr, path::PathBuf};
mod client;
mod cloud_read;
mod name_filter;
mod paths;
mod protocol;
mod queue;
mod server;
mod store;
mod sync;
mod tui;
pub mod ui;

pub use paths::clean;
pub use server::startup::ServerStartupError;
pub use server::{Server, ServerExit, start_server};
pub use store::TaskDatabaseError;
pub use sync::trace::request_log_suffix;

/// 离线终端测试专用，命令与服务使用相同的回环地址校验。
#[cfg(feature = "offline-tui")]
pub fn offline_origin() -> anyhow::Result<String> {
    server::mock_origin()
}

/// 显式连接使用对端的配置和本地磁盘，自动连接使用当前用户的实例记录。
pub struct ClientOptions {
    pub log_path: Option<PathBuf>,
    pub config: Option<PathBuf>,
    pub connect: Option<String>,
    pub token: Option<String>,
}
/// 服务主机的监听和配置选项。端口为零时使用操作系统分配的端口。
pub struct ServerOptions {
    pub config: Option<PathBuf>,
    pub bind: IpAddr,
    pub port: u16,
    pub token: Option<String>,
    pub log_path: Option<PathBuf>,
}
/// 界面已恢复终端后返回的退出原因。
#[derive(Debug, PartialEq, Eq)]
pub enum Exit {
    /// 用户主动退出，可能同时请求停止服务。
    Quit {
        /// 本次会话检测到的新版本号，含 v 前缀。
        available_version: Option<String>,
    },
    /// 其他会话停止了服务。
    ServerStopping,
    Interrupted,
}

/// 在当前终端中运行交互会话，正常退出时按连接方式及用户选择决定是否停止服务。
pub async fn run_client(options: ClientOptions) -> anyhow::Result<Exit> {
    tui::run(options).await
}
