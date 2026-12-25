// Changing a name in place, without the text field of Windows: creating one and
// moving the keyboard to it took 15-60 ms. This one is drawn with the list.
use super::*;
use std::ops::Range;

pub(super) const BLINK: usize = 0x4e41;
// The control asks for a name after a second click, in the middle of its work.
pub(super) const NAME: u32 = WM_APP + 60;
// NTFS keeps no longer names.
const LONGEST: usize = 255;

#[derive(Clone, Default, PartialEq, Debug)]
struct Field {
    units: Vec<u16>,
    anchor: usize,
    caret: usize,
}
impl Field {
    // Typing replaces the name and keeps the extension.
    fn new(name: &str, folder: bool) -> Self {
        let stem = match name.rfind('.') {
            Some(dot) if dot > 0 && !folder => &name[..dot],
            _ => name,
        };
        Self {
            units: name.encode_utf16().collect(),
            anchor: 0,
            caret: stem.encode_utf16().count(),
        }
    }
    fn text(&self) -> String {
        String::from_utf16_lossy(&self.units)
    }
    fn chosen(&self) -> Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }
    fn go(&mut self, to: usize, extend: bool) {
        self.caret = to;
        if !extend {
            self.anchor = to;
        }
    }
    // The next place for the cursor. Emoji take two units.
    fn step(&self, right: bool) -> usize {
        let low = |i: usize| matches!(self.units.get(i), Some(0xdc00..=0xdfff));
        let mut at = self.caret;
        loop {
            at = if right {
                (at + 1).min(self.units.len())
            } else {
                at.saturating_sub(1)
            };
            if at == 0 || !low(at) {
                return at;
            }
        }
    }
    fn word(&self, right: bool) -> usize {
        let letter = |i: usize| {
            let unit = self.units[i] as u32;
            char::from_u32(unit).is_none_or(char::is_alphanumeric)
        };
        let mut at = self.caret;
        if right {
            while at < self.units.len() && letter(at) {
                at += 1;
            }
            while at < self.units.len() && !letter(at) {
                at += 1;
            }
        } else {
            while at > 0 && !letter(at - 1) {
                at -= 1;
            }
            while at > 0 && letter(at - 1) {
                at -= 1;
            }
        }
        at
    }
    // Puts the text in place of the selection. False when it cannot be a name.
    fn put(&mut self, text: &[u16]) -> bool {
        let chosen = self.chosen();
        if self.units.len() - chosen.len() + text.len() > LONGEST {
            return false;
        }
        let end = chosen.start + text.len();
        self.units.splice(chosen, text.iter().copied());
        self.go(end, false);
        true
    }
}

pub(super) struct Edit {
    path: String,
    name: String,
    index: i32,
    field: Field,
    past: Vec<Field>,
    // Where every unit starts, and how far a long name is scrolled.
    ends: Vec<i32>,
    shift: i32,
    lit: bool,
    dragging: bool,
}
impl Edit {
    fn reach(&self, unit: usize) -> i32 {
        if unit == 0 { 0 } else { self.ends[unit - 1] }
    }
}

pub fn forbidden(unit: u16) -> bool {
    unit < 32 || r#"\/:*?"<>|"#.encode_utf16().any(|c| c == unit)
}

