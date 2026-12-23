use super::console::{Console, format_size};
use super::progress::{Display, Frame};
use crate::cli::OutputFormat;
use cloud139::progress::{Progress, TransferProgress};
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::task::JoinHandle;

const PROGRESS_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Clone)]
pub(crate) struct Transfers {
    console: Console,
    registry: Arc<Mutex<Registry>>,
}

#[derive(Default)]
struct Registry {
    next_id: u64,
    active: BTreeMap<u64, State>,
    display: Option<Display>,
    batch: Option<(usize, Option<u64>)>,
    completed: usize,
    saved: u64,
    started: Option<Instant>,
}

struct State {
    path: String,
    total_bytes: Option<u64>,
    bytes_processed: u64,
    bytes_confirmed: u64,
    attempt: u32,
    reset_seen: bool,
    started: Option<Instant>,
    dirty: bool,
}

#[derive(Serialize)]
struct Snapshot<'a> {
    transfer_id: u64,
    path: &'a str,
    attempt: u32,
    bytes_processed: u64,
    bytes_confirmed: u64,
    total_bytes: Option<u64>,
    elapsed_ms: u64,
    average_bytes_per_sec: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<&'static str>,
}

impl State {
    fn emit(&self, console: Console, id: u64, event: &'static str, status: Option<&'static str>) {
        let elapsed = self.started.map_or(Duration::ZERO, |start| start.elapsed());
        let seconds = elapsed.as_secs_f64();
        let _ = console.event(
            event,
            Snapshot {
                transfer_id: id,
                path: &self.path,
                attempt: self.attempt,
                bytes_processed: self.bytes_processed,
                bytes_confirmed: self.bytes_confirmed,
                total_bytes: self.total_bytes,
                elapsed_ms: elapsed.as_millis() as u64,
                average_bytes_per_sec: (seconds > 0.0)
                    .then(|| (self.bytes_processed as f64 / seconds) as u64),
                status,
            },
        );
    }
}

impl Registry {
    fn draw(&mut self) {
        let Some(display) = &mut self.display else {
            return;
        };
        let Some(first) = self.active.values().next() else {
            display.clear();
            return;
        };
        let batch = self.batch.filter(|(_, bytes)| bytes.is_some());
        let (position, total, elapsed) = if let Some((_, bytes)) = batch {
            let done = self
                .active
                .values()
                .fold(self.saved, |sum, s| sum.saturating_add(s.bytes_processed));
            (
                done,
                bytes,
                self.started.map_or(Duration::ZERO, |t| t.elapsed()),
            )
        } else {
            (
                first.bytes_processed,
                first.total_bytes,
                first.started.map_or(Duration::ZERO, |t| t.elapsed()),
            )
        };
        let waiting = self.active.values().all(|s| {
            s.bytes_processed > 0
                && s.bytes_confirmed < s.bytes_processed
                && s.total_bytes == Some(s.bytes_processed)
        });
        display.draw(Frame {
            path: &first.path,
            position,
            total,
            elapsed,
            waiting,
            batch: self.batch.map(|(files, _)| (self.completed, files)),
            current_only: self.batch.is_some() && batch.is_none(),
        });
    }
}

impl Transfers {
    pub(crate) fn new(console: Console, upload: bool) -> Self {
        let display = Display::new(console.format, upload);
        Self {
            console,
            registry: Arc::new(Mutex::new(Registry {
                display,
                ..Default::default()
            })),
        }
    }

    pub(crate) fn set_batch(&self, files: usize, bytes: Option<u64>) {
        if let Ok(mut registry) = self.registry.lock() {
            registry.batch = Some((files, bytes));
        }
    }

    pub(crate) fn summary(&self) -> String {
        let Ok(registry) = self.registry.lock() else {
            return String::new();
        };
        let count = if registry.batch.is_some() || registry.completed != 1 {
            format!("{} 个文件  ·  ", registry.completed)
        } else {
            String::new()
        };
        let seconds = registry.started.map_or(0.0, |t| t.elapsed().as_secs_f64());
        format!("{count}{}  ·  {seconds:.1} 秒", format_size(registry.saved))
    }

