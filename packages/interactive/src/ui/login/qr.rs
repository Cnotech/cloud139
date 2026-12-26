use qrcode::{EcLevel, QrCode, render::unicode::Dense1x2};

pub(super) struct Code {
    pub width: usize,
    pub rows: Vec<String>,
}

/// 两种纠错等级均保留四模块静区。切换窗口大小时复用已编码的图案。
pub struct Codes(Vec<Code>);

impl Codes {
    pub fn new(url: &str) -> Option<Self> {
        let codes: Vec<_> = [EcLevel::M, EcLevel::L]
            .into_iter()
            .filter_map(|level| QrCode::with_error_correction_level(url, level).ok())
            .map(|code| Code {
                width: code.width() + 8,
                rows: code
                    .render::<Dense1x2>()
                    .quiet_zone(true)
                    .build()
                    .lines()
                    .map(str::to_owned)
                    .collect(),
            })
            .collect();
        (!codes.is_empty()).then_some(Self(codes))
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = &Code> {
        self.0.iter()
    }
}
