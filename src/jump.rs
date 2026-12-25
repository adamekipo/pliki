// Finds any folder by a part of its name and opens it.
mod index;

use crate::{App, app, client, focus, places, theme};
use index::{Answer, Ask};
use std::{
    cell::{Cell, RefCell},
    sync::mpsc::{Sender, channel},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{Controls::EM_SETCUEBANNER, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::{PCWSTR, Result, w},
};

pub use index::FILE;
pub const BUTTON: usize = 119;
const FOUND: u32 = WM_APP + 11;
const CLASS: PCWSTR = w!("ExplorerRust.Jump");
const WIDTH: i32 = 640;
const TOP: i32 = 58;
const ROW: i32 = 38;

#[derive(Default)]
pub struct Jump {
    // Created with the first use.
    window: Cell<HWND>,
    pub edit: Cell<HWND>,
    asks: RefCell<Option<Sender<Ask>>>,
    id: Cell<u64>,
    rows: RefCell<Vec<String>>,
    chosen: Cell<usize>,
    early: Cell<bool>,
}

impl Jump {
    pub fn field(&self) -> HWND {
        self.edit.get()
    }
}
impl App {
    pub fn show_jump(&self) {
        if self.jump.window.get().is_invalid()
            && let Err(e) = self.create_jump()
        {
            crate::display_error(self.hwnd, e);
            return;
        }
        let window = self.jump.window.get();
        let edit = self.jump.edit.get();
        self.ask_jump(Ask::Start);
        unsafe {
            let _ = SetWindowTextW(edit, w!(""));
        }
        self.find_jump();
        self.place_jump();
        unsafe {
            let _ = ShowWindow(window, SW_SHOW);
        }
        focus(edit);
    }
    fn create_jump(&self) -> Result<()> {
        unsafe {
            let instance = GetModuleHandleW(None)?.into();
            let class = WNDCLASSW {
                style: CS_DROPSHADOW,
                lpfnWndProc: Some(jump_proc),
                hInstance: instance,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                lpszClassName: CLASS,
                ..Default::default()
            };
            RegisterClassW(&class);
            let make = |class, style, parent| {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    class,
                    w!("Skok do folderu"),
                    style,
                    0,
                    0,
                    0,
                    0,
                    Some(parent),
                    None,
                    Some(instance),
                    None,
                )
            };
            let window = make(CLASS, WS_POPUP | WS_CLIPCHILDREN, self.hwnd)?;
            theme::at_once(window);
            let style = WS_CHILD | WS_VISIBLE | WINDOW_STYLE(ES_AUTOHSCROLL as u32);
            let edit = make(w!("EDIT"), style, window)?;
            let font = Some(WPARAM(self.fonts.ui.0 as usize));
            SendMessageW(edit, WM_SETFONT, font, None);
            let hint = w!("Fragment nazwy folderu");
            let hint = Some(LPARAM(hint.as_ptr() as isize));
            SendMessageW(edit, EM_SETCUEBANNER, Some(WPARAM(1)), hint);
            self.jump.window.set(window);
            self.jump.edit.set(edit);
            let (sender, asks) = channel();
            let (own, target) = (sender.clone(), window.0 as usize);
            std::thread::spawn(move || {
                index::work(asks, own, |answer| {
                    let answer = Box::into_raw(Box::new(answer));
                    let window = Some(HWND(target as *mut _));
                    let place = LPARAM(answer as isize);
                    if PostMessageW(window, FOUND, WPARAM(0), place).is_err() {
                        drop(Box::from_raw(answer));
                    }
                });
            });
            *self.jump.asks.borrow_mut() = Some(sender);
        }
        Ok(())
    }
    fn ask_jump(&self, ask: Ask) {
        if let Some(asks) = &*self.jump.asks.borrow() {
            let _ = asks.send(ask);
        }
    }
    fn find_jump(&self) {
        self.jump.id.set(self.jump.id.get() + 1);
        let text = crate::text(self.jump.edit.get());
        self.ask_jump(Ask::Find(self.jump.id.get(), text));
    }
    fn place_jump(&self) {
        let card = self.areas().card;
        let width = self.px(WIDTH).min(card.right - card.left);
        let mut corner = POINT {
            x: (card.left + card.right - width) / 2,
            y: self.px(54),
        };
        // One line stays for a message when there is nothing to show.
        let rows = self.jump.rows.borrow().len().max(1) as i32;
        let height = self.px(TOP + ROW * rows + 8);
        unsafe {
            let _ = ClientToScreen(self.hwnd, &mut corner);
            let flags = SWP_NOACTIVATE | SWP_NOZORDER;
            let window = self.jump.window.get();
            let _ = SetWindowPos(window, None, corner.x, corner.y, width, height, flags);
            let (x, w) = (self.px(48), width - self.px(48 + 24));
            let _ = MoveWindow(self.jump.edit.get(), x, self.px(20), w, self.px(20), true);
            let _ = InvalidateRect(Some(window), None, false);
        }
    }
    fn found_jump(&self, answer: Answer) {
        if answer.id != self.jump.id.get() {
            return;
        }
        let same = *self.jump.rows.borrow() == answer.paths;
        if !same {
            self.jump.chosen.set(0);
        }
        self.jump.early.set(answer.early);
        *self.jump.rows.borrow_mut() = answer.paths;
        self.place_jump();
    }
    fn close_jump(&self) {
        unsafe {
            let _ = ShowWindow(self.jump.window.get(), SW_HIDE);
        }
    }
    fn open_jump(&self, row: usize) {
        let path = self.jump.rows.borrow().get(row).cloned();
        if let Some(path) = path {
            self.focus_list();
            self.close_jump();
            self.list().open(&path);
        }
    }
    // Whether the key was used up, or nothing when it is for others.
    pub fn jump_key(&self, hwnd: HWND, key: VIRTUAL_KEY, ctrl: bool) -> Option<bool> {
        if ctrl && key == VK_P {
            self.show_jump();
            return Some(true);
        }
        if hwnd.is_invalid() || hwnd != self.jump.edit.get() {
            return None;
        }
        let count = self.jump.rows.borrow().len();
        let step = match key {
            VK_ESCAPE => {
                self.focus_list();
                self.close_jump();
                return Some(true);
            }
            VK_RETURN => {
                self.open_jump(self.jump.chosen.get());
                return Some(true);
            }
            VK_DOWN | VK_TAB => 1,
            VK_UP => count.saturating_sub(1),
            _ => return Some(false),
        };
        if count > 0 {
            self.choose_jump((self.jump.chosen.get() + step) % count);
        }
        Some(true)
    }
    fn choose_jump(&self, row: usize) {
        if self.jump.chosen.replace(row) != row {
            unsafe {
                let _ = InvalidateRect(Some(self.jump.window.get()), None, false);
            }
        }
    }
    fn row_jump(&self, lp: LPARAM) -> Option<usize> {
        let y = (lp.0 >> 16) as i16 as i32 - self.px(TOP);
        let row = usize::try_from(y.div_euclid(self.px(ROW))).ok()?;
        (row < self.jump.rows.borrow().len()).then_some(row)
    }
    fn paint_jump(&self) {
        let window = self.jump.window.get();
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let screen = BeginPaint(window, &mut ps);
            let all = client(window);
            let dc = CreateCompatibleDC(Some(screen));
            let bitmap = CreateCompatibleBitmap(screen, all.right.max(1), all.bottom.max(1));
            let old = SelectObject(dc, bitmap.into());
            theme::fill(dc, &all, theme::PRESSED);
            theme::fill(dc, &theme::inset(all, 1, 1), theme::PAPER);
            let field = RECT {
                left: self.px(10),
                top: self.px(10),
                right: all.right - self.px(10),
                bottom: self.px(TOP - 8),
            };
            theme::shape(dc, &field, self.px(8), theme::ACCENT, theme::PAPER);
            let inner = theme::inset(field, self.px(2), self.px(2));
            theme::shape(dc, &inner, self.px(6), theme::PAPER, theme::ACCENT);
            let icon = RECT {
                left: field.left + self.px(8),
                right: self.px(44),
                ..field
            };
            let (font, accent) = (self.fonts.icon, theme::ACCENT);
            theme::label(dc, "\u{e721}", &icon, font, accent, DT_CENTER);
            self.paint_jump_rows(dc, all.right);
            let (w, h) = (all.right, all.bottom);
            let _ = BitBlt(screen, 0, 0, w, h, Some(dc), 0, 0, SRCCOPY);
            SelectObject(dc, old);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(dc);
            let _ = EndPaint(window, &ps);
        }
    }
    fn paint_jump_rows(&self, dc: HDC, width: i32) {
        let row = |i: i32| RECT {
            left: self.px(10),
            top: self.px(TOP + ROW * i),
            right: width - self.px(10),
            bottom: self.px(TOP + ROW * (i + 1)),
        };
        let rows = self.jump.rows.borrow();
        if rows.is_empty() {
            let text = if self.jump.early.get() {
                "Czytam nazwy folderów na dyskach…"
            } else {
                "Nie ma folderu o takiej nazwie."
            };
            let area = theme::inset(row(0), self.px(12), 0);
            theme::label(dc, text, &area, self.fonts.tree, theme::MUTED, DT_LEFT);
            return;
        }
        for (i, path) in rows.iter().enumerate() {
            let area = row(i as i32);
            let chosen = i == self.jump.chosen.get();
            let back = if chosen { theme::CHOSEN } else { theme::PAPER };
            if chosen {
                theme::shape(dc, &area, self.px(6), back, theme::PAPER);
            }
            let icon = RECT {
                right: area.left + self.px(36),
                ..area
            };
            theme::folder(dc, &icon, self.dpi, theme::FOLDER, back);
            let middle = icon.right + (area.right - icon.right) * 9 / 20;
            let name = RECT {
                left: icon.right,
                right: middle - self.px(8),
                ..area
            };
            let place = RECT {
                left: middle,
                right: area.right - self.px(10),
                ..area
            };
            let (font, small) = (self.fonts.ui, self.fonts.tree);
            theme::label(dc, places::label(path), &name, font, theme::INK, DT_LEFT);
            let parent = std::path::Path::new(path).parent();
            let parent = parent.and_then(|p| p.to_str()).unwrap_or_default();
            theme::label(dc, parent, &place, small, theme::MUTED, DT_LEFT);
        }
    }
    #[cfg(test)]
    pub fn jump_rows(&self) -> Vec<String> {
        self.jump.rows.borrow().clone()
    }
    #[cfg(test)]
    pub fn jump_window(&self) -> HWND {
        self.jump.window.get()
    }
}