impl List {
    // Items must not move under the open field.
    pub fn editing(&self) -> bool {
        self.edit.borrow().is_some()
    }
    #[cfg(test)]
    pub fn edited(&self) -> Option<String> {
        self.edit.borrow().as_ref().map(|edit| edit.field.text())
    }
    pub fn rename(&self) {
        let index = self.next_item(-1, LVNI_SELECTED);
        if index < 0 || !absolute(&self.path.borrow()) {
            return;
        }
        self.end_edit(true);
        let Some(entry) = self.at(index) else {
            return;
        };
        crate::focus(self.hwnd);
        self.state(index, LVIS_FOCUSED.0, LVIS_FOCUSED.0);
        send(self.hwnd, LVM_ENSUREVISIBLE, index as usize, 0);
        *self.edit.borrow_mut() = Some(Edit {
            path: self.full(&entry),
            name: entry.name.clone(),
            index,
            field: Field::new(&entry.name, entry.folder),
            past: Vec::new(),
            ends: Vec::new(),
            shift: 0,
            lit: true,
            dragging: false,
        });
        self.settle();
    }
    // Keeps this name and goes on to the file below or above.
    fn rename_beside(&self, down: bool) {
        let Some(index) = self.edit.borrow().as_ref().map(|edit| edit.index) else {
            return;
        };
        self.end_edit(true);
        let index = if down { index + 1 } else { index - 1 };
        if self.at(index).is_some() {
            self.select_only(index);
            self.rename();
        }
    }
    // Closes the field. The new name counts unless it was given up.
    pub fn end_edit(&self, keep: bool) {
        let Some(edit) = self.edit.take() else {
            return;
        };
        let name = edit.field.text().trim().to_string();
        unsafe {
            let _ = KillTimer(Some(self.hwnd), BLINK);
            if edit.dragging {
                let _ = ReleaseCapture();
            }
            if keep && !name.is_empty() && name != edit.name {
                // A failed rename shows a message, which must not run in here.
                let change = Box::into_raw(Box::new((edit.path, name)));
                let change = LPARAM(change as isize);
                let _ = PostMessageW(Some(self.parent), RENAMED, WPARAM(0), change);
            }
        }
        self.repaint();
    }
    // Shows the new name before the folder gets read again. False when another
    // folder is open by now.
    pub fn renamed(&self, old: &str, new: &str) -> bool {
        let mut found = false;
        for files in [&self.files, &self.whole] {
            let mut files = files.borrow_mut();
            if let Some(i) = files.iter().position(|f| self.full(f) == old) {
                Rc::make_mut(&mut files)[i].name = new.into();
                found = true;
            }
        }
        self.show_now();
        found
    }

