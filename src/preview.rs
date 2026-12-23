// Shows the chosen file in a large window without starting any program.
mod load;
mod play;

use crate::{
    App, app, client,
    disk::{self, Entry},
    list, theme,
};
use load::Content;
use play::Player;
use std::{
    cell::{Cell, RefCell},
    sync::atomic::{AtomicU64, Ordering::Relaxed},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{Controls::EM_SETMARGINS, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::{HSTRING, PCWSTR, Result, w},
};

const LOADED: u32 = WM_APP + 12;
pub const FOLLOW: u32 = WM_APP + 13;
const CLASS: PCWSTR = w!("ExplorerRust.Preview");
const TIMER: usize = 1;
const HEAD: i32 = 52;
const FOOT: i32 = 48;
const EDGE: i32 = 16;

// Loading of an older file gives up when it sees a newer number.
static ID: AtomicU64 = AtomicU64::new(0);

#[derive(Default)]
pub struct Preview {
    window: Cell<HWND>,
    screen: Cell<HWND>,
    text: Cell<HWND>,
    font: Cell<HFONT>,
    shown: RefCell<Option<(String, Entry)>>,
    content: RefCell<Option<Content>>,
    player: RefCell<Option<Player>>,
    page: Cell<u32>,
    wheel: Cell<i32>,
    following: Cell<bool>,
}
impl Drop for Preview {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(self.font.get().into());
        }
    }
}

