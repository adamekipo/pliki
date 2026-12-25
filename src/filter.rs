// Narrows the open folder to the names containing what the user types.
use crate::{App, focus, theme};
use std::cell::Cell;
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        UI::{Controls::EM_SETCUEBANNER, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::w,
};

pub const BUTTON: usize = 115;
pub const FIELD: usize = 118;
const HEIGHT: i32 = 44;

pub struct Bar {
    pub edit: HWND,
    open: Cell<bool>,
}
impl Bar {
    pub fn new(edit: HWND) -> Self {
        unsafe {
            let _ = ShowWindow(edit, SW_HIDE);
            let hint = w!("Fragment nazwy, np. faktura albo .mov");
            let hint = Some(LPARAM(hint.as_ptr() as isize));
            SendMessageW(edit, EM_SETCUEBANNER, Some(WPARAM(1)), hint);
        }
        Self {
            edit,
            open: Cell::new(false),
        }
    }
}

impl App {
    pub fn show_filter(&self, on: bool) {
        if on && !std::path::Path::new(&self.list().path()).is_absolute() {
            return;
        }
        let bar = &self.filter;
        if bar.open.replace(on) != on {
            unsafe {
                let _ = ShowWindow(bar.edit, if on { SW_SHOW } else { SW_HIDE });
                let _ = SetWindowTextW(bar.edit, w!(""));
            }
            self.list().set_filter("");
            self.layout();
        }
        if on {
            focus(bar.edit);
            crate::select_all(bar.edit);
        }
    }
    // The height that the bar takes from the list.
    pub fn filter_height(&self) -> i32 {
        if self.filter.open.get() {
            self.px(HEIGHT)
        } else {
            0
        }
    }
    fn filter_field(&self) -> RECT {
        let card = self.active_card();
        RECT {
            left: card.left + self.px(44),
            top: card.bottom - self.px(HEIGHT - 4),
            right: (card.left + self.px(44 + 320)).min(card.right - self.px(110)),
            bottom: card.bottom - self.px(10),
        }
    }
    pub fn layout_filter(&self) {
        if self.filter.open.get() {
            let area = theme::inset(self.filter_field(), self.px(10), self.px(6));
            let (w, h) = (area.right - area.left, area.bottom - area.top);
            unsafe {
                let _ = MoveWindow(self.filter.edit, area.left, area.top, w, h, true);
            }
        }
    }
    pub fn paint_filter(&self, dc: HDC) {
        if !self.filter.open.get() {
            return;
        }
        let field = self.filter_field();
        let icon = RECT {
            left: field.left - self.px(34),
            right: field.left - self.px(6),
            ..field
        };
        let (accent, muted) = (theme::ACCENT, theme::MUTED);
        theme::label(dc, "\u{e71c}", &icon, self.fonts.icon, accent, DT_CENTER);
        theme::shape(dc, &field, self.px(6), theme::ACCENT, theme::PAPER);
        let inner = theme::inset(field, self.px(1), self.px(1));
        theme::shape(dc, &inner, self.px(5), theme::PAPER, theme::ACCENT);
        let count = RECT {
            left: field.right + self.px(12),
            right: self.active_card().right - self.px(12),
            ..field
        };
        let (shown, all) = self.list().filtered();
        let text = format!("{shown} z {all}");
        theme::label(dc, &text, &count, self.fonts.tree, muted, DT_LEFT);
    }
    // The number of shown items may have changed.
    pub fn refresh_filter(&self) {
        if self.filter.open.get() {
            let field = self.filter_field();
            let area = RECT {
                right: self.active_card().right,
                ..field
            };
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), Some(&area), false);
            }
        }
    }
    pub fn filter_changed(&self) {
        if self.filter.open.get() {
            self.list().set_filter(&crate::text(self.filter.edit));
            self.refresh_filter();
        }
    }
    // Whether the key was used up, or nothing when it is for others.
    pub fn filter_key(&self, hwnd: HWND, key: VIRTUAL_KEY, ctrl: bool) -> Option<bool> {
        if ctrl && matches!(key, VK_F | VK_E) || key == VK_F3 {
            self.show_filter(true);
            return Some(true);
        }
        let inside = hwnd == self.filter.edit;
        if !self.filter.open.get() || !inside && hwnd != self.list().hwnd {
            return None;
        }
        match key {
            VK_ESCAPE => {
                self.show_filter(false);
                self.focus_list();
                Some(true)
            }
            VK_RETURN | VK_DOWN | VK_TAB if inside => {
                self.list().choose_first();
                self.focus_list();
                Some(true)
            }
            VK_MENU | VK_LEFT | VK_RIGHT | VK_UP if crate::key_down(VK_MENU) => None,
            VK_L if ctrl => None,
            _ if inside => Some(false),
            _ => None,
        }
    }
}