    // Measures the text, keeps the cursor in sight and shows the field at once.
    fn settle(&self) {
        let Some(area) = self.measure_name() else {
            return;
        };
        let room = area.right - area.left - 2 * self.pad();
        if let Some(edit) = &mut *self.edit.borrow_mut() {
            let (at, all) = (edit.reach(edit.field.caret), edit.reach(edit.ends.len()));
            let most = (all - room).max(0);
            edit.shift = edit.shift.clamp((at - room).max(0), at.max(0)).min(most);
            edit.lit = true;
        }
        unsafe {
            // Counts from the last change, so the cursor stays lit while typing.
            SetTimer(Some(self.hwnd), BLINK, GetCaretBlinkTime().min(5000), None);
            // The whole strip, because a shorter name uncovers what is behind.
            let strip = RECT {
                left: 0,
                right: client(self.hwnd).right,
                ..area
            };
            let _ = InvalidateRect(Some(self.hwnd), Some(&strip), false);
            let _ = UpdateWindow(self.hwnd);
        }
    }
    fn measure_name(&self) -> Option<RECT> {
        unsafe {
            let dc = GetDC(Some(self.hwnd));
            let old = SelectObject(dc, HGDIOBJ(send(self.hwnd, WM_GETFONT, 0, 0) as *mut _));
            if let Some(edit) = &mut *self.edit.borrow_mut() {
                let units = &edit.field.units;
                let mut ends = vec![0; units.len()];
                if !units.is_empty() {
                    let (text, count) = (PCWSTR(units.as_ptr()), units.len() as i32);
                    let (place, mut all) = (Some(ends.as_mut_ptr()), SIZE::default());
                    let _ = GetTextExtentExPointW(dc, text, count, 0, None, place, &mut all);
                }
                edit.ends = ends;
            }
            SelectObject(dc, old);
            ReleaseDC(Some(self.hwnd), dc);
        }
        self.name_area()
    }
    fn pad(&self) -> i32 {
        self.px(6)
    }
    fn name_area(&self) -> Option<RECT> {
        let (index, text) = {
            let edit = self.edit.borrow();
            let edit = edit.as_ref()?;
            (edit.index, edit.reach(edit.ends.len()))
        };
        let (place, all) = (self.place(index), client(self.hwnd));
        let margin = self.px(4);
        let wide = (text + 2 * self.pad() + self.px(2)).max(self.px(104));
        if self.zoom.get() > 0 {
            let size = self.px(self.zoom.get()).min(256);
            let wide = wide.min(all.right - 2 * margin);
            let middle = (place.left + place.right) / 2;
            let left = (middle - wide / 2)
                .min(all.right - margin - wide)
                .max(margin);
            let top = place.top + ((place.bottom - place.top - size) / 2).max(0) + size;
            return Some(RECT {
                left,
                top: top + self.px(2),
                right: left + wide,
                bottom: top + self.px(26),
            });
        }
        // The text stays exactly where it was in the row.
        let left = place.left + self.label.get() + self.px(2) - self.pad();
        Some(RECT {
            left,
            top: place.top + self.px(1),
            right: (left + wide).min(all.right - margin),
            bottom: place.bottom - self.px(1),
        })
    }
    pub(super) fn draw_edit(&self, dc: HDC, fonts: &Fonts) {
        let Some(area) = self.name_area() else {
            return;
        };
        let edit = self.edit.borrow();
        let Some(edit) = edit.as_ref() else {
            return;
        };
        let line = self.px(1).max(1);
        theme::shape(dc, &area, self.px(5), theme::ACCENT, theme::PAPER);
        let inner = theme::inset(area, line, line);
        theme::shape(dc, &inner, self.px(4), theme::PAPER, theme::ACCENT);
        let text = theme::inset(area, self.pad(), self.px(4));
        let start = text.left - edit.shift;
        let chosen = edit.field.chosen();
        let marked = RECT {
            left: (start + edit.reach(chosen.start)).max(text.left),
            right: (start + edit.reach(chosen.end)).min(text.right),
            ..text
        };
        unsafe {
            let saved = SaveDC(dc);
            SelectObject(dc, fonts.tree.into());
            SetBkMode(dc, TRANSPARENT);
            let mut size = SIZE::default();
            let _ = GetTextExtentPoint32W(dc, &[b'X' as u16], &mut size);
            let top = (area.top + area.bottom - size.cy) / 2;
            let write = |part: &RECT, color| {
                let kept = SaveDC(dc);
                IntersectClipRect(dc, part.left, part.top, part.right, part.bottom);
                SetTextColor(dc, color);
                let _ = TextOutW(dc, start, top, &edit.field.units);
                let _ = RestoreDC(dc, kept);
            };
            // Letters may lean a little out of their places.
            write(&theme::inset(text, -line, 0), theme::INK);
            if marked.right > marked.left {
                theme::fill(dc, &marked, theme::ACCENT);
                write(&marked, theme::PAPER);
            }
            let _ = RestoreDC(dc, saved);
        }
        if edit.lit {
            let at = start + edit.reach(edit.field.caret);
            let caret = RECT {
                left: at,
                right: at + line,
                ..text
            };
            theme::fill(dc, &caret, theme::INK);
        }
    }

