use crate::cli::OutputFormat;
use crate::presentation::Present;
use crate::presentation::console::{Console, clipped, compact_icon, icon, stdout_text, visible};
use crate::presentation::progress::transfer::Transfers;
use cloud139::StorageQuota;
use console::measure_text_width as width;
use serde::Serialize;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct QuotaOutput {
    #[serde(skip)]
    username: Option<String>,
    total_bytes: u64,
    used_bytes: u64,
    free_bytes: u64,
}

impl QuotaOutput {
    pub(crate) fn new(quota: StorageQuota, username: Option<String>) -> Self {
        Self {
            username,
            total_bytes: quota.total_bytes,
            used_bytes: quota.used_bytes,
            free_bytes: quota.free_bytes,
        }
    }

    fn capacity(value: f64, unit: &str) -> String {
        if value > 0.0 && value < 0.005 {
            return format!("<0.01{unit}");
        }
        let value = format!("{value:.2}");
        format!(
            "{}{unit}",
            value.trim_end_matches('0').trim_end_matches('.')
        )
    }

    fn labels(&self) -> (String, String) {
        const GB: u64 = 1 << 30;
        const TB: u64 = 1024 * GB;
        let used = Self::capacity(self.used_bytes as f64 / GB as f64, "GB");
        let total = if self.total_bytes > TB {
            Self::capacity(self.total_bytes as f64 / TB as f64, "TB")
        } else {
            Self::capacity(self.total_bytes as f64 / GB as f64, "GB")
        };
        (format!("已使用{used}"), format!("总量{total}"))
    }

    fn usage(&self) -> String {
        if self.total_bytes == 0 {
            return "不可用".into();
        }
        let usage = format!(
            "{:.2}%",
            self.used_bytes as f64 / self.total_bytes as f64 * 100.0
        );
        if self.used_bytes > 0 && usage == "0.00%" {
            "<0.01%".into()
        } else if self.free_bytes > 0 && usage == "100.00%" {
            ">99.99%".into()
        } else {
            usage
        }
    }

    fn text(&self) -> String {
        let (used, total) = self.labels();
        format!("{used}\n{total}\n使用率  {}", self.usage())
    }

    fn meter(&self, columns: usize) -> String {
        if self.total_bytes == 0 {
            return "使用率  不可用".into();
        }
        let usage = self.usage();
        let length = columns.saturating_sub(usage.len() + 2);
        // 以八分之一格表示不足一格的用量，大容量乘以列数时避免溢出。
        let units = (u128::from(self.used_bytes) * length as u128 * 8
            / u128::from(self.total_bytes)) as usize;
        let units = units.max(usize::from(self.used_bytes > 0 && length > 0));
        let fraction = ["", "▏", "▎", "▍", "▌", "▋", "▊", "▉"][units % 8];
        let used = "█".repeat(units / 8) + fraction;
        let free = "░".repeat(length - units.div_ceil(8));
        let color = if self.free_bytes == 0 { "31" } else { "36" };
        format!("\x1b[{color}m{used}\x1b[90m{free}\x1b[0m  \x1b[1;{color}m{usage}\x1b[0m")
    }

    fn terminal(&self, columns: usize) -> String {
        let frame = columns.min(72);
        let (used, total) = self.labels();
        let inner = frame.saturating_sub(4);
        if inner < width(&used).max(width(&total)).max(14) {
            let mark = compact_icon("☁️ ", &used, frame);
            return format!("{mark}{used}\n{total}\n{}", self.meter(frame));
        }
        let heading = format!("{}云空间", icon("☁️ "));
        let mut rows = Vec::new();
        if let Some(username) = &self.username {
            rows.push(clipped(
                &format!("{}{}", icon("🧑 "), visible(username)),
                inner,
            ));
        }
        rows.push(self.meter(inner));
        if width(&used) + width(&total) + 2 <= inner {
            let gap = " ".repeat(inner - width(&used) - width(&total));
            rows.push(format!("{used}{gap}{total}"));
        } else {
            rows.extend([used, total]);
        }
        let rule = "─".repeat(frame - width(&heading) - 5);
        let mut lines = vec![format!(
            "\x1b[90m╭─\x1b[0m \x1b[1m{heading}\x1b[0m \x1b[90m{rule}╮\x1b[0m"
        )];
        for row in rows {
            let padding = " ".repeat(inner - width(&row));
            lines.push(format!("\x1b[90m│\x1b[0m {row}{padding} \x1b[90m│\x1b[0m"));
        }
        lines.push(format!("\x1b[90m╰{}╯\x1b[0m", "─".repeat(frame - 2)));
        lines.join("\n")
    }
}

