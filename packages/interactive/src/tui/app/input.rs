use super::{App, Dialog, Field, Hit, Page, PickPurpose, Row, picker_parent};
use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::Position;
use std::time::{Duration, Instant};

impl App {
    pub(in crate::tui) fn input(&mut self, event: Event) {
        if self.submitting.is_some() {
            return;
        }
        match event {
            Event::Key(key) => self.key(key),
            Event::Mouse(mouse) => self.mouse(mouse),
            Event::Paste(value) => {
                if let Some(Dialog::Input {
                    value: field,
                    at,
                    field: kind,
                    ..
                }) = self.dialogs.last_mut()
                {
                    if matches!(kind, Field::Download(Some(_))) {
                        return;
                    }
                    let multiline = matches!(kind, Field::UploadPath | Field::RuleExcludes(_));
                    let value: String = value
                        .chars()
                        .filter(|&c| !c.is_control() || (multiline && c == '\n'))
                        .collect();
                    field.insert_str(*at, &value);
                    *at += value.len();
                } else if self.dialogs.is_empty() && !self.small && (self.wide || !self.nav) {
                    self.pasted_paths(&value);
                }
            }
            _ => {}
        }
    }

    fn key(&mut self, key: KeyEvent) {
        if key.kind == KeyEventKind::Release {
            return;
        }
        if self.small {
            if key.code == KeyCode::Esc && !self.dialogs.is_empty() {
                self.close_dialog();
            } else if key.code == KeyCode::Char('q') && self.dialogs.is_empty() {
                self.request_exit();
            }
            return;
        }
        if !self.dialogs.is_empty() {
            self.dialog_key(key);
            return;
        }
        let code = key.code;
        if key.kind == KeyEventKind::Repeat
            && !matches!(
                code,
                KeyCode::Up | KeyCode::Down | KeyCode::PageUp | KeyCode::PageDown
            )
        {
            return;
        }
        if code == KeyCode::Char('q') {
            self.request_exit();
            return;
        }
        if code == KeyCode::Char('?') {
            self.help();
            return;
        }
        if !self.ready() {
            match code {
                KeyCode::Char('r') => self.start_login(),
                KeyCode::Esc => self.cancel_login(),
                _ => {}
            }
            return;
        }
        if let KeyCode::Char(value @ '1'..='5') = code {
            self.set_page(Page::ALL[value as usize - '1' as usize]);
            self.nav = false;
            return;
        }
        if code == KeyCode::Char('m') && (self.nav || !self.wide) {
            self.tools = None;
            self.nav = !self.nav;
            return;
        }
        if self.nav {
            match code {
                KeyCode::Up => self.set_page(self.page.shift(-1)),
                KeyCode::Down => self.set_page(self.page.shift(1)),
                KeyCode::Esc | KeyCode::Right | KeyCode::Enter => self.nav = false,
                _ => {}
            }
            return;
        }
        if let Some(index) = self.tools {
            let count = self.toolbar().len();
            match code {
                KeyCode::Left => self.tools = (count > 0).then(|| index.saturating_sub(1)),
                KeyCode::Right => self.tools = (count > 0).then(|| (index + 1).min(count - 1)),
                KeyCode::Down | KeyCode::Esc | KeyCode::Tab | KeyCode::BackTab => self.tools = None,
                KeyCode::Enter => {
                    if let Some((key, _)) = self.toolbar().get(index) {
                        self.page_key(*key);
                    }
                }
                _ => self.page_key(code),
            }
            return;
        }
        match code {
            KeyCode::Left => self.nav = true,
            KeyCode::Tab | KeyCode::BackTab if !self.toolbar().is_empty() => self.tools = Some(0),
            _ => self.page_key(code),
        }
    }