    // Changes the text or the cursor.
    fn change(&self, how: impl FnOnce(&mut Field) -> bool) {
        let done = {
            let mut edit = self.edit.borrow_mut();
            let Some(edit) = edit.as_mut() else {
                return;
            };
            let old = edit.field.clone();
            let done = how(&mut edit.field);
            if !done {
                edit.field = old;
            } else if old.units != edit.field.units {
                edit.past.push(old);
            }
            done
        };
        if !done {
            beep();
        }
        self.settle();
    }
    fn chosen_text(&self) -> String {
        let edit = self.edit.borrow();
        edit.as_ref().map_or(String::new(), |edit| {
            String::from_utf16_lossy(&edit.field.units[edit.field.chosen()])
        })
    }
    // None leaves the key to the rest of the window, which ends the change.
    pub fn edit_key(&self, key: VIRTUAL_KEY, ctrl: bool, alt: bool, shift: bool) -> Option<bool> {
        // The right Alt counts as both and types Polish letters.
        if ctrl && alt {
            return Some(false);
        }
        match key {
            VK_RETURN => self.end_edit(true),
            VK_TAB => self.rename_beside(!shift),
            VK_ESCAPE => self.end_edit(false),
            VK_LEFT | VK_RIGHT if !alt => self.change(|field| {
                let right = key == VK_RIGHT;
                let chosen = field.chosen();
                let to = match (ctrl, shift || chosen.is_empty()) {
                    (true, _) => field.word(right),
                    (_, true) => field.step(right),
                    (_, false) if right => chosen.end,
                    _ => chosen.start,
                };
                field.go(to, shift);
                true
            }),
            VK_HOME | VK_UP if !alt => self.change(|field| {
                field.go(0, shift);
                true
            }),
            VK_END | VK_DOWN => self.change(|field| {
                field.go(field.units.len(), shift);
                true
            }),
            VK_DELETE if shift => return self.edit_key(VK_X, true, false, false),
            VK_BACK | VK_DELETE if !alt => self.change(|field| {
                if field.chosen().is_empty() {
                    let right = key == VK_DELETE;
                    field.caret = if ctrl {
                        field.word(right)
                    } else {
                        field.step(right)
                    };
                }
                field.put(&[])
            }),
            VK_A if ctrl => self.change(|field| {
                field.anchor = 0;
                field.caret = field.units.len();
                true
            }),
            VK_C | VK_X | VK_INSERT if ctrl => {
                let text = self.chosen_text();
                if !text.is_empty() {
                    let copied = menu::copy_text(self.hwnd, &text).is_ok();
                    self.change(|field| copied && (key != VK_X || field.put(&[])));
                }
            }
            VK_V | VK_INSERT if ctrl || shift && key == VK_INSERT => {
                let mut text = menu::pasted_text(self.hwnd);
                text.retain(|unit| !forbidden(*unit));
                self.change(|field| !text.is_empty() && field.put(&text));
            }
            VK_Z if ctrl => {
                if let Some(edit) = &mut *self.edit.borrow_mut()
                    && let Some(old) = edit.past.pop()
                {
                    edit.field = old;
                }
                self.settle();
            }
            VK_F2 | VK_PRIOR | VK_NEXT | VK_INSERT => {}
            VK_CONTROL | VK_SHIFT | VK_MENU => return Some(false),
            _ if ctrl || alt || (VK_F1.0..=VK_F24.0).contains(&key.0) || key == VK_APPS => {
                self.end_edit(true);
                return None;
            }
            _ => return Some(false),
        }
        Some(true)
    }
    // Messages of the control while the field is open. None passes them on.
    pub(super) fn edit_message(&self, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<isize> {
        let point = POINT {
            x: lp.0 as i16 as i32,
            y: (lp.0 >> 16) as i16 as i32,
        };
        let inside = |point: POINT| {
            let area = self.name_area().unwrap_or_default();
            unsafe { PtInRect(&area, point) }.as_bool()
        };
        match msg {
            WM_CHAR => {
                let unit = wp.0 as u16;
                // Shortcuts come here too, as characters below a space.
                if unit >= 32 && unit != 127 {
                    if forbidden(unit) {
                        unsafe {
                            let _ = windows::Win32::System::Diagnostics::Debug::MessageBeep(
                                MB_ICONWARNING,
                            );
                        }
                    }
                    self.change(|field| !forbidden(unit) && field.put(&[unit]));
                }
            }
            // The control would move the selection.
            WM_KEYDOWN | WM_KEYUP | WM_RBUTTONUP | WM_CONTEXTMENU => {}
            WM_TIMER if wp.0 == BLINK => {
                if let Some(edit) = &mut *self.edit.borrow_mut() {
                    edit.lit = !edit.lit;
                }
                let area = self.name_area().unwrap_or_default();
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), Some(&area), false);
                }
            }
            WM_LBUTTONDOWN if inside(point) => {
                self.point_edit(point.x, wp.0 & 4 != 0);
                if let Some(edit) = &mut *self.edit.borrow_mut() {
                    edit.dragging = true;
                }
                unsafe { SetCapture(self.hwnd) };
            }
            WM_LBUTTONDBLCLK if inside(point) => self.change(|field| {
                field.caret = field.word(false);
                field.anchor = field.caret;
                field.caret = field.word(true);
                true
            }),
            WM_RBUTTONDOWN if inside(point) => {}
            WM_MOUSEMOVE if self.edit.borrow().as_ref().is_some_and(|e| e.dragging) => {
                self.point_edit(point.x, true);
            }
            WM_LBUTTONUP | WM_CAPTURECHANGED => {
                let old = match &mut *self.edit.borrow_mut() {
                    Some(edit) => std::mem::take(&mut edit.dragging),
                    None => false,
                };
                if old && msg == WM_LBUTTONUP {
                    let _ = unsafe { ReleaseCapture() };
                }
                return old.then_some(0);
            }
            WM_SETCURSOR => {
                let mut point = POINT::default();
                unsafe {
                    let _ = GetCursorPos(&mut point);
                    let _ = ScreenToClient(self.hwnd, &mut point);
                    if !inside(point) {
                        return None;
                    }
                    SetCursor(LoadCursorW(None, IDC_IBEAM).ok());
                }
                return Some(1);
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_KILLFOCUS
            | WM_VSCROLL | WM_HSCROLL | WM_MOUSEWHEEL | WM_SIZE => {
                self.end_edit(true);
                return None;
            }
            _ => return None,
        }
        Some(0)
    }
    // Moves the cursor to a place on the screen.
    fn point_edit(&self, x: i32, extend: bool) {
        let left = self.name_area().unwrap_or_default().left + self.pad();
        let to = {
            let edit = self.edit.borrow();
            let Some(edit) = edit.as_ref() else {
                return;
            };
            let x = x - left + edit.shift;
            let half = |i: &usize| (edit.reach(*i) + edit.reach(*i + 1)) / 2 <= x;
            let to = (0..edit.ends.len()).take_while(half).count();
            // Not between the two halves of an emoji.
            let low = matches!(edit.field.units.get(to), Some(0xdc00..=0xdfff));
            to + low as usize
        };
        self.change(|field| {
            field.go(to, extend);
            true
        });
    }
}

