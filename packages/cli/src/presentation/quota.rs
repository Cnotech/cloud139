use super::console::{Console, stdout_text};
use crate::cli::OutputFormat;
use cloud139::StorageQuota;
use indicatif::BinaryBytes;
use serde::Serialize;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct QuotaOutput {
    total_bytes: u64,
    used_bytes: u64,
    free_bytes: u64,
}

impl From<StorageQuota> for QuotaOutput {
    fn from(quota: StorageQuota) -> Self {
        Self {
            total_bytes: quota.total_bytes,
            used_bytes: quota.used_bytes,
            free_bytes: quota.free_bytes,
        }
    }
}

impl QuotaOutput {
    fn text(&self) -> String {
        let usage = if self.total_bytes == 0 {
            "不可用".to_owned()
        } else {
            format!(
                "{:.2}%",
                self.used_bytes as f64 / self.total_bytes as f64 * 100.0
            )
        };
        format!(
            "总容量  {}\n已使用  {}\n剩余    {}\n使用率  {usage}",
            BinaryBytes(self.total_bytes),
            BinaryBytes(self.used_bytes),
            BinaryBytes(self.free_bytes),
        )
    }

    pub(crate) fn present(self, console: Console) -> anyhow::Result<()> {
        if console.format == OutputFormat::Text {
            stdout_text(|out, _| writeln!(out, "{}", self.text()))?;
        }
        console.result(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quota_formats_binary_units_and_exact_json_bytes() {
        let quota = QuotaOutput {
            total_bytes: 2 << 40,
            used_bytes: 768 << 30,
            free_bytes: 1280 << 30,
        };
        assert_eq!(
            quota.text(),
            "总容量  2.00 TiB\n已使用  768.00 GiB\n剩余    1.25 TiB\n使用率  37.50%"
        );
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
            total_bytes: 0,
            used_bytes: 0,
            free_bytes: 0,
        };
        assert!(quota.text().ends_with("使用率  不可用"));
    }
}
