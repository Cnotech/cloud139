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
    // 首帧后并行查询发布版本，退出会话时由 JoinSet 取消未完成的请求。
    let mut updates = tokio::task::JoinSet::new();
    updates.spawn(version::latest());
    let mut link = client::connect(options);
    let interrupt = tokio::signal::ctrl_c();
    tokio::pin!(interrupt);
    let mut last_time = std::time::Instant::now();
    let mut tick = tokio::time::interval(Duration::from_millis(16));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    #[cfg(windows)]
    let mut windows_drop = windows_drop::WindowsDrop::default();
    let mut dirty = false;
    let mut open = true;
    loop {
        tokio::select! {
            result = &mut interrupt => {
                result.context("无法监听中断信号")?;
                return Ok(Exit::Interrupted);
            }
            result = updates.join_next(), if !updates.is_empty() => {
                app.update = version::Update::finished(result.and_then(Result::ok).flatten());
                dirty = true;
            }
            response = link.recv(), if open => {
                match response? {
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
                if last_time.elapsed()>=Duration::from_secs(1) {
                    last_time=std::time::Instant::now();
                    dirty |= app.page == app::Page::Shares || app.share.as_ref().is_some_and(|p| p.detail.is_some());
                    dirty|=matches!(app.dialogs.last(),Some(app::Dialog::Text{content:app::Content::Rule(_)|app::Content::Log(_),..}));
                }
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
        app.flush_picker_filter(std::time::Instant::now());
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
                    app::Quit::ServerStopping => return Ok(Exit::ServerStopping),
                    app::Quit::Server => link.shutdown().await?,
                    app::Quit::Client if app.connected => link.close().await,
                    app::Quit::Client => {}
                }
                Ok(Exit::Quit {
                    available_version: app.update.available().map(str::to_owned),
                })
            };
            return tokio::select! {
                result = close => result,
                result = &mut interrupt => {
                    result.context("无法监听中断信号")?;
                    Ok(Exit::Interrupted)
                }
            };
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
        }
    }
}
