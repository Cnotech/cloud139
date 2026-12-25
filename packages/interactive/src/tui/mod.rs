mod app;
mod screen;
mod terminal;
mod version;
#[cfg(windows)]
mod windows_drop;

#[cfg(test)]
mod tests;

use std::time::Duration;

use anyhow::{Context, Result};
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};

use crate::{ClientOptions, Exit, client};

// Unix 轮询后端在零超时时会直接返回，不检查终端描述符。
#[cfg(unix)]
const INPUT_TIMEOUT: Duration = Duration::from_millis(1);
#[cfg(not(unix))]
const INPUT_TIMEOUT: Duration = Duration::ZERO;

pub(crate) async fn run(options: ClientOptions) -> Result<Exit> {
    let local = options.connect.is_none();
    let mut terminal = terminal::Session::enter().context("无法初始化交互终端")?;
    let mut app = app::App::new(local);
    terminal.draw(&mut app).context("无法绘制交互界面")?;
    let mut link = client::connect(options);
    let interrupt = tokio::signal::ctrl_c();
    tokio::pin!(interrupt);
    let mut tick = tokio::time::interval(Duration::from_millis(16));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    #[cfg(windows)]
    let mut windows_drop = windows_drop::WindowsDrop::default();
    let mut dirty = false;
    let mut open = true;
    // 每个客户端会话只在首次打开设置时检查一次，退出时取消未完成的请求。
    let mut check_version = Some(version::latest());
    let mut checks = tokio::task::JoinSet::new();
    loop {
        tokio::select! {
            result = &mut interrupt => {
                result.context("无法监听中断信号")?;
                return Ok(Exit::Interrupted);
            }
            result = checks.join_next(), if !checks.is_empty() => {
                if let Some(Ok(Some(version))) = result {
                    app.latest_version = Some(version);
                    dirty |= app.page == app::Page::Settings;
                }
            }
            response = link.events.recv(), if open => {
                match response {
                    Some(response) => {
                        app.receive(response);
                        if let Some(error) = app.fatal.clone() {
                            terminal.draw(&mut app).context("无法绘制交互界面")?;
                            anyhow::bail!("{error}");
                        }
                    },
                    None => {
                        open = false;
                        if app.fatal.is_none() {
                            app.disconnected("连接已关闭");
                        }
                    }
                }
                dirty = true;
            }
            _ = tick.tick() => {
                dirty |= app.expire_notice(std::time::Instant::now());
                // 每轮限制输入数量，使连续滚动时网络与绘制也能及时运行。
                for _ in 0..32 {
                    if !event::poll(INPUT_TIMEOUT).context("无法读取终端事件")? {
                        break;
                    }
                    let input = event::read().context("无法读取终端事件")?;
                    if let Event::Key(key) = input {
                        if key.kind == KeyEventKind::Release {
                            continue;
                        }
                        if matches!(key.code, KeyCode::Char('c' | 'C'))
                            && key.modifiers.contains(KeyModifiers::CONTROL)
                        {
                            return Ok(Exit::Interrupted);
                        }
                    }
                    if matches!(input, Event::Resize(..)) {
                        terminal.draw(&mut app).context("无法绘制交互界面")?;
                    } else {
                        #[cfg(windows)]
                        windows_drop.input(&mut app, input, std::time::Instant::now());
                        #[cfg(not(windows))]
                        app.input(input);
                    }
                    dirty = true;
                    // 先处理复制结果，避免同一轮的后续按键切换弹窗或焦点。
                    if app.quit.is_some() || app.clipboard.is_some() {
                        break;
                    }
                }
                #[cfg(windows)]
                {
                    dirty |= windows_drop.flush(&mut app, std::time::Instant::now());
                }
            }
        }
        for request in app.take_requests() {
            if let Err(error) = link.commands.try_send(request) {
                app.send_failed(error.into_inner());
                dirty = true;
            }
        }
        if let Some(quit) = app.quit {
            drop(terminal);
            let close = async {
                match quit {
                    app::Quit::Server => link.shutdown().await?,
                    app::Quit::Client if app.connected => link.close().await,
                    app::Quit::Client => {}
                }
                Ok::<_, anyhow::Error>(())
            };
            tokio::select! {
                result = close => result?,
                result = &mut interrupt => {
                    result.context("无法监听中断信号")?;
                    return Ok(Exit::Interrupted);
                }
            }
            return Ok(Exit::Quit);
        }
        if let Some(path) = app.clipboard.take() {
            let (kind, text) = if terminal.copy_path(path).is_ok() {
                (app::NoticeKind::Success, "已向终端请求复制路径")
            } else {
                (app::NoticeKind::Error, "未能向终端发送复制请求，请重试")
            };
            app.copy_notice(kind, text);
            dirty = true;
        }
        if dirty {
            terminal.draw(&mut app).context("无法绘制交互界面")?;
            dirty = false;
            if app.page == app::Page::Settings
                && let Some(check) = check_version.take()
            {
                checks.spawn(check);
            }
        }
    }
}
