use super::discovery::{Record, discover};
use crate::{paths::Paths, store::Store};
use anyhow::{Context, Result};
use std::{fmt, io, process::ExitStatus, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::{Child, Command},
    time::{Instant, timeout},
};

const READY_TIMEOUT: Duration = Duration::from_secs(10);

/// 自动启动失败，供 CLI 在恢复终端后提示如何单独启动服务排查。
#[derive(Debug)]
pub struct ServerStartupError(String);

impl fmt::Display for ServerStartupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ServerStartupError {}

// 仅提取系统错误类别和数字码，不记录错误原文、命令行或含令牌的就绪行。
pub(super) fn failure(stage: &'static str) -> impl FnOnce(&anyhow::Error) {
    move |error| {
        let kind = if let Some(err) = error.downcast_ref::<io::Error>() {
            format!(
                "io io_kind={:?} os_code={}",
                err.kind(),
                err.raw_os_error()
                    .map_or_else(|| "-".into(), |n| n.to_string())
            )
        } else if let Some(rusqlite::Error::SqliteFailure(code, _)) = error.downcast_ref() {
            format!("sqlite sqlite_code={}", code.extended_code)
        } else if error.is::<crate::TaskDatabaseError>() {
            "invalid_database".into()
        } else {
            "other".into()
        };
        log::debug!(target: "cloud139::debug",
            "服务启动失败 event=server_start_failed pid={} stage={stage} kind={kind}", std::process::id());
    }
}

pub(super) async fn launch(mut cmd: Command, paths: &Paths) -> Result<Record> {
    let start = Instant::now();
    let mut child = cmd
        .spawn()
        .context(ServerStartupError("无法创建后台服务进程".into()))
        .inspect_err(failure("spawn"))?;
    let pid = child.id().expect("刚启动的子进程应有进程号");
    log::debug!(target: "cloud139::debug",
        "已创建后台服务进程 event=server_start child_pid={pid} outcome=spawned");
    let result = wait_ready(&mut child, pid, paths, start).await;
    // 客户端退出不会终止服务，仍在运行的子进程由客户端异步回收。
    tokio::spawn(async move {
        let _ = child.wait().await;
    });
    result
}

async fn wait_ready(child: &mut Child, pid: u32, paths: &Paths, start: Instant) -> Result<Record> {
    let mut line = String::new();
    let ready = timeout(
        READY_TIMEOUT,
        BufReader::new(child.stdout.take().unwrap()).read_line(&mut line),
    )
    .await;
    let report = |outcome: &str| {
        log::debug!(target: "cloud139::debug",
            "等待后台服务就绪 event=server_start child_pid={pid} outcome={outcome} elapsed_ms={}",
            start.elapsed().as_millis());
    };
    if matches!(ready, Ok(Ok(n)) if n > 0) {
        let record = discover(paths)
            .inspect_err(failure("discovery"))?
            .context(ServerStartupError(format!(
                "后台服务已报告就绪，但找不到连接信息（PID {pid}）"
            )))
            .inspect_err(failure("record"))?;
        if record.pid != pid {
            report("replaced");
            anyhow::bail!("服务实例发生变化，请重试");
        }
        report("ready");
        return Ok(record);
    }
    // 即使管道关闭或超时，已发布的实例仍可连接，包括并发启动的显式服务。
    if let Ok(Some(record)) = discover(paths) {
        report("rediscovered");
        return Ok(record);
    }
    match ready {
        Err(_) => {
            report("timeout");
            Err(ServerStartupError(format!(
                "后台服务启动超时（PID {pid}，已等待 {} 秒）",
                READY_TIMEOUT.as_secs()
            ))
            .into())
        }
        Ok(Err(err)) => {
            report("read_error");
            Err(err)
                .context(ServerStartupError(format!(
                    "无法读取后台服务就绪消息（PID {pid}）"
                )))
                .inspect_err(failure("read"))
        }
        Ok(Ok(_)) => {
            // 管道可能先于进程退出关闭，短暂等待以取得退出码或终止信号。
            let status = timeout(Duration::from_millis(250), child.wait()).await;
            let Ok(status) = status else {
                report("eof");
                return Err(ServerStartupError(format!(
                    "后台服务在就绪前关闭了输出管道（PID {pid}）"
                ))
                .into());
            };
            let status = status
                .context(ServerStartupError(format!(
                    "无法获取后台服务退出状态（PID {pid}）"
                )))
                .inspect_err(failure("wait"))?;
            let (outcome, reason) = exit_reason(status);
            report(&outcome);
            // 不转发服务的标准错误。只读复查任务库，保留具体的数据库错误与恢复提示。
            Store::check_existing(&paths.instance.join("tasks.sqlite3"))
                .inspect_err(failure("database_check"))?;
            Err(ServerStartupError(format!("后台服务在就绪前退出（PID {pid}，{reason}）")).into())
        }
    }
}

fn exit_reason(status: ExitStatus) -> (String, String) {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return (
                format!("signal signal={signal}"),
                format!("终止信号 {signal}"),
            );
        }
    }
    match status.code() {
        Some(code) => (format!("exit exit_code={code}"), format!("退出码 {code}")),
        None => ("unknown".into(), "未知退出状态".into()),
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::server::discovery::Owner;
    use std::process::Stdio;

    fn paths(dir: &tempfile::TempDir) -> Paths {
        Paths {
            instance: dir.path().to_owned(),
            config: dir.path().join("config"),
        }
    }

    fn command(script: &str) -> Command {
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", script])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        cmd
    }

    #[tokio::test]
    async fn reports_spawn_failure_exit_code_and_signal() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let paths = paths(&dir);
        for (cmd, reason) in [
            (
                Command::new(dir.path().join("missing")),
                "无法创建后台服务进程",
            ),
            (command("echo private >&2; exit 23"), "退出码 23"),
            (command("kill -TERM $$"), "终止信号 15"),
        ] {
            let error = launch(cmd, &paths).await.err().unwrap();
            assert!(error.is::<ServerStartupError>());
            assert!(error.to_string().contains(reason), "{error}");
            assert!(!error.to_string().contains("private"));
        }
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn timeout_while_owner_initializes_does_not_override_or_stop_it() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let paths = paths(&dir);
        let _owner = Owner::acquire(&paths)?;
        let mut child = command("exec sleep 30").spawn()?;
        let pid = child.id().unwrap();
        let error = wait_ready(&mut child, pid, &paths, Instant::now())
            .await
            .err()
            .unwrap();
        assert!(error.to_string().contains("启动超时"));
        assert!(child.try_wait()?.is_none());
        child.kill().await?;
        Ok(())
    }

    #[tokio::test]
    async fn closed_pipe_can_still_find_published_service() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let paths = paths(&dir);
        let mut owner = Owner::acquire(&paths)?;
        owner.publish(&Record {
            instance: "active".into(),
            address: "127.0.0.1:1234".into(),
            token: "private".into(),
            pid: 1,
        })?;
        let record = launch(command("exit 1"), &paths).await?;
        assert_eq!(record.instance, "active");
        Ok(())
    }
}