    fn dialog_key(&mut self, key: KeyEvent) {
        let code = key.code;
        if matches!(code, KeyCode::Esc) {
            if key.kind != KeyEventKind::Repeat {
                self.close_dialog();
            }
            return;
        }
        match self.dialogs.last_mut() {
            Some(Dialog::Input {
                value, at, field, ..
            }) => {
                if matches!(field, Field::Download(Some(_)))
                    || key.kind == KeyEventKind::Repeat
                        && matches!(code, KeyCode::Enter | KeyCode::F(9))
                {
                    return;
                }
                match code {
                    KeyCode::Enter
                        if key.modifiers.contains(KeyModifiers::SHIFT)
                            && matches!(field, Field::UploadPath | Field::RuleExcludes(_)) =>
                    {
                        value.insert(*at, '\n');
                        *at += 1;
                    }
                    KeyCode::Enter | KeyCode::F(9) => self.input_submit(),
                    KeyCode::Tab if matches!(field, Field::Download(_)) => {
                        let path = value.clone();
                        self.close_dialog();
                        self.picker(PickPurpose::DefaultDownload, super::View::Local(path));
                    }
                    KeyCode::Tab if matches!(field, Field::Search { .. }) => {
                        if let Field::Search { scoped } = field {
                            *scoped = !*scoped;
                        }
                    }
                    _ => edit_text(value, at, key),
                }
            }
            Some(Dialog::Files(menu)) => {
                if let Some(delta) = movement(code) {
                    menu.selected = menu
                        .selected
                        .saturating_add_signed(delta)
                        .min(menu.actions.len() - 1);
                } else if key.kind != KeyEventKind::Repeat {
                    match code {
                        KeyCode::Char('e') if menu.path_shortcut => {
                            self.close_dialog();
                            self.page_key(code);
                        }
                        KeyCode::Tab | KeyCode::Right => {
                            menu.selected = (menu.selected + 1) % menu.actions.len()
                        }
                        KeyCode::BackTab | KeyCode::Left => {
                            menu.selected = menu.selected.saturating_sub(1)
                        }
                        KeyCode::Enter => {
                            let index = menu.selected;
                            self.activate(index);
                        }
                        _ => {
                            if let Some(index) =
                                menu.actions.iter().position(|(_, _, key)| *key == code)
                            {
                                self.activate(index);
                            }
                        }
                    }
                }
            }
            Some(Dialog::Text {
                content: super::Content::Rule(rule),
                ..
            }) if code == KeyCode::Delete && key.kind != KeyEventKind::Repeat => {
                let choice = super::Choice::RuleDelete(*rule.clone());
                self.close_dialog();
                self.special_choice(choice);
            }
            Some(Dialog::Text { content, .. })
                if content.has_record()
                    && code == KeyCode::Char('i')
                    && key.kind != KeyEventKind::Repeat =>
            {
                self.open_record();
            }
            Some(Dialog::Text {
                buttons,
                button,
                scroll,
                ..
            }) => match code {
                KeyCode::Left | KeyCode::BackTab => *button = button.saturating_sub(1),
                KeyCode::Right | KeyCode::Tab if !buttons.is_empty() => {
                    *button = (*button + 1) % buttons.len()
                }
                KeyCode::Enter if key.kind != KeyEventKind::Repeat => {
                    let selected = *button;
                    self.activate(selected);
                }
                KeyCode::Up => *scroll = scroll.saturating_sub(1),
                KeyCode::Down => *scroll = scroll.saturating_add(1),
                _ if key.kind != KeyEventKind::Repeat => {
                    if let Some(index) = buttons.iter().position(|(label, _)| {
                        super::shortcut(label).is_some_and(|(binding, _)| binding == code)
                    }) {
                        self.activate(index);
                    }
                }
                _ => {}
            },
            Some(Dialog::Checking(check)) => {
                if check.error.is_some()
                    && key.kind != KeyEventKind::Repeat
                    && matches!(code, KeyCode::Enter | KeyCode::F(9))
                {
                    self.retry_check();
                }
            }
            Some(Dialog::Picker(picker)) => {
                if let Some(delta) = movement(code) {
                    let count = picker.listing.count(picker_parent(picker));
                    picker.listing.cursor.shift(delta, count);
                    return;
                }
                if key.kind == KeyEventKind::Repeat {
                    return;
                }
                match code {
                    KeyCode::Enter => self.picker_open(),
                    KeyCode::Left | KeyCode::Backspace => self.picker_up(),
                    KeyCode::Char(' ') => self.picker_check(),
                    KeyCode::Char('e') => self.picker_path(),
                    KeyCode::Char('t') => self.picker_target(),
                    KeyCode::Char('a') if matches!(picker.purpose, PickPurpose::Source) => self
                        .text_input("输入来源路径（每行一项）", Field::UploadPath, String::new()),
                    KeyCode::Char('x') if matches!(picker.purpose, PickPurpose::Source) => {
                        picker.selected.pop();
                    }
                    KeyCode::F(9) => self.picker_confirm(),
                    _ => {}
                }
            }
            Some(Dialog::Review {
                button,
                cursor,
                plan,
                conflict_task,
                ..
            }) => {
                if code == KeyCode::Char('r')
                    && self.dialog_error.is_some()
                    && key.kind != KeyEventKind::Repeat
                {
                    self.recheck_review();
                    return;
                }
                if conflict_task.is_some()
                    && plan.rows.len() == 1
                    && matches!(code, KeyCode::Up | KeyCode::Down | KeyCode::Char('1'..='9'))
                {
                    if key.kind != KeyEventKind::Repeat {
                        self.review_decision(code);
                    }
                    return;
                }
                if let Some(delta) = movement(code) {
                    cursor.shift(delta, plan.rows.len());
                    return;
                }
                match code {
                    KeyCode::Char('[') => self.preview_page(false),
                    KeyCode::Char(']') => self.preview_page(true),
                    KeyCode::Left | KeyCode::BackTab => *button = 0,
                    KeyCode::Right | KeyCode::Tab => *button = 1 - *button,
                    KeyCode::Enter if key.kind != KeyEventKind::Repeat => {
                        let selected = *button;
                        self.activate(selected);
                    }
                    KeyCode::Char(' ') if key.kind != KeyEventKind::Repeat => {
                        self.review_decision(code)
                    }
                    KeyCode::Char('t') if key.kind != KeyEventKind::Repeat => {
                        self.retarget_review()
                    }
                    KeyCode::Backspace if key.kind != KeyEventKind::Repeat => self.back_review(),
                    _ => {}
                }
            }
            None => {}
        }
    }