fn beep() {
    unsafe {
        let _ = windows::Win32::System::Diagnostics::Debug::MessageBeep(MB_OK);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn units(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    #[test]
    fn starts_with_the_name_without_the_extension() {
        for (name, folder, chosen) in [
            ("raport.txt", false, 6),
            ("a.tar.gz", false, 5),
            (".gitignore", false, 10),
            ("wersja 1.2", true, 10),
        ] {
            assert_eq!(Field::new(name, folder).chosen(), 0..chosen, "{name}");
        }
        let mut field = Field::new("raport.txt", false);
        assert!(field.put(&units("Zażółć")));
        assert_eq!(field.text(), "Zażółć.txt");
    }
    #[test]
    fn cursor_skips_words_and_whole_emoji() {
        let mut field = Field::new("a😀b", true);
        field.go(1, false);
        assert_eq!(field.step(true), 3);
        field.go(3, false);
        assert_eq!(field.step(false), 1);
        let mut field = Field::new("Ala ma-kota.txt", false);
        field.go(0, false);
        for end in [4, 7, 12, 15, 15] {
            field.go(field.word(true), false);
            assert_eq!(field.caret, end);
        }
        for start in [12, 7, 4, 0, 0] {
            field.go(field.word(false), false);
            assert_eq!(field.caret, start);
        }
    }
    #[test]
    fn too_long_name_changes_nothing() {
        let mut field = Field::new("abc", true);
        assert!(!field.put(&vec![b'x' as u16; 256]));
        assert_eq!(field.text(), "abc");
        assert!(field.put(&vec![b'x' as u16; 255]));
        assert!(!field.put(&units("y")));
    }
}
