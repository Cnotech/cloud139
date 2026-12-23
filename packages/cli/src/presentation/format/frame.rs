//! 列表和同步预览共用的圆角边框。放不下整行时保留完整正文。
use console::measure_text_width as width;
use std::io::{self, Write};

pub(in crate::presentation) struct Frame(Option<usize>);

impl Frame {
    pub(in crate::presentation) fn start(
        out: &mut dyn Write,
        title: &str,
        columns: usize,
        minimum: usize,
        preferred: usize,
    ) -> io::Result<Self> {
        let title_width = width(title) + 5;
        let required = minimum.max(title_width);
        if required > columns {
            writeln!(out, "{title}")?;
            return Ok(Self(None));
        }
        let frame = preferred.max(required).min(columns);
        writeln!(
            out,
            "\x1b[90m╭─\x1b[0m \x1b[1m{title}\x1b[0m \x1b[90m{}╮\x1b[0m",
            "─".repeat(frame - title_width)
        )?;
        Ok(Self(Some(frame)))
    }

    pub(in crate::presentation) fn row(&self, out: &mut dyn Write, text: &str) -> io::Result<()> {
        if let Some(frame) = self.0 {
            let padding = " ".repeat((frame - 4).saturating_sub(width(text)));
            writeln!(out, "\x1b[90m│\x1b[0m {text}{padding} \x1b[90m│\x1b[0m")
        } else {
            writeln!(out, "{text}")
        }
    }

    pub(in crate::presentation) fn separator(&self, out: &mut dyn Write) -> io::Result<()> {
        if let Some(frame) = self.0 {
            writeln!(out, "\x1b[90m├{}┤\x1b[0m", "─".repeat(frame - 2))?;
        }
        Ok(())
    }

    pub(in crate::presentation) fn finish(self, out: &mut dyn Write) -> io::Result<()> {
        if let Some(frame) = self.0 {
            writeln!(out, "\x1b[90m╰{}╯\x1b[0m", "─".repeat(frame - 2))?;
        }
        Ok(())
    }
}
