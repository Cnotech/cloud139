use super::dialogs::ConflictSelection;
use super::{App, Dialog, Field, Hit, Page, Row, picker_parent};
use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::Position;
use std::time::{Duration, Instant};

impl App {
    pub(in crate::tui) fn input(&mut self, event: Event) {
        if self.share.is_some() {
            self.share_input(event);
            return;
        }
        if self.submitting.is_some() {
            return;
        }
        match event {
            Event::Key(key) => self.key(key),
            Event::Mouse(mouse) => self.mouse(mouse),
            Event::Paste(value) => {
                if let Some(Dialog::Login(login)) = self.dialogs.last_mut() {
                    login.paste(&value);
                } else if let Some(Dialog::Input {
                    value: field,
                    at,
                    field: kind,
                    button,
                    ..
                }) = self.dialogs.last_mut()
                {
                    let multiline = matches!(kind, Field::UploadPath);
                    let value: String = value
                        .chars()
                        .filter(|&c| !c.is_control() || (multiline && c == '\n'))
                        .collect();
                    *button = None;
                    field.insert_str(*at, &value);
                    *at += value.len();
                } else if let Some(Dialog::Picker(p)) = self.dialogs.last_mut()
                    && p.chosen.is_none()
                {
                    p.append_filter(value.chars());
                } else if self.ready()
                    && self.dialogs.is_empty()
                    && !self.small
                    && (self.wide || !self.nav)
                {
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
                self.escape_dialog();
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
        if code == KeyCode::F(8) && self.ready() {
            self.dialogs.push(Dialog::Background(Default::default()));
            return;
        }
        if code == KeyCode::Char('?') {
            self.help();
            return;
        }
        if !self.ready() {
            match code {
                KeyCode::Char('r') | KeyCode::F(8)
                    if self.connected
                        && matches!(
                            self.account,
                            super::Account::Missing | super::Account::Expired
                        ) =>
                {
                    if code == KeyCode::F(8) {
                        self.open_token_login();
                    } else {
                        self.open_login();
                    }
                }
                _ => {}
            }
            return;
        }
        if let KeyCode::Char(value @ '1'..='5') = code {
            self.set_page(Page::ALL[value as usize - '1' as usize]);
            self.nav = false;
            return;
        }
        if code == KeyCode::Char('m') && (self.nav || !self.wide && self.page != Page::Files) {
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
                        let key = *key;
                        self.tools = None;
                        self.page_key(key);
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

    fn escape_dialog(&mut self) {
        if let Some(Dialog::Picker(p)) = self.dialogs.last_mut()
            && p.chosen.is_none()
            && p.filtering()
        {
            p.clear_filter();
        } else {
            self.close_dialog();
        }
    }

    fn dialog_key(&mut self, key: KeyEvent) {
        let code = key.code;
        let plain_press = key.kind == KeyEventKind::Press && key.modifiers.is_empty();
        if matches!(code, KeyCode::Esc) {
            if key.kind != KeyEventKind::Repeat {
                self.escape_dialog();
            }
            return;
        }
        match self.dialogs.last_mut() {
            Some(Dialog::Advanced(_)) => self.advanced_key(key),
            Some(Dialog::Login(_)) => self.login_key(key),
            Some(Dialog::Input {
                value,
                at,
                field,
                button,
                ..
            }) => {
                if key.kind == KeyEventKind::Repeat
                    && matches!(code, KeyCode::Enter | KeyCode::F(9))
                {
                    return;
                }
                if button.is_none()
                    && code == KeyCode::Tab
                    && key.modifiers.is_empty()
                    && let Field::Search { scoped } = field
                {
                    *scoped = !*scoped;
                    return;
                }
                let paths = matches!(field, Field::UploadPath);
                if move_focus(button, if paths { 3 } else { 2 }, key) {
                    return;
                }
                match code {
                    KeyCode::Enter if *button == Some(0) => self.close_dialog(),
                    KeyCode::F(8) if paths && plain_press => self.upload_paths(true),
                    KeyCode::Enter if paths && *button == Some(1) && plain_press => {
                        self.upload_paths(true)
                    }
                    KeyCode::Enter
                        if button.is_none()
                            && key.modifiers.contains(KeyModifiers::SHIFT)
                            && matches!(field, Field::UploadPath) =>
                    {
                        value.insert(*at, '\n');
                        *at += 1;
                    }
                    KeyCode::Enter | KeyCode::F(9) => {
                        *button = None;
                        self.input_submit();
                    }
                    KeyCode::Char(_)
                    | KeyCode::Home
                    | KeyCode::End
                    | KeyCode::Backspace
                    | KeyCode::Delete => {
                        *button = None;
                        edit_text(value, at, key);
                    }
                    _ if button.is_none() => edit_text(value, at, key),
                    _ => {}
                }
            }
            Some(Dialog::Background(_)) => self.background_key(key),
            Some(dialog @ (Dialog::Files(_) | Dialog::Sort(_) | Dialog::TaskMenu { .. })) => {
                let (selected, count, shortcut) = match dialog {
                    Dialog::TaskMenu { actions, selected } => {
                        let shortcut = actions
                            .iter()
                            .position(|(_, choice)| choice.shortcut().0 == code);
                        (selected, actions.len(), shortcut)
                    }
                    Dialog::Files(menu) => {
                        let code = if code == KeyCode::Char('M') {
                            KeyCode::Char('m')
                        } else {
                            code
                        };
                        if matches!(
                            code,
                            KeyCode::Tab | KeyCode::Right | KeyCode::BackTab | KeyCode::Left
                        ) {
                            if plain_press || code == KeyCode::BackTab {
                                let end = menu.actions.len();
                                let start = menu.footer_start;
                                let pos = if menu.selected == end {
                                    start
                                } else if menu.selected >= start {
                                    menu.selected + 1
                                } else {
                                    menu.selected
                                };
                                let next = if matches!(code, KeyCode::Tab | KeyCode::Right) {
                                    (pos + 1) % (end + 1)
                                } else {
                                    pos.checked_sub(1).unwrap_or(end)
                                };
                                menu.selected = if next == start {
                                    end
                                } else if next > start {
                                    next - 1
                                } else {
                                    next
                                };
                            }
                            return;
                        }
                        let shortcut = menu.actions.iter().position(|(_, _, key)| *key == code);
                        (&mut menu.selected, menu.actions.len(), shortcut)
                    }
                    Dialog::Sort(menu) if self.sorting.is_none() => {
                        (&mut menu.selected, super::SORTS.len(), None)
                    }
                    _ => return,
                };
                if let Some(delta) = movement(code) {
                    *selected = selected.saturating_add_signed(delta).min(count - 1);
                } else if key.kind != KeyEventKind::Repeat {
                    match code {
                        KeyCode::Tab | KeyCode::Right => *selected = (*selected + 1) % (count + 1),
                        KeyCode::BackTab | KeyCode::Left => {
                            *selected = selected.checked_sub(1).unwrap_or(count)
                        }
                        KeyCode::Enter if *selected == count => self.close_dialog(),
                        KeyCode::Enter => {
                            let index = *selected;
                            self.activate(index);
                        }
                        _ => {
                            if let Some(index) = shortcut {
                                self.activate(index);
                            }
                        }
                    }
                }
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
                KeyCode::Enter if plain_press => {
                    let selected = *button;
                    self.activate(selected);
                }
                KeyCode::Up => *scroll = scroll.saturating_sub(1),
                KeyCode::Down => *scroll = scroll.saturating_add(1),
                _ if plain_press => {
                    if let Some(index) = buttons
                        .iter()
                        .position(|(_, choice)| choice.shortcut().0 == code)
                    {
                        self.activate(index);
                    }
                }
                _ => {}
            },
            Some(Dialog::Checking(check)) => {
                if code == KeyCode::Char('a')
                    && plain_press
                    && matches!(check.draft.op, crate::protocol::Operation::Sync(_))
                {
                    self.open_advanced();
                    return;
                }
                if check.error.is_some()
                    && key.kind != KeyEventKind::Repeat
                    && matches!(code, KeyCode::Enter | KeyCode::F(9))
                {
                    self.retry_check();
                }
            }
            Some(Dialog::Picker(picker)) => {
                if let Some(cursor) = &mut picker.chosen {
                    if let Some(delta) = movement(code) {
                        cursor.shift(delta, picker.selected.len());
                    } else if plain_press {
                        match code {
                            KeyCode::Char(' ') if cursor.index < picker.selected.len() => {
                                picker.selected.remove(cursor.index);
                                cursor.shift(0, picker.selected.len());
                            }
                            KeyCode::Enter => self.close_dialog(),
                            _ => {}
                        }
                    }
                    return;
                }
                if let Some(delta) = movement(code) {
                    if picker.button.take().is_some() && matches!(code, KeyCode::Up | KeyCode::Down)
                    {
                        return;
                    }
                    if let Some((id, page)) = picker.advance(delta) {
                        self.browse(id, page);
                    }
                    return;
                }
                if let KeyCode::Char(ch) = code
                    && ch != ' '
                    && !ch.is_control()
                    && (key.modifiers - KeyModifiers::SHIFT).is_empty()
                {
                    picker.append_filter(std::iter::once(ch));
                    return;
                }
                if code == KeyCode::Backspace && picker.filtering() {
                    picker.erase_filter_char();
                    return;
                }
                if key.kind == KeyEventKind::Repeat {
                    return;
                }
                if move_focus(&mut picker.button, picker.actions.len(), key) {
                    return;
                }
                let code = match (picker.button, code) {
                    (Some(i), KeyCode::Enter) => picker.actions[i].2,
                    (Some(i), KeyCode::Char(' ')) if picker.actions[i].2 != code => return,
                    _ => code,
                };
                match code {
                    KeyCode::Esc => self.escape_dialog(),
                    KeyCode::Enter => self.picker_open(),
                    KeyCode::Left | KeyCode::Backspace => self.picker_up(),
                    KeyCode::Char(' ') if plain_press && picker.is_source() => {
                        picker.button = None;
                        self.picker_check();
                    }
                    KeyCode::F(8) if plain_press => self.picker_path(),
                    KeyCode::F(7) if plain_press && picker.is_source() => {
                        picker.chosen = Some(Default::default());
                        picker.button = None;
                        self.message.clear();
                    }
                    KeyCode::F(9) if plain_press => self.picker_confirm(),
                    _ => {}
                }
            }
            Some(Dialog::Review {
                loading: Some(_), ..
            }) => {
                if plain_press && code == KeyCode::Enter {
                    self.activate(0);
                }
            }
            Some(Dialog::Review {
                button,
                cursor,
                plan,
                draft,
                conflict_task,
                ..
            }) => {
                if conflict_task.is_some()
                    && plan.rows.len() == 1
                    && matches!(code, KeyCode::Up | KeyCode::Down)
                {
                    if key.kind != KeyEventKind::Repeat {
                        self.review_decision(if code == KeyCode::Up {
                            ConflictSelection::Previous
                        } else {
                            ConflictSelection::Next
                        });
                    }
                    return;
                }
                if let Some(delta) = movement(code) {
                    cursor.shift(delta, plan.rows.len());
                    if delta > 0 && cursor.index + 5 >= plan.rows.len() {
                        self.preview_more();
                    }
                    return;
                }
                let actions = super::ReviewAction::buttons(
                    draft,
                    conflict_task.is_some(),
                    self.dialog_error.is_some(),
                    false,
                );
                if plain_press && let Some(i) = actions.iter().position(|a| a.shortcut().0 == code)
                {
                    self.activate(i);
                    return;
                }
                match code {
                    KeyCode::Left | KeyCode::BackTab | KeyCode::Right | KeyCode::Tab => {
                        let back = matches!(code, KeyCode::Left | KeyCode::BackTab)
                            || (code == KeyCode::Tab
                                && key.modifiers.contains(KeyModifiers::SHIFT));
                        let step = if back { actions.len() - 1 } else { 1 };
                        *button = (*button + step) % actions.len();
                    }
                    KeyCode::Enter if plain_press => {
                        let selected = *button;
                        self.activate(selected);
                    }
                    KeyCode::Char(' ') if key.kind != KeyEventKind::Repeat => {
                        self.review_decision(ConflictSelection::Next)
                    }
                    KeyCode::Char('t') if plain_press && self.dialog_error.is_none() => {
                        self.retarget_review()
                    }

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
                    } else if matches!(target, Hit::Body | Hit::Row(_) | Hit::Check(_)) {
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
                    Hit::RuleMenu(_)
                        | Hit::RuleField(_)
                        | Hit::PickerRow(_)
                        | Hit::PickerCheck(_)
                        | Hit::PlanRow(_)
                        | Hit::BackgroundRow(_)
                        | Hit::Body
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
                Hit::Input | Hit::Key(_) => {
                    if let Some(Dialog::Login(login)) = self.dialogs.last_mut()
                        && matches!(hit, Hit::Input)
                    {
                        login.button = None;
                    }
                    if let Some(Dialog::Background(view)) = self.dialogs.last_mut() {
                        view.button = None;
                    }
                    if let Some(Dialog::Picker(picker)) = self.dialogs.last_mut()
                        && matches!(hit, Hit::Key(KeyCode::Char(' ')))
                    {
                        picker.button = None;
                    }
                    // 点击表单快捷键时按输入区的绑定执行。
                    if let Some(Dialog::Input { button, .. }) = self.dialogs.last_mut() {
                        *button = None;
                    }
                    if let Hit::Key(key) = hit {
                        self.dialog_key(KeyEvent::new(key, KeyModifiers::NONE));
                    }
                }
                Hit::RuleMenu(i) | Hit::RuleField(i) => {
                    if let Some(Dialog::Advanced(e)) = self.dialogs.last_mut() {
                        e.button = None;
                        if matches!(hit, Hit::RuleMenu(_)) {
                            e.section = i;
                            e.row = None;
                        } else {
                            e.row = Some(i);
                            self.advanced_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
                        }
                    }
                }
                Hit::DialogButton(index) => self.activate(index),
                Hit::PickerRow(index) | Hit::PickerCheck(index) => {
                    if let Some(Dialog::Picker(picker)) = self.dialogs.last_mut() {
                        picker.button = None;
                        if let Some(cursor) = &mut picker.chosen {
                            if index < picker.selected.len() {
                                cursor.index = index;
                                if matches!(hit, Hit::PickerCheck(_)) {
                                    picker.selected.remove(index);
                                    cursor.shift(0, picker.selected.len());
                                }
                            }
                            return;
                        }
                        picker.cursor_mut().index = index;
                        if matches!(hit, Hit::PickerCheck(_)) {
                            self.picker_check();
                        } else if index == 0 && picker_parent(picker) {
                            self.picker_up();
                        } else {
                            self.picker_open();
                        }
                    }
                }
                Hit::BackgroundRow(index) => {
                    if let Some(Dialog::Background(view)) = self.dialogs.last_mut() {
                        view.button = None;
                        view.cursor.index = index;
                        if double {
                            self.background_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
                        }
                    }
                }
                Hit::ConflictChoice(i) => self.review_decision(ConflictSelection::At(i)),
                Hit::PlanRow(index) => {
                    if let Some(Dialog::Review {
                        cursor,
                        loading: None,
                        ..
                    }) = self.dialogs.last_mut()
                    {
                        cursor.index = index;
                        if double {
                            self.review_decision(ConflictSelection::Next);
                        }
                    }
                }
                _ => {}
            }
            return;
        }
        match hit {
            Hit::Sort(order) => {
                self.nav = false;
                self.tools = None;
                self.sort_files(order);
            }
            Hit::Nav(page) => {
                self.nav = self.wide;
                self.set_page(page);
            }
            Hit::NavArea | Hit::Key(KeyCode::Left) => {
                self.nav = true;
                self.tools = None;
            }
            Hit::Key(KeyCode::Esc) if self.nav && !self.wide => self.nav = false,
            Hit::Key(key) => {
                if !matches!(
                    key,
                    KeyCode::F(8) | KeyCode::Char('m' | 'q' | '?' | '1'..='5')
                ) && self.ready()
                {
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

// None 表示正文（输入框或目录列表）。Tab 遍历正文与按钮，左右键只在按钮之间循环。
pub(super) fn move_focus(button: &mut Option<usize>, count: usize, key: KeyEvent) -> bool {
    let next = match (*button, key.code) {
        (current, KeyCode::Tab | KeyCode::BackTab) => {
            if key.code == KeyCode::BackTab || key.modifiers.contains(KeyModifiers::SHIFT) {
                current.map_or(Some(count - 1), |i| i.checked_sub(1))
            } else {
                current.map_or(Some(0), |i| (i + 1 < count).then_some(i + 1))
            }
        }
        (Some(i), KeyCode::Left) => Some((i + count - 1) % count),
        (Some(i), KeyCode::Right) => Some((i + 1) % count),
        (Some(_), KeyCode::Up | KeyCode::Down) => None,
        _ => return false,
    };
    if key.kind != KeyEventKind::Repeat {
        *button = next;
    }
    true
}

pub(super) fn edit_text(value: &mut String, at: &mut usize, key: KeyEvent) {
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