extern "system" fn jump_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if msg == FOUND {
            let answer = *Box::from_raw(lp.0 as *mut Answer);
            if let Some(app) = app() {
                app.found_jump(answer);
            }
            return LRESULT(0);
        }
        let Some(app) = app() else {
            return DefWindowProcW(hwnd, msg, wp, lp);
        };
        match msg {
            WM_ERASEBKGND => return LRESULT(1),
            WM_PAINT => app.paint_jump(),
            WM_CLOSE => app.close_jump(),
            WM_ACTIVATE if wp.0 & 0xffff == WA_INACTIVE as usize => app.close_jump(),
            WM_COMMAND if (wp.0 >> 16) as u32 == EN_CHANGE => app.find_jump(),
            WM_MOUSEMOVE => {
                if let Some(row) = app.row_jump(lp) {
                    app.choose_jump(row);
                }
            }
            WM_LBUTTONUP => {
                if let Some(row) = app.row_jump(lp) {
                    app.open_jump(row);
                }
            }
            WM_CTLCOLOREDIT => {
                let dc = HDC(wp.0 as *mut _);
                SetTextColor(dc, theme::INK);
                SetBkColor(dc, theme::PAPER);
                SetDCBrushColor(dc, theme::PAPER);
                return LRESULT(GetStockObject(DC_BRUSH).0 as isize);
            }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        LRESULT(0)
    }
}