    fn mouse(&mut self, mouse: MouseEvent) {
        let point = Position::new(mouse.column, mouse.row);
        let target = self
            .hits
            .iter()
            .rev()
            .find(|(area, _)| area.contains(point))
            .map(|(_, hit)| *hit);
        let Some(target) = target else { return };
        match mouse.kind {
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                let amount = if matches!(mouse.kind, MouseEventKind::ScrollDown) {
                    1
                } else {
                    -1
                };
                if self.dialogs.is_empty() {
                    if matches!(target, Hit::Nav(_) | Hit::NavArea) {
                        self.nav = true;
                        self.set_page(self.page.shift(amount));
                    } else if matches!(
                        target,
                        Hit::Body | Hit::Row(_) | Hit::Check(_) | Hit::Pause(_)
                    ) {
                        self.nav = false;
                        self.tools = None;
                        self.page_key(if amount == 1 {
                            KeyCode::Down
                        } else {
                            KeyCode::Up
                        });
                    }
                } else if matches!(
                    target,
                    Hit::PickerRow(_) | Hit::PickerCheck(_) | Hit::PlanRow(_) | Hit::Body
                ) {
                    self.dialog_key(KeyEvent::new(
                        if amount == 1 {
                            KeyCode::Down
                        } else {
                            KeyCode::Up
                        },
                        KeyModifiers::NONE,
                    ));
                }
            }
            MouseEventKind::Down(MouseButton::Left) => {
                let now = Instant::now();
                let double = self.last_click.is_some_and(|(last, time)| {
                    last == target && now.duration_since(time) <= Duration::from_millis(400)
                });
                self.last_click = Some((target, now));
                self.click(target, double);
            }
            _ => {}
        }
    }

    fn click(&mut self, hit: Hit, double: bool) {
        if !self.dialogs.is_empty() {
            match hit {
                Hit::Key(key) => self.dialog_key(KeyEvent::new(key, KeyModifiers::NONE)),
                Hit::DialogButton(index) => self.activate(index),
                Hit::PickerRow(index) | Hit::PickerCheck(index) => {
                    if let Some(Dialog::Picker(picker)) = self.dialogs.last_mut() {
                        picker.listing.cursor.index = index;
                        if matches!(hit, Hit::PickerCheck(_)) {
                            self.picker_check();
                        } else if index == 0 && picker_parent(picker) {
                            self.picker_up();
                        } else {
                            self.picker_open();
                        }
                    }
                }
                Hit::PlanRow(index) => {
                    if let Some(Dialog::Review { cursor, .. }) = self.dialogs.last_mut() {
                        cursor.index = index;
                        if double {
                            self.review_decision(KeyCode::Char(' '));
                        }
                    }
                }
                _ => {}
            }
            return;
        }
        match hit {
            Hit::Nav(page) => {
                self.nav = self.wide;
                self.set_page(page);
            }
            Hit::NavArea => {
                self.nav = true;
                self.tools = None;
            }
            Hit::Pause(index) if self.page == Page::Transfers => {
                self.nav = false;
                self.tools = None;
                self.transfer.index = index;
                self.page_key(KeyCode::Char(' '));
            }
            Hit::Key(KeyCode::Esc) if self.nav && !self.wide => self.nav = false,
            Hit::Key(key) => {
                if !matches!(key, KeyCode::Char('m' | 'q' | '?' | '1'..='5')) && self.ready() {
                    self.nav = false;
                    self.tools = None;
                    self.page_key(key);
                } else {
                    self.key(KeyEvent::new(key, KeyModifiers::NONE));
                }
            }
            Hit::Row(index) | Hit::Check(index) => {
                self.nav = false;
                self.tools = None;
                self.page_cursor().index = index;
                if self.ready()
                    && self.page == Page::Files
                    && matches!(self.files.row(index, self.has_parent()), Some(Row::Parent))
                {
                    self.up_files();
                    return;
                }
                let prompt = match self.page {
                    Page::Files => {
                        matches!(self.files.row(index, self.has_parent()), Some(Row::More))
                    }
                    Page::Trash => matches!(self.trash.row(index, false), Some(Row::More)),
                    Page::Settings => true,
                    _ => false,
                };
                if matches!(hit, Hit::Check(_)) {
                    self.page_key(KeyCode::Char(' '));
                } else if double || prompt {
                    self.page_key(KeyCode::Enter);
                }
            }
            Hit::Body => self.nav = false,
            _ => {}
        }
    }
}

