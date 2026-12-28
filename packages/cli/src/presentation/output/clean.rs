use crate::{
    commands::clean::CleanOutput,
    presentation::{
        Present,
        console::{Console, format_size, icon, stdout_text, visible},
        progress::transfer::Transfers,
    },
};

impl Present for CleanOutput {
    fn present(self: Box<Self>, _: Console, _: &Transfers) -> anyhow::Result<()> {
        for error in &self.errors {
            eprintln!("× {}", visible(error));
        }
        if self.cancelled {
            eprintln!("{}已取消清理", icon("🚫 "));
            return Ok(());
        }
        if self.removed > 0 {
            let label = if self.errors.is_empty() {
                "清理完成"
            } else {
                "部分完成"
            };
            let size = self.bytes.map_or(String::new(), |n| {
                format!(" · 文件大小合计 {}", format_size(n))
            });
            stdout_text(|out, width| {
                let mark = if width.is_some() {
                    icon(if self.errors.is_empty() {
                        "✅ "
                    } else {
                        "⚠️ "
                    })
                } else {
                    ""
                };
                writeln!(out, "{mark}{label}  {} 项{size}", self.removed)?;
                if self.config_removed {
                    writeln!(out, "如需重新登录，请运行 cloud139 login qrcode。")
                } else {
                    writeln!(
                        out,
                        "未删除登录配置，重新运行 cloud139 即可初始化本地数据。"
                    )
                }
            })?;
        } else if self.errors.is_empty() {
            stdout_text(|out, _| writeln!(out, "未发现可清理的本地数据"))?;
        }
        anyhow::ensure!(
            self.errors.is_empty(),
            "{} 个位置未能检查或清理",
            self.errors.len()
        );
        Ok(())
    }
}
