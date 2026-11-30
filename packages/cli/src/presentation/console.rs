use crate::cli::OutputFormat;
use serde::Serialize;
use std::io::{self, Write};

#[derive(Clone, Copy)]
pub(crate) struct Console {
    pub(crate) format: OutputFormat,
    command: &'static str,
}

impl Console {
    pub(crate) fn new(format: OutputFormat, command: &'static str) -> Self {
        Self { format, command }
    }

    pub(crate) fn event(&self, event: &'static str, data: impl Serialize) -> anyhow::Result<()> {
        if self.format == OutputFormat::Ndjson {
            #[derive(Serialize)]
            struct Record<T> {
                schema_version: u8,
                command: &'static str,
                event: &'static str,
                #[serde(flatten)]
                data: T,
            }
            write_line(&Record {
                schema_version: 1,
                command: self.command,
                event,
                data,
            })?;
        }
        Ok(())
    }

    pub(crate) fn result(&self, data: impl Serialize) -> anyhow::Result<()> {
        match self.format {
            OutputFormat::Text => Ok(()),
            OutputFormat::Json => write_line(&data),
            OutputFormat::Ndjson => {
                #[derive(Serialize)]
                struct ResultData<T> {
                    result: T,
                }
                self.event("result", ResultData { result: data })
            }
        }
    }
}

fn write_line(value: &impl Serialize) -> anyhow::Result<()> {
    let mut line = serde_json::to_vec(value)?;
    line.push(b'\n');
    let mut stdout = io::stdout().lock();
    stdout.write_all(&line)?;
    stdout.flush()?;
    Ok(())
}