fn edit_text(value: &mut String, at: &mut usize, key: KeyEvent) {
    let previous = value[..*at]
        .char_indices()
        .next_back()
        .map_or(0, |(index, _)| index);
    let next = value[*at..]
        .chars()
        .next()
        .map_or(*at, |c| *at + c.len_utf8());
    match key.code {
        KeyCode::Left => *at = previous,
        KeyCode::Right => *at = next,
        KeyCode::Home => *at = 0,
        KeyCode::End => *at = value.len(),
        KeyCode::Backspace => {
            value.replace_range(previous..*at, "");
            *at = previous;
        }
        KeyCode::Delete => value.replace_range(*at..next, ""),
        KeyCode::Char(ch) if key.modifiers.contains(KeyModifiers::CONTROL) && ch == 'a' => *at = 0,
        KeyCode::Char(ch) if key.modifiers.contains(KeyModifiers::CONTROL) && ch == 'u' => {
            value.replace_range(..*at, "");
            *at = 0;
        }
        KeyCode::Char(ch)
            if !ch.is_control()
                && !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
        {
            value.insert(*at, ch);
            *at += ch.len_utf8();
        }
        _ => {}
    }
}

pub(super) fn movement(code: KeyCode) -> Option<isize> {
    match code {
        KeyCode::Up => Some(-1),
        KeyCode::Down => Some(1),
        KeyCode::PageUp => Some(-10),
        KeyCode::PageDown => Some(10),
        KeyCode::Home => Some(-isize::MAX),
        KeyCode::End => Some(isize::MAX),
        _ => None,
    }
}
