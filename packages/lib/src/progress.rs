//! 上传、下载和同步共用的传输进度接口，由调用方提供实现。

//! 每个文件使用独立的进度对象。目录内的对象共享总量，重复收到的批次信息覆盖旧值。
//! 下载重试会归零，分片重试可能回退到先前位置，`inc` 的累加值不能当作确认字节数。
//!
//! ```no_run
//! # fn observe(client: cloud139::Cloud139) -> cloud139::Cloud139 {
//! use cloud139::progress::TransferProgress;
//! use std::sync::{Arc, Mutex, atomic::{AtomicU64, Ordering::Relaxed}};
//! #[derive(Default)]
//! struct FileProgress {
//!     position: AtomicU64,
//!     batch: Arc<Mutex<(usize, Option<u64>)>>,
//! }
//! impl TransferProgress for FileProgress {
//!     fn reset(&self) { self.set_position(0); }
//!     fn set_length(&self, _: u64) {}
//!     fn set_batch(&self, files: usize, bytes: Option<u64>) {
//!         *self.batch.lock().unwrap() = (files, bytes);
//!     }
//!     fn inc(&self, n: u64) { self.position.fetch_add(n, Relaxed); }
//!     fn set_position(&self, n: u64) { self.position.store(n, Relaxed); }
//!     fn finish(&self) { println!("完成"); }
//!     fn fail(&self) { eprintln!("传输失败"); }
//! }
//! let batch = Arc::new(Mutex::new((0, None)));
//! client.with_progress(move |_, _| {
//!     Some(Arc::new(FileProgress { batch: batch.clone(), ..Default::default() }))
//! })
//! # }
//! ```
use std::sync::Arc;

/// 由调用方提供的传输进度接口，以字节计量。
pub trait TransferProgress: Send + Sync {
    /// 将已传输的字节数归零，例如在重新开始下载时。
    fn reset(&self);
    /// 设置当前文件的预期传输字节数。
    fn set_length(&self, bytes: u64);
    /// 设置整个目录的文件数和预计总字节数。
    ///
    /// 目录上传和递归下载为每个文件创建进度对象后，在该文件开始传输前
    /// 调用此方法。首个对象就会收到完整计划的统计值，后续对象收到相同的值。
    /// 空目录没有文件进度回调。
    ///
    /// 汇总时用这两个值覆盖本次操作的总量，保留此前文件的已传字节数。
    /// 例如两个文件分别为 4 和 6 字节，两次回调都是 `set_batch(2, Some(10))`，
    /// 第一个文件完成时进度为 40%。大小不全或求和溢出时总字节数为 `None`，
    /// 此时可显示已完成文件数和已传字节数，省略总百分比。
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
/// 根据条目路径和单个文件的大小（字节）创建可选进度实例的回调。
/// 目录总量由 [`TransferProgress::set_batch`] 提供。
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
