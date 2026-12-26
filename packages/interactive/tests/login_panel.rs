use cloud139_interactive::ui::login::{Codes, LoginPanel, Mode, ScanState};
use ratatui::{buffer::Buffer, layout::Rect, style::Color, widgets::Widget};

const SAMPLE: &str = "https://yun.139.com/w/#/qrcLogin?sID=TestQrNoAuth0123&dID=abcdef0123456789abcdef0123456789&cType=9";

#[test]
fn login_panel_keeps_the_complete_code_and_quiet_zone_across_resizes() {
    let state = ScanState::Waiting(Codes::new(SAMPLE).unwrap());
    for mode in [Mode::Command, Mode::Interactive, Mode::Minimal] {
        for (cols, rows, width, height) in [(80, 24, 45, 23), (100, 34, 49, 25), (80, 24, 45, 23)] {
            let panel = LoginPanel::new(&state, cols, rows, mode, "📱 扫码登录").unwrap();
            let area = Rect::new(0, 0, cols, rows);
            let mut buffer = Buffer::empty(area);
            (&panel).render(area, &mut buffer);
            let mut code = Vec::new();
            for y in 0..rows {
                let row: String = (0..cols)
                    .map(|x| &buffer[(x, y)])
                    .filter(|cell| cell.bg == Color::White)
                    .map(|cell| cell.symbol())
                    .collect();
                if !row.is_empty() {
                    assert_eq!(row.chars().count(), width);
                    assert!(row.starts_with("    ") && row.ends_with("    "));
                    code.push(row);
                }
            }
            assert_eq!(code.len(), height);
            assert!(code.iter().take(2).all(|line| line.trim().is_empty()));
            assert!(code.last().unwrap().trim().is_empty());
            assert!(code.iter().any(|line| line.contains('█')));
            assert!(
                panel
                    .lines()
                    .iter()
                    .all(|line| line.width() <= cols as usize)
            );
        }
        assert!(LoginPanel::new(&state, 44, 24, mode, "扫码登录").is_none());
    }
}

#[test]
fn login_panel_replaces_the_code_with_one_status_without_terminal_shortcuts() {
    for state in [ScanState::Loading, ScanState::Scanned, ScanState::Verifying] {
        let panel = LoginPanel::new(&state, 80, 24, Mode::Command, "扫码登录").unwrap();
        let text: String = panel.lines().iter().map(ToString::to_string).collect();
        assert_eq!(text.matches(state.message()).count(), 1);
        assert!(!text.contains(['▀', '▄', '█']));
        assert!(!text.contains("Esc") && !text.contains("F8"));
    }
}