    pub(crate) fn start_ticker(&self) -> Option<JoinHandle<()>> {
        let interval = if self.console.format == OutputFormat::Ndjson {
            PROGRESS_INTERVAL
        } else if self.registry.lock().ok()?.display.is_some() {
            Duration::from_millis(100)
        } else {
            return None;
        };
        let transfers = self.clone();
        Some(tokio::spawn(async move {
            let mut ticker =
                tokio::time::interval_at(tokio::time::Instant::now() + interval, interval);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                ticker.tick().await;
                let Ok(mut registry) = transfers.registry.lock() else {
                    break;
                };
                if registry.display.is_some() {
                    registry.draw();
                    continue;
                }
                for (&id, state) in &mut registry.active {
                    if state.dirty {
                        state.emit(transfers.console, id, "transfer_progress", None);
                        state.dirty = false;
                    }
                }
            }
        }))
    }

    pub(crate) fn make(&self, path: &str, size: u64) -> Option<Progress> {
        let mut registry = self.registry.lock().ok()?;
        registry.started.get_or_insert_with(Instant::now);
        registry.next_id += 1;
        let id = registry.next_id;
        let state = State {
            path: path.to_owned(),
            total_bytes: (size > 0).then_some(size),
            bytes_processed: 0,
            bytes_confirmed: 0,
            attempt: 1,
            reset_seen: false,
            started: None,
            dirty: false,
        };
        state.emit(self.console, id, "transfer_started", None);
        registry.active.insert(id, state);
        Some(Arc::new(Transfer {
            id,
            transfers: self.clone(),
        }))
    }
}

struct Transfer {
    id: u64,
    transfers: Transfers,
}

impl Transfer {
    fn update(&self, update: impl FnOnce(&mut State)) {
        if let Ok(mut registry) = self.transfers.registry.lock()
            && let Some(state) = registry.active.get_mut(&self.id)
        {
            update(state);
        }
    }

    fn complete(&self, status: &'static str) {
        // Drop 也会调用这里，进度状态失效时直接结束。
        let Ok(mut registry) = self.transfers.registry.lock() else {
            return;
        };
        if let Some(state) = registry.active.remove(&self.id) {
            if status == "success" {
                registry.completed += 1;
                registry.saved = registry
                    .saved
                    .saturating_add(state.total_bytes.unwrap_or(state.bytes_processed));
            }
            if registry.active.is_empty() {
                registry.draw();
            }
            if state.dirty {
                state.emit(self.transfers.console, self.id, "transfer_progress", None);
            }
            state.emit(
                self.transfers.console,
                self.id,
                "transfer_finished",
                Some(status),
            );
        }
    }
}

impl Drop for Transfer {
    fn drop(&mut self) {
        // 调用方取消 Future 时可能未收到结束回调。
        self.complete("failed");
    }
}

impl TransferProgress for Transfer {
    fn set_batch(&self, files: usize, bytes: Option<u64>) {
        self.transfers.set_batch(files, bytes);
    }

    fn reset(&self) {
        self.update(|state| {
            if state.reset_seen {
                if state.dirty {
                    state.emit(self.transfers.console, self.id, "transfer_progress", None);
                }
                state.attempt += 1;
                state.bytes_processed = 0;
                state.bytes_confirmed = 0;
                state.started = None;
                state.dirty = false;
                state.emit(self.transfers.console, self.id, "transfer_restarted", None);
            }
            state.reset_seen = true;
        });
    }

    fn set_length(&self, bytes: u64) {
        self.update(|state| {
            state.total_bytes = Some(bytes);
            state.dirty = true;
        });
    }

    fn start(&self) {
        self.update(|state| {
            state.started.get_or_insert_with(Instant::now);
        });
    }

    fn inc(&self, bytes: u64) {
        self.update(|state| {
            state.started.get_or_insert_with(Instant::now);
            state.bytes_processed += bytes;
            state.dirty = true;
        });
    }

    fn set_position(&self, bytes: u64) {
        self.update(|state| {
            state.bytes_processed = bytes;
            state.dirty = true;
        });
    }

    fn confirm(&self, bytes: u64) {
        self.update(|state| {
            state.bytes_confirmed += bytes;
            state.dirty = true;
        });
    }

    fn finish(&self) {
        self.complete("success");
    }

    fn fail(&self) {
        self.complete("failed");
    }
}

#[cfg(test)]
mod tests {
    use super::{Console, Transfers};
    use crate::cli::OutputFormat;

    #[test]
    fn poisoned_registry_does_not_panic_during_progress_cleanup() {
        let transfers = Transfers::new(Console::new(OutputFormat::Text, "upload"), true);
        let progress = transfers.make("fixture", 10).expect("应创建传输进度");
        let poisoned = std::panic::catch_unwind(|| {
            let _registry = transfers.registry.lock().expect("进度锁初始可用");
            panic!("模拟更新进度时发生 panic");
        });
        assert!(poisoned.is_err());

        progress.inc(1);
        progress.finish();
        drop(progress);
        assert!(transfers.make("another", 10).is_none());
    }

    #[test]
    fn retry_and_rapid_upload_count_saved_bytes_only_once() {
        let transfers = Transfers::new(Console::new(OutputFormat::Text, "upload"), true);
        let first = transfers.make("a", 10).unwrap();
        first.set_batch(2, Some(15));
        first.reset();
        first.inc(4);
        first.reset();
        first.inc(10);
        first.confirm(10);
        first.finish();
        drop(first);
        transfers.make("b", 5).unwrap().finish();
        assert!(transfers.summary().starts_with("2 个文件  ·  15 B"));
        assert!(transfers.registry.lock().unwrap().active.is_empty());
    }
}