impl Present for QuotaOutput {
    fn present(self: Box<Self>, console: Console, _transfers: &Transfers) -> anyhow::Result<()> {
        if console.format == OutputFormat::Text {
            stdout_text(|out, columns| {
                let text = columns.map_or_else(|| self.text(), |cols| self.terminal(cols));
                writeln!(out, "{text}")
            })?;
        }
        console.result(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use console::strip_ansi_codes;

    #[test]
    fn quota_terminal_scales_the_used_bar_and_aligns_compact_labels() {
        let quota = QuotaOutput {
            username: Some("mock-user".into()),
            total_bytes: 2 << 40,
            used_bytes: 768 << 30,
            free_bytes: 1280 << 30,
        };
        assert!(
            quota
                .terminal(15)
                .starts_with(&format!("{}已使用768GB\n", icon("☁️ ")))
        );
        assert!(quota.terminal(12).starts_with("已使用768GB\n"));
        for columns in [15, 20, 28, 48, 80, 120] {
            let view = quota.terminal(columns);
            let plain = strip_ansi_codes(&view);
            assert!(!plain.contains("剩余"), "{plain}");
            if columns >= 20 {
                let mut rows = plain.lines().skip(1);
                assert!(
                    rows.next()
                        .unwrap()
                        .starts_with(&format!("│ {}mock-user ", icon("🧑 ")))
                );
                assert!(rows.next().unwrap().contains("37.50%"));
            } else {
                assert!(!plain.contains("mock-user"));
            }
            for value in ["已使用768GB", "总量2TB", "37.50%"] {
                assert_eq!(plain.matches(value).count(), 1, "{plain}");
            }
            if columns >= 48 {
                assert!(
                    plain.lines().any(
                        |line| line.starts_with("│ 已使用768GB") && line.ends_with("总量2TB │")
                    ),
                    "{plain}"
                );
            }
            assert!(
                plain.lines().all(|line| width(line) <= columns.min(72)),
                "{plain}"
            );
            if columns >= 28 {
                assert!(plain.starts_with('╭') && plain.ends_with('╯'));
                assert!(
                    plain.lines().all(|line| width(line) == columns.min(72)),
                    "{plain}"
                );
            }
        }
        let meter = quota.meter(24);
        assert_eq!(strip_ansi_codes(&meter), "██████░░░░░░░░░░  37.50%");
        let meter = quota.meter(28);
        assert_eq!(strip_ansi_codes(&meter), "███████▌░░░░░░░░░░░░  37.50%");
    }

    #[test]
    fn quota_username_stays_on_one_line_and_fits_the_frame() {
        let mut quota = QuotaOutput {
            username: Some("云\n端用户名字很长".into()),
            total_bytes: 0,
            used_bytes: 0,
            free_bytes: 0,
        };
        let view = quota.terminal(20);
        let plain = strip_ansi_codes(&view);
        assert!(plain.lines().all(|line| width(line) == 20));
        let mut rows = plain.lines().skip(1);
        let name = rows.next().unwrap();
        assert!(name.starts_with(&format!("│ {}云\\n端用", icon("🧑 "))));
        assert!(name.contains('…'));
        assert!(rows.next().unwrap().contains("使用率  不可用"));

        quota.username = None;
        let view = quota.terminal(20);
        let plain = strip_ansi_codes(&view);
        assert!(plain.lines().nth(1).unwrap().contains("使用率  不可用"));
    }

    #[test]
    fn quota_distinguishes_empty_full_and_nearly_full() {
        for (used, rate) in [
            (0, "0.00%"),
            (1, "<0.01%"),
            (u64::MAX - 1, ">99.99%"),
            (u64::MAX, "100.00%"),
        ] {
            let quota = QuotaOutput {
                username: None,
                total_bytes: u64::MAX,
                used_bytes: used,
                free_bytes: u64::MAX - used,
            };
            let meter = quota.meter(40);
            let plain = strip_ansi_codes(&meter);
            assert!(plain.ends_with(rate), "{plain}");
            assert_eq!(width(&plain), 40);
            let bar = plain.split_whitespace().next().unwrap();
            match used {
                0 => assert!(bar.chars().all(|c| c == '░')),
                1 => assert!(bar.starts_with('▏')),
                u64::MAX => assert!(bar.chars().all(|c| c == '█')),
                _ => assert!(bar.ends_with('▉')),
            }
        }
    }

    #[test]
    fn quota_switches_only_the_total_to_tb_above_one_tb() {
        for (bytes, used, total) in [
            (0, "0GB", "0GB"),
            (1 << 20, "<0.01GB", "<0.01GB"),
            (1536 << 20, "1.5GB", "1.5GB"),
            (1600 << 20, "1.56GB", "1.56GB"),
            (1 << 40, "1024GB", "1024GB"),
            ((1 << 40) + (1 << 20), "1024GB", "1TB"),
            (1536 << 30, "1536GB", "1.5TB"),
            (1600 << 30, "1600GB", "1.56TB"),
        ] {
            let quota = QuotaOutput {
                username: None,
                total_bytes: bytes,
                used_bytes: bytes,
                free_bytes: 0,
            };
            assert_eq!(
                quota.labels(),
                (format!("已使用{used}"), format!("总量{total}"))
            );
        }
    }

    #[test]
    fn quota_formats_compact_text_and_exact_json_bytes() {
        let quota = QuotaOutput {
            username: Some("mock-user".into()),
            total_bytes: 2 << 40,
            used_bytes: 768 << 30,
            free_bytes: 1280 << 30,
        };
        assert_eq!(quota.text(), "已使用768GB\n总量2TB\n使用率  37.50%");
        assert_eq!(
            serde_json::to_value(quota).unwrap(),
            serde_json::json!({
                "totalBytes": 2199023255552_u64, "usedBytes": 824633720832_u64, "freeBytes": 1374389534720_u64
            })
        );
    }

    #[test]
    fn quota_with_zero_total_has_no_percentage() {
        let quota = QuotaOutput {
            username: Some("mock-user".into()),
            total_bytes: 0,
            used_bytes: 0,
            free_bytes: 0,
        };
        assert!(quota.text().ends_with("使用率  不可用"));
        for columns in 1..=80 {
            let view = quota.terminal(columns);
            assert!(view.contains("使用率  不可用"));
            assert!(!view.contains(['%', '█', '░']));
        }
    }
}
