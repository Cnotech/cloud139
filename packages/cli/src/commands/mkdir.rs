use crate::cli::MkdirArgs;
use crate::error::CommandContext;
use crate::presentation::output::mkdir::MkdirOutput;
use anyhow::Context;
use cloud139::{ClientError, PersonalDrive};

pub(super) async fn execute(
    args: MkdirArgs,
    cloud: PersonalDrive<'_>,
) -> anyhow::Result<MkdirOutput> {
    let created = if args.parents {
        cloud.mkdir_all(&args.path).await
    } else {
        cloud.mkdir(&args.path).await.map(|()| true)
    }
    .with_context(|| CommandContext::new(format!("远程目录 {}", args.path)).with_hint(hint))?;
    Ok(MkdirOutput {
        path: args.path,
        created,
    })
}

fn hint(error: &ClientError) -> Option<&'static str> {
    match error {
        ClientError {
            detail: cloud139::ClientErrorDetail::FileNotFound,
            ..
        } => Some("使用 -p 自动创建缺失的父目录"),
        ClientError {
            detail: cloud139::ClientErrorDetail::DirectoryExists { .. },
            ..
        } => Some("使用 -p 可保留已有目录并成功返回"),
        _ => None,
    }
}
