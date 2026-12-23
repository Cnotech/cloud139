//! 上传、下载和同步共用的传输进度接口，由调用方提供实现。

use std::sync::Arc;

/// 由调用方提供的传输进度接口，以字节计量。
pub trait TransferProgress: Send + Sync {
    /// 将已传输的字节数归零，例如在重新开始下载时。
    fn reset(&self);
    /// 设置预期传输的总字节数。
    fn set_length(&self, bytes: u64);
    /// 目录传输的文件总数和预计总字节数。大小不全时只提供文件数。
    fn set_batch(&self, _files: usize, _bytes: Option<u64>) {}
    /// 开始传输本次尝试的数据。
    fn start(&self) {}

    /// 累加本次传输的字节数。
    fn inc(&self, bytes: u64);
    /// 把已传输字节数设到指定位置，例如重试某个分片前回退到该分片的起点。
    fn set_position(&self, _bytes: u64) {}
    /// 累加已由上传服务端确认的字节数。
    fn confirm(&self, _bytes: u64) {}

    /// 文件操作成功，结束当前进度显示。
    fn finish(&self);

    /// 文件操作失败，结束当前进度显示。
    fn fail(&self);
}

/// 可在传输任务之间共享的进度实例。
pub type Progress = Arc<dyn TransferProgress>;
/// 根据条目的相对路径和传输大小（字节）创建可选进度实例的回调。
pub type ProgressFactory<'a> = dyn Fn(&str, u64) -> Option<Progress> + Sync + 'a;

pub(crate) type SharedProgressFactory = Arc<dyn Fn(&str, u64) -> Option<Progress> + Send + Sync>;

// 创建进度对象的操作层负责通知最终结果。
pub(crate) fn complete_progress(progress: Option<&Progress>, succeeded: bool) {
    if let Some(progress) = progress {
        if succeeded {
            progress.finish();
        } else {
            progress.fail();
        }
    }
}
