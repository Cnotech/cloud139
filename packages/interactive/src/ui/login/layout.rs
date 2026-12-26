use super::{Mode, ScanState, qr::Code};

pub(super) enum Layout<'a> {
    Stacked(&'a Code),
    Beside(&'a Code),
    Minimal(&'a Code),
    Message,
}

pub(super) fn choose(
    state: &ScanState,
    width: usize,
    height: usize,
    mode: Mode,
) -> Option<Layout<'_>> {
    let ScanState::Waiting(codes) = state else {
        return Some(Layout::Message);
    };
    let actions = mode == Mode::Interactive;
    if mode != Mode::Minimal {
        for code in codes.iter() {
            if width >= (code.width + 4).max(49)
                && height >= code.rows.len() + if actions { 6 } else { 4 }
            {
                return Some(Layout::Stacked(code));
            }
        }
        for code in codes.iter() {
            if width >= code.width + 31
                && height >= code.rows.len().max(if actions { 14 } else { 9 })
            {
                return Some(Layout::Beside(code));
            }
        }
    }
    if !actions {
        return codes
            .iter()
            .find(|code| width >= code.width && height > code.rows.len())
            .map(Layout::Minimal);
    }
    None
}
