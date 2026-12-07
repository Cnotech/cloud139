use super::console::Console;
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

impl Transfers {
    pub(crate) fn new(console: Console) -> Self {
        Self {
            console,
            registry: Arc::default(),
        }
    }

    pub(crate) fn start_ticker(&self) -> JoinHandle<()> {
        let transfers = self.clone();
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval_at(
                tokio::time::Instant::now() + PROGRESS_INTERVAL,
                PROGRESS_INTERVAL,
            );
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                ticker.tick().await;
                let Ok(mut registry) = transfers.registry.lock() else {
                    break;
                };
                for (&id, state) in &mut registry.active {
                    if state.dirty {
                        state.emit(transfers.console, id, "transfer_progress", None);
                        state.dirty = false;
                    }
                }
            }
        })
    }

    pub(crate) fn make(&self, path: &str, size: u64) -> Option<Progress> {
        let mut registry = self.registry.lock().ok()?;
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
        let transfers = Transfers::new(Console::new(OutputFormat::Text, "upload"));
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
}