impl App {
    pub fn previewing(&self) -> bool {
        self.preview.shown.borrow().is_some()
    }
    pub fn show_preview(&self) {
        let Some((path, entry)) = self.list.focused_file() else {
            return;
        };
        if self.preview.window.get().is_invalid()
            && let Err(e) = self.create_preview()
        {
            crate::display_error(self.hwnd, e);
            return;
        }
        if !self.previewing() {
            self.place_preview();
        }
        self.preview.page.set(0);
        self.stop_player();
        let sound = entry.has_length() && !entry.remote();
        *self.preview.shown.borrow_mut() = Some((path.clone(), entry));
        // The old picture stays until the new one is ready, which looks calmer.
        self.load_preview();
        if sound {
            let screen = self.preview.screen.get();
            *self.preview.player.borrow_mut() = Some(Player::new(&path, screen));
        }
        let window = self.preview.window.get();
        unsafe {
            SetTimer(Some(window), TIMER, 100, None);
            let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
            let _ = InvalidateRect(Some(window), None, false);
        }
    }
    fn create_preview(&self) -> Result<()> {
        unsafe {
            let instance = GetModuleHandleW(None)?.into();
            let class = WNDCLASSW {
                style: CS_DROPSHADOW,
                lpfnWndProc: Some(preview_proc),
                hInstance: instance,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                lpszClassName: CLASS,
                ..Default::default()
            };
            RegisterClassW(&class);
            let make = |class, style, parent, extra| {
                CreateWindowExW(
                    extra,
                    class,
                    w!("Podgląd"),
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
            // The keyboard stays in the list, so arrows go to the next file.
            let extra = WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
            let window = make(CLASS, WS_POPUP | WS_CLIPCHILDREN, self.hwnd, extra)?;
            let none = WINDOW_EX_STYLE(0);
            let screen = make(CLASS, WS_CHILD, window, none)?;
            let style = ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL | ES_NOHIDESEL;
            let style = WS_CHILD | WS_VSCROLL | WINDOW_STYLE(style as u32);
            let text = make(w!("EDIT"), style, window, none)?;
            let font = CreateFontW(
                -self.px(14),
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                0,
                w!("Consolas"),
            );
            SendMessageW(text, WM_SETFONT, Some(WPARAM(font.0 as usize)), None);
            self.preview.window.set(window);
            self.preview.screen.set(screen);
            self.preview.text.set(text);
            self.preview.font.set(font);
        }
        Ok(())
    }
    fn place_preview(&self) {
        unsafe {
            let monitor = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let _ = GetMonitorInfoW(monitor, &mut info);
            let all = info.rcWork;
            let (w, h) = (all.right - all.left, all.bottom - all.top);
            let area = theme::inset(all, w / 9, h / 14);
            let (x, y) = (area.left, area.top);
            let (w, h) = (area.right - x, area.bottom - y);
            let flags = SWP_NOACTIVATE | SWP_NOZORDER;
            let _ = SetWindowPos(self.preview.window.get(), None, x, y, w, h, flags);
            let body = self.preview_body();
            for child in [self.preview.screen.get(), self.preview.text.get()] {
                let (w, h) = (body.right - body.left, body.bottom - body.top);
                let _ = MoveWindow(child, body.left, body.top, w, h, false);
            }
            let margin = self.px(12) as isize;
            let margins = Some(LPARAM(margin << 16 | margin));
            let both = Some(WPARAM((EC_LEFTMARGIN | EC_RIGHTMARGIN) as usize));
            SendMessageW(self.preview.text.get(), EM_SETMARGINS, both, margins);
        }
    }
    fn preview_body(&self) -> RECT {
        let all = client(self.preview.window.get());
        RECT {
            left: self.px(EDGE),
            top: self.px(HEAD),
            right: all.right - self.px(EDGE),
            bottom: all.bottom - self.px(FOOT),
        }
    }
    fn load_preview(&self) {
        let Some((path, entry)) = self.preview.shown.borrow().clone() else {
            return;
        };
        let id = ID.fetch_add(1, Relaxed) + 1;
        let body = self.preview_body();
        let room = SIZE {
            cx: (body.right - body.left).max(1),
            cy: (body.bottom - body.top).max(1),
        };
        let (page, window) = (
            self.preview.page.get(),
            self.preview.window.get().0 as usize,
        );
        std::thread::spawn(move || {
            // Holding an arrow key passes many files in a moment.
            if ID.load(Relaxed) != id {
                return;
            }
            let content = load::load(&path, &entry, room, page);
            let content = Box::into_raw(Box::new((id, content)));
            unsafe {
                let window = Some(HWND(window as *mut _));
                if PostMessageW(window, LOADED, WPARAM(0), LPARAM(content as isize)).is_err() {
                    drop(Box::from_raw(content));
                }
            }
        });
    }
    fn loaded_preview(&self, id: u64, content: Content) {
        if id != ID.load(Relaxed) || !self.previewing() {
            return;
        }
        let text = self.preview.text.get();
        let show = matches!(content, Content::Text(..));
        unsafe {
            if let Content::Text(value, _) = &content {
                let _ = SetWindowTextW(text, &HSTRING::from(value));
            }
            let _ = ShowWindow(text, if show { SW_SHOWNA } else { SW_HIDE });
        }
        if let Content::Page(_, page, _) = &content {
            self.preview.page.set(*page);
        }
        *self.preview.content.borrow_mut() = Some(content);
        self.repaint_preview();
    }
    fn repaint_preview(&self) {
        unsafe {
            let _ = InvalidateRect(Some(self.preview.window.get()), None, false);
        }
    }
    fn stop_player(&self) {
        let player = self.preview.player.borrow_mut().take();
        if let Some(player) = player {
            player.stop();
        }
        unsafe {
            let _ = ShowWindow(self.preview.screen.get(), SW_HIDE);
        }
    }
    pub fn close_preview(&self) {
        if !self.previewing() {
            return;
        }
        ID.fetch_add(1, Relaxed);
        self.stop_player();
        self.preview.shown.take();
        self.preview.content.take();
        unsafe {
            let window = self.preview.window.get();
            let _ = KillTimer(Some(window), TIMER);
            let _ = ShowWindow(window, SW_HIDE);
            let _ = ShowWindow(self.preview.text.get(), SW_HIDE);
        }
    }
    // Several changes of the selection come in a row, so look once after them.
    pub fn preview_moved(&self) {
        if self.previewing() && !self.preview.following.replace(true) {
            unsafe {
                let _ = PostMessageW(Some(self.hwnd), FOLLOW, WPARAM(0), LPARAM(0));
            }
        }
    }
    pub fn follow_preview(&self) {
        self.preview.following.set(false);
        let now = self.list.focused_file().map(|(path, _)| path);
        let old = self.preview.shown.borrow().as_ref().map(|s| s.0.clone());
        if old.is_some() && now.is_some() && old != now {
            self.show_preview();
        }
    }
    fn turn_page(&self, step: i32) {
        let count = match &*self.preview.content.borrow() {
            Some(Content::Page(_, _, count)) => *count,
            _ => return,
        };
        let old = self.preview.page.get();
        let page = old.saturating_add_signed(step).min(count.saturating_sub(1));
        if page != old {
            self.preview.page.set(page);
            self.load_preview();
        }
    }
    // Whether the key was used up, or nothing when it is for others.
    pub fn preview_key(&self, hwnd: HWND, key: VIRTUAL_KEY, ctrl: bool) -> Option<bool> {
        let list = hwnd == self.list.hwnd;
        let text = hwnd == self.preview.text.get() && !hwnd.is_invalid();
        if !self.previewing() {
            if list && key == VK_SPACE && !ctrl {
                self.show_preview();
                return Some(true);
            }
            return None;
        }
        if !list && !text {
            return None;
        }
        match key {
            VK_SPACE | VK_ESCAPE => {
                self.focus_list();
                self.close_preview();
                Some(true)
            }
            VK_CONTROL | VK_SHIFT | VK_MENU => None,
            // Copying a part of the text.
            VK_C | VK_A if text && ctrl => Some(false),
            VK_UP | VK_DOWN | VK_LEFT | VK_RIGHT if text => {
                self.focus_list();
                self.list.step(matches!(key, VK_DOWN | VK_RIGHT));
                Some(true)
            }
            VK_PRIOR | VK_NEXT => {
                let next = key == VK_NEXT;
                self.turn_page(if next { 1 } else { -1 });
                let line = if next { SB_PAGEDOWN } else { SB_PAGEUP };
                self.scroll_preview(line.0, 1);
                Some(true)
            }
            VK_LEFT | VK_RIGHT if list && self.list.zoom() == 0 && !self.list.on_board() => {
                self.list.step(key == VK_RIGHT);
                Some(true)
            }
            VK_UP | VK_DOWN | VK_LEFT | VK_RIGHT | VK_HOME | VK_END => None,
            // Anything else works on the file, which has to be free for that.
            _ => {
                self.close_preview();
                None
            }
        }
    }
    fn scroll_preview(&self, line: i32, times: i32) {
        if matches!(&*self.preview.content.borrow(), Some(Content::Text(..))) {
            for _ in 0..times {
                let line = Some(WPARAM(line as usize));
                unsafe { SendMessageW(self.preview.text.get(), WM_VSCROLL, line, None) };
            }
        }
    }
    fn wheel_preview(&self, turn: i32) {
        let all = self.preview.wheel.get() + turn;
        let steps = all / WHEEL_DELTA as i32;
        self.preview.wheel.set(all % WHEEL_DELTA as i32);
        if steps != 0 {
            self.turn_page(-steps.signum());
            let line = if steps > 0 { SB_LINEUP } else { SB_LINEDOWN };
            self.scroll_preview(line.0, steps.abs() * 3);
        }
    }
    fn close_button(&self) -> RECT {
        let all = client(self.preview.window.get());
        RECT {
            left: all.right - self.px(52),
            top: self.px(8),
            right: all.right - self.px(12),
            bottom: self.px(HEAD - 8),
        }
    }
    // The line that shows how much was played.
    fn play_line(&self) -> RECT {
        let all = client(self.preview.window.get());
        RECT {
            left: self.px(EDGE + 48),
            top: all.bottom - self.px(FOOT),
            right: all.right - self.px(EDGE + 110),
            bottom: all.bottom,
        }
    }
    fn click_preview(&self, hwnd: HWND, lp: LPARAM) {
        let point = POINT {
            x: lp.0 as i16 as i32,
            y: (lp.0 >> 16) as i16 as i32,
        };
        let main = hwnd == self.preview.window.get();
        if main && unsafe { PtInRect(&self.close_button(), point) }.as_bool() {
            return self.close_preview();
        }
        let line = self.play_line();
        if let Some(player) = &*self.preview.player.borrow() {
            if main && unsafe { PtInRect(&line, point) }.as_bool() {
                player.seek((point.x - line.left) as f64 / (line.right - line.left) as f64);
            } else if !main || point.y > self.px(HEAD) {
                player.toggle();
            }
        }
        self.repaint_preview();
    }
    fn tick_preview(&self) {
        if let Some(player) = &*self.preview.player.borrow() {
            let film = player.state.film.load(Relaxed) && !player.state.failed.load(Relaxed);
            let screen = self.preview.screen.get();
            let all = client(self.preview.window.get());
            let foot = RECT {
                top: all.bottom - self.px(FOOT),
                ..all
            };
            unsafe {
                if film && GetWindowLongW(screen, GWL_STYLE) as u32 & WS_VISIBLE.0 == 0 {
                    let _ = ShowWindow(screen, SW_SHOWNA);
                }
                let _ = InvalidateRect(Some(self.preview.window.get()), Some(&foot), false);
            }
        }
    }
    fn paint_preview(&self) {
        let window = self.preview.window.get();
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let screen = BeginPaint(window, &mut ps);
            let all = client(window);
            let dc = CreateCompatibleDC(Some(screen));
            let bitmap = CreateCompatibleBitmap(screen, all.right.max(1), all.bottom.max(1));
            let old = SelectObject(dc, bitmap.into());
            theme::fill(dc, &all, theme::PRESSED);
            theme::fill(dc, &theme::inset(all, 1, 1), theme::FROST);
            self.draw_preview(dc, &all);
            let (w, h) = (all.right, all.bottom);
            let _ = BitBlt(screen, 0, 0, w, h, Some(dc), 0, 0, SRCCOPY);
            SelectObject(dc, old);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(dc);
            let _ = EndPaint(window, &ps);
        }
    }
    fn draw_preview(&self, dc: HDC, all: &RECT) {
        let shown = self.preview.shown.borrow();
        let Some((_, entry)) = &*shown else {
            return;
        };
        let content = self.preview.content.borrow();
        let close = self.close_button();
        let ink = theme::INK;
        theme::label(
            dc,
            "\u{e8bb}",
            &close,
            self.fonts.small_icon,
            ink,
            DT_CENTER,
        );
        let mut about = vec![disk::date(entry.time)];
        if !entry.folder {
            about.insert(0, disk::kilobytes(entry.size));
        }
        match &*content {
            Some(Content::Picture(_, size)) if !size.is_empty() => about.insert(0, size.clone()),
            Some(Content::Page(_, page, count)) => {
                about.insert(0, format!("Strona {} z {count}", page + 1));
            }
            Some(Content::Text(_, true)) => about.insert(0, "Początek pliku".into()),
            _ => {}
        }
        let head = |left, right| RECT {
            left,
            top: 0,
            right,
            bottom: self.px(HEAD),
        };
        let middle = all.right * 6 / 10;
        let (title, small) = (self.fonts.strong, self.fonts.tree);
        let name = head(self.px(EDGE), middle);
        theme::label(dc, &entry.name, &name, title, ink, DT_LEFT);
        let facts = head(middle + self.px(12), close.left - self.px(8));
        let about = about.join("     ");
        theme::label(dc, &about, &facts, small, theme::MUTED, DT_RIGHT);

        let body = self.preview_body();
        match &*content {
            Some(Content::Picture(picture, _) | Content::Page(picture, ..)) => {
                let x = (body.left + body.right - picture.width) / 2;
                let y = (body.top + body.bottom - picture.height) / 2;
                list::blit(dc, picture, x, y);
            }
            Some(Content::Nothing) => {
                let text = "Nie da się pokazać tego pliku.";
                theme::label(dc, text, &body, self.fonts.ui, theme::MUTED, DT_CENTER);
            }
            _ => {}
        }
        if let Some(player) = &*self.preview.player.borrow() {
            self.draw_player(dc, player, all);
        } else {
            let foot = RECT {
                top: all.bottom - self.px(FOOT),
                ..*all
            };
            let text = if matches!(&*content, Some(Content::Page(_, _, 2..))) {
                "Strzałki: inny plik     Page Down: następna strona     Spacja: zamknij"
            } else {
                "Strzałki: inny plik     Spacja: zamknij"
            };
            theme::label(dc, text, &foot, small, theme::MUTED, DT_CENTER);
        }
    }
    fn draw_player(&self, dc: HDC, player: &Player, all: &RECT) {
        let (small, muted) = (self.fonts.tree, theme::MUTED);
        let line = self.play_line();
        let state = &player.state;
        if state.failed.load(Relaxed) {
            let text =
                "Windows nie potrafi odtworzyć tego formatu. Enter otwiera plik w programie.";
            let foot = RECT {
                left: 0,
                right: all.right,
                ..line
            };
            theme::label(dc, text, &foot, small, muted, DT_CENTER);
            return;
        }
        let still = state.paused.load(Relaxed) || state.ended.load(Relaxed);
        let icon = if still { "\u{e768}" } else { "\u{e769}" };
        let button = RECT {
            left: self.px(EDGE),
            right: self.px(EDGE + 36),
            ..line
        };
        theme::label(dc, icon, &button, self.fonts.icon, theme::INK, DT_CENTER);
        let (now, length) = (state.position.load(Relaxed), state.length.load(Relaxed));
        let middle = (line.top + line.bottom) / 2;
        let track = RECT {
            top: middle - self.px(2),
            bottom: middle + self.px(2),
            ..line
        };
        theme::fill(dc, &track, theme::PRESSED);
        if length > 0 {
            let part = now.min(length) as f64 / length as f64;
            let done = ((line.right - line.left) as f64 * part) as i32;
            let done = RECT {
                right: line.left + done,
                ..track
            };
            theme::fill(dc, &done, theme::ACCENT);
        }
        let time = RECT {
            left: line.right,
            right: all.right - self.px(EDGE),
            ..line
        };
        let clock = |ticks: i64| {
            let seconds = ticks / 10_000_000;
            format!("{}:{:02}", seconds / 60, seconds % 60)
        };
        let text = format!("{} / {}", clock(now), clock(length));
        theme::label(dc, &text, &time, small, muted, DT_RIGHT);
    }
    #[cfg(test)]
    pub fn preview_state(&self) -> String {
        let Some((path, _)) = self.preview.shown.borrow().clone() else {
            return "zamknięty".into();
        };
        let name = crate::places::label(&path).to_string();
        if let Some(player) = &*self.preview.player.borrow() {
            let state = &player.state;
            let playing = state.position.load(Relaxed) > 0;
            let failed = state.failed.load(Relaxed);
            return format!("{name}: gra {playing}, błąd {failed}");
        }
        let content = match &*self.preview.content.borrow() {
            Some(Content::Picture(picture, size)) => {
                format!("obraz {} {size}", picture.width.max(picture.height) > 100)
            }
            Some(Content::Text(..)) => crate::text(self.preview.text.get()),
            Some(Content::Page(_, page, count)) => format!("strona {page} z {count}"),
            Some(Content::Nothing) => "nic".into(),
            None => "czeka".into(),
        };
        format!("{name}: {content}")
    }
}

// Serves both the window and the place where a film is shown.
extern "system" fn preview_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if msg == LOADED {
            let (id, content) = *Box::from_raw(lp.0 as *mut (u64, Content));
            if let Some(app) = app() {
                app.loaded_preview(id, content);
            }
            return LRESULT(0);
        }
        let Some(app) = app() else {
            return DefWindowProcW(hwnd, msg, wp, lp);
        };
        match msg {
            WM_ERASEBKGND => return LRESULT(1),
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_PAINT if hwnd == app.preview.screen.get() => {
                let _ = ValidateRect(Some(hwnd), None);
                if let Some(player) = &*app.preview.player.borrow() {
                    player.state.repaint.store(true, Relaxed);
                }
            }
            WM_PAINT => app.paint_preview(),
            WM_TIMER => app.tick_preview(),
            WM_LBUTTONDOWN => app.click_preview(hwnd, lp),
            WM_MOUSEWHEEL => app.wheel_preview((wp.0 >> 16) as i16 as i32),
            WM_CLOSE => app.close_preview(),
            WM_CTLCOLORSTATIC => {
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
