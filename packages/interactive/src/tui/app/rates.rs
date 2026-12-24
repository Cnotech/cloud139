use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use crate::protocol::{Status, Task};

#[derive(Default)]
pub(in crate::tui) struct Rates {
    samples: HashMap<String, Sample>,
}

struct Sample {
    started: Instant,
    bytes: u64,
    speed: Option<u64>,
}

impl Rates {
    pub(super) fn update(&mut self, tasks: &[Task], now: Instant) {
        let previous = std::mem::take(&mut self.samples);
        for task in tasks.iter().filter(|task| task.status == Status::Running) {
            let sample = previous
                .get(&task.id)
                .filter(|sample| sample.bytes <= task.bytes);
            let sample = match sample {
                Some(sample) if sample.bytes == task.bytes => Sample { ..*sample },
                Some(sample) => {
                    let elapsed = now.saturating_duration_since(sample.started).as_secs_f64();
                    let speed = (elapsed > 0.0)
                        .then(|| ((task.bytes - sample.bytes) as f64 / elapsed) as u64);
                    Sample {
                        started: now,
                        bytes: task.bytes,
                        speed,
                    }
                }
                None => Sample {
                    started: now,
                    bytes: task.bytes,
                    speed: None,
                },
            };
            self.samples.insert(task.id.clone(), sample);
        }
    }

    pub(in crate::tui) fn speed(&self, task: &Task) -> Option<u64> {
        let sample = self.samples.get(&task.id)?;
        (sample.started.elapsed() < Duration::from_secs(3))
            .then_some(sample.speed)
            .flatten()
    }
}
