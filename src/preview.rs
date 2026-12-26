// Shows the chosen file in a large window without starting any program.
pub mod image;
mod load;
mod markdown;
mod play;
pub mod svg;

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
    thread::JoinHandle,
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Controls::{
                EM_SETMARGINS, EM_SETRECT,
                RichEdit::{EM_EXLIMITTEXT, EM_SETTEXTEX, SETTEXTEX, ST_DEFAULT},
            },
            Input::KeyboardAndMouse::*,
            WindowsAndMessaging::*,
        },
    },
    core::{HSTRING, PCWSTR, Result, w},
};

const LOADED: u32 = WM_APP + 12;
pub const FOLLOW: u32 = WM_APP + 13;
const CLASS: PCWSTR = w!("ExplorerRust.Preview");
const TIMER: usize = 1;
// Far from any screen.
const AWAY: i32 = -32000;
const HEAD: i32 = 52;
const FOOT: i32 = 48;
const EDGE: i32 = 16;
const KEPT: usize = 6;

// The file, the time of its last change and the page.
type Key = (String, u64, u32);

// Grows with every shown file. Reading gives up when its file was passed by.
static ID: AtomicU64 = AtomicU64::new(0);

#[derive(Default)]
pub struct Preview {
    window: Cell<HWND>,
    screen: Cell<HWND>,
    text: Cell<HWND>,
    // Formatted text. Created with the first use.
    rich: Cell<HWND>,
    font: Cell<HFONT>,
    shown: RefCell<Option<(String, Entry)>>,
    content: RefCell<Option<(Key, Content)>>,
    // Files read in advance or a moment ago, and those being read.
    ready: RefCell<Vec<(Key, Content)>>,
    asked: RefCell<Vec<Key>>,
    player: RefCell<Option<Player>>,
    // Stopped players that may still hold their files.
    leaving: RefCell<Vec<JoinHandle<()>>>,
    page: Cell<u32>,
    wheel: Cell<i32>,
    following: Cell<bool>,
    // Placed and being filled, but not on screen yet.
    veiled: Cell<bool>,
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
        let Some((path, entry)) = self.list().focused_file() else {
            return;
        };
        // With an open preview such a file shows only its name.
        if !load::supported(&entry) && !self.previewing() {
            return;
        }
        if self.preview.window.get().is_invalid()
            && let Err(e) = self.create_preview()
        {
            crate::display_error(self.hwnd, e);
            return;
        }
        let opening = !self.previewing();
        if opening {
            self.place_preview();
            self.preview.veiled.set(true);
        }
        self.preview.page.set(0);
        self.stop_player();
        let sound = load::plays(&entry);
        *self.preview.shown.borrow_mut() = Some((path.clone(), entry));
        // The old picture stays until the new one is ready, which looks calmer.
        self.load_preview();
        if sound {
            let screen = self.preview.screen.get();
            let earlier = self.preview.leaving.take();
            *self.preview.player.borrow_mut() = Some(Player::new(&path, screen, earlier));
        }
        let window = self.preview.window.get();
        unsafe {
            SetTimer(Some(window), TIMER, 100, None);
            let _ = InvalidateRect(Some(window), None, false);
        }
    }
    // Windows may stop every window for a third of a second right after a new
    // one appears, so the preview appears once its content is painted. A slow
    // file does not hold it for longer than one tick of the timer.
    fn unveil(&self) {
        if self.preview.veiled.replace(false) {
            let window = self.preview.window.get();
            let all = RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_UPDATENOW;
            unsafe {
                let _ = RedrawWindow(Some(window), None, None, all);
            }
            theme::cloak(window, false);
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
            theme::at_once(window);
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
            theme::cloak(window, true);
            let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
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
        let page = self.preview.page.get();
        ID.fetch_add(1, Relaxed);
        let ready = {
            let mut ready = self.preview.ready.borrow_mut();
            let found = ready
                .iter()
                .position(|(key, _)| (&key.0, key.1, key.2) == (&path, entry.time, page));
            found.map(|i| ready.remove(i))
        };
        match ready {
            Some((key, content)) => self.fill_preview(key, content),
            None => self.read_preview(path, entry, page),
        }
    }
    // The neighbours are read in advance, so that arrows show them at once.
    fn read_beside(&self) {
        let shown = self.preview.shown.borrow().clone();
        let (page, count) = match self.preview.content.borrow().as_ref().map(|c| &c.1) {
            Some(Content::Page(_, page, count)) => (*page, *count),
            _ => (0, 0),
        };
        if let Some((path, entry)) = shown
            && page + 1 < count
        {
            let key = (path.clone(), entry.time, page + 1);
            if !self
                .preview
                .ready
                .borrow()
                .iter()
                .any(|(old, _)| *old == key)
            {
                self.read_preview(path, entry, page + 1);
            }
        }
        for next in [true, false] {
            if let Some((_, path, entry)) = self.list().beside(next, load::supported)
                && !self
                    .preview
                    .ready
                    .borrow()
                    .iter()
                    .any(|(key, _)| key.0 == path)
            {
                self.read_preview(path, entry, 0);
            }
        }
    }
    fn read_preview(&self, path: String, entry: Entry, page: u32) {
        let key: Key = (path, entry.time, page);
        if self.preview.asked.borrow().contains(&key) {
            return;
        }
        self.preview.asked.borrow_mut().push(key.clone());
        let id = ID.load(Relaxed);
        let body = self.preview_body();
        let room = SIZE {
            cx: (body.right - body.left).max(1),
            cy: (body.bottom - body.top).max(1),
        };
        let window = self.preview.window.get().0 as usize;
        std::thread::spawn(move || {
            // Holding an arrow key passes many files in a moment.
            let late = ID.load(Relaxed) > id + 1;
            let content = (!late).then(|| load::load(&key.0, &entry, room, page));
            let answer = Box::into_raw(Box::new((key, content)));
            unsafe {
                let window = Some(HWND(window as *mut _));
                if PostMessageW(window, LOADED, WPARAM(0), LPARAM(answer as isize)).is_err() {
                    drop(Box::from_raw(answer));
                }
            }
        });
    }
    fn loaded_preview(&self, key: Key, content: Option<Content>) {
        self.preview
            .asked
            .borrow_mut()
            .retain(|asked| *asked != key);
        let current = match &*self.preview.shown.borrow() {
            Some((path, entry)) => (path.clone(), entry.time, self.preview.page.get()),
            None => return,
        };
        match content {
            Some(content) if key == current => self.fill_preview(key, content),
            Some(content) => self.keep(key, content),
            // It was passed by and came back before the answer.
            None if key == current => self.load_preview(),
            None => {}
        }
    }
    fn keep(&self, key: Key, content: Content) {
        let mut ready = self.preview.ready.borrow_mut();
        ready.retain(|(old, _)| *old != key);
        ready.push((key, content));
        if ready.len() > KEPT {
            ready.remove(0);
        }
    }
    fn fill_preview(&self, key: Key, content: Content) {
        let text = self.preview.text.get();
        let show = matches!(content, Content::Text(..));
        unsafe {
            if let Content::Text(value, _) = &content {
                let _ = SetWindowTextW(text, &HSTRING::from(value));
                let mut area = client(text);
                area.left += self.px(16);
                area.top += self.px(14);
                let area = Some(LPARAM(&area as *const _ as isize));
                SendMessageW(text, EM_SETRECT, None, area);
            }
            let _ = ShowWindow(text, if show { SW_SHOWNA } else { SW_HIDE });
        }
        if let Content::Rich(page, _) = &content {
            self.show_rich(page);
        } else {
            self.hide_rich();
        }
        if let Content::Page(_, page, _) = &content {
            self.preview.page.set(*page);
        }
        let old = self.preview.content.replace(Some((key, content)));
        if let Some((key, content)) = old {
            self.keep(key, content);
        }
        self.repaint_preview();
        self.unveil();
        self.read_beside();
    }
    fn show_rich(&self, page: &str) {
        let body = self.preview_body();
        let (w, h) = (body.right - body.left, body.bottom - body.top);
        unsafe {
            if self.preview.rich.get().is_invalid() {
                let style = ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL | ES_NOHIDESEL;
                let rich = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("RICHEDIT50W"),
                    None,
                    WS_CHILD | WS_VSCROLL | WINDOW_STYLE(style as u32),
                    body.left,
                    body.top,
                    w,
                    h,
                    Some(self.preview.window.get()),
                    None,
                    None,
                    None,
                );
                self.preview.rich.set(rich.unwrap_or_default());
            }
            let rich = self.preview.rich.get();
            let _ = MoveWindow(rich, body.left, body.top, w, h, false);
            SendMessageW(rich, EM_EXLIMITTEXT, None, Some(LPARAM(16 << 20)));
            let format = SETTEXTEX {
                flags: ST_DEFAULT,
                codepage: 0,
            };
            let page: Vec<u8> = page.bytes().chain([0]).collect();
            let format = Some(WPARAM(&format as *const _ as usize));
            let page = Some(LPARAM(page.as_ptr() as isize));
            SendMessageW(rich, EM_SETTEXTEX, format, page);
            // Lines across a whole wide screen are hard to read.
            let column = self.px(markdown::WIDTH as i32 / 15).min(w - self.px(40));
            let side = (w - column) / 2;
            let area = RECT {
                left: side,
                top: self.px(20),
                right: side + column,
                bottom: h - self.px(8),
            };
            SendMessageW(
                rich,
                EM_SETRECT,
                None,
                Some(LPARAM(&area as *const _ as isize)),
            );
            let _ = ShowWindow(rich, SW_SHOWNA);
        }
    }
    fn hide_rich(&self) {
        unsafe {
            let _ = ShowWindow(self.preview.rich.get(), SW_HIDE);
        }
    }
    fn repaint_preview(&self) {
        unsafe {
            let _ = InvalidateRect(Some(self.preview.window.get()), None, false);
        }
    }
    fn stop_player(&self) {
        let player = self.preview.player.borrow_mut().take();
        if let Some(thread) = player.and_then(Player::stop) {
            let mut leaving = self.preview.leaving.borrow_mut();
            leaving.retain(|thread| !thread.is_finished());
            leaving.push(thread);
        }
        unsafe {
            let _ = ShowWindow(self.preview.screen.get(), SW_HIDE);
        }
    }
    // Closes the window and waits until the file can be moved or deleted.
    pub fn close_preview(&self) {
        self.hide_preview();
        play::wait(self.preview.leaving.take());
    }
    pub fn hide_preview(&self) {
        if !self.previewing() {
            return;
        }
        ID.fetch_add(1, Relaxed);
        self.stop_player();
        self.hide_rich();
        self.preview.shown.take();
        self.preview.content.take();
        self.preview.veiled.set(false);
        self.preview.ready.take();
        unsafe {
            let window = self.preview.window.get();
            let _ = KillTimer(Some(window), TIMER);
            theme::cloak(window, true);
            // Out of the way of the mouse as well.
            let flags = SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE;
            let _ = SetWindowPos(window, None, AWAY, AWAY, 0, 0, flags);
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
        let now = self.list().focused_file().map(|(path, _)| path);
        let old = self.preview.shown.borrow().as_ref().map(|s| s.0.clone());
        if old.is_some() && now.is_some() && old != now {
            self.show_preview();
        }
    }
    fn turn_page(&self, step: i32) {
        let count = match self.preview.content.borrow().as_ref().map(|c| &c.1) {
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
        let list = hwnd == self.list().hwnd;
        let texts = [self.preview.text.get(), self.preview.rich.get()];
        let text = !hwnd.is_invalid() && texts.contains(&hwnd);
        if !self.previewing() {
            if list && key == VK_SPACE && !ctrl {
                self.show_preview();
                return Some(true);
            }
            let moves = matches!(
                key,
                VK_UP | VK_DOWN | VK_LEFT | VK_RIGHT | VK_CONTROL | VK_SHIFT | VK_MENU
            );
            if !moves && !self.preview.leaving.borrow().is_empty() {
                play::wait(self.preview.leaving.take());
            }
            return None;
        }
        if !list && !text {
            return None;
        }
        match key {
            VK_SPACE | VK_ESCAPE => {
                self.focus_list();
                self.hide_preview();
                Some(true)
            }
            VK_CONTROL | VK_SHIFT | VK_MENU => None,
            // Copying a part of the text.
            VK_C | VK_A if text && ctrl => Some(false),
            VK_UP | VK_DOWN | VK_LEFT | VK_RIGHT if text => {
                self.focus_list();
                self.list()
                    .step(matches!(key, VK_DOWN | VK_RIGHT), load::supported);
                Some(true)
            }
            VK_PRIOR | VK_NEXT => {
                let next = key == VK_NEXT;
                self.turn_page(if next { 1 } else { -1 });
                let line = if next { SB_PAGEDOWN } else { SB_PAGEUP };
                self.scroll_preview(line.0, 1);
                Some(true)
            }
            // Among icons up and down change the row, but the next file is always
            // to the right, also behind the end of a row.
            VK_UP | VK_DOWN | VK_LEFT | VK_RIGHT
                if !self.list().on_board()
                    && (self.list().zoom() == 0 || matches!(key, VK_LEFT | VK_RIGHT)) =>
            {
                self.list()
                    .step(matches!(key, VK_DOWN | VK_RIGHT), load::supported);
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
        let text = match self.preview.content.borrow().as_ref().map(|c| &c.1) {
            Some(Content::Text(..)) => self.preview.text.get(),
            Some(Content::Rich(..)) => self.preview.rich.get(),
            _ => return,
        };
        for _ in 0..times {
            let line = Some(WPARAM(line as usize));
            unsafe { SendMessageW(text, WM_VSCROLL, line, None) };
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
            return self.hide_preview();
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
        let content = content.as_ref().map(|(_, content)| content);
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
        match content {
            Some(Content::Picture(_, size)) if !size.is_empty() => about.insert(0, size.clone()),
            Some(Content::Page(_, page, count)) => {
                about.insert(0, format!("Strona {} z {count}", page + 1));
            }
            Some(Content::Text(_, true) | Content::Rich(_, true)) => {
                about.insert(0, "Początek pliku".into())
            }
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
        match content {
            Some(Content::Picture(picture, _) | Content::Page(picture, ..)) => {
                let x = (body.left + body.right - picture.width) / 2;
                let y = (body.top + body.bottom - picture.height) / 2;
                list::blit(dc, picture, x, y, false);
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
            let text = if matches!(content, Some(Content::Page(_, _, 2..))) {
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
    pub fn preview_ready(&self) -> bool {
        let shown = self.preview.shown.borrow().as_ref().map(|s| s.0.clone());
        let content = self.preview.content.borrow();
        shown.is_some()
            && !self.preview.veiled.get()
            && shown.as_ref() == content.as_ref().map(|c| &c.0.0)
            && content
                .as_ref()
                .is_some_and(|c| c.0.2 == self.preview.page.get())
    }
    // Whether the neighbours have been read too.
    #[cfg(test)]
    pub fn preview_idle(&self) -> bool {
        self.preview_ready() && self.preview.asked.borrow().is_empty()
    }
    // The picture and the place for it.
    #[cfg(test)]
    pub fn preview_sizes(&self) -> ((i32, i32), (i32, i32)) {
        let body = self.preview_body();
        let picture = match self.preview.content.borrow().as_ref().map(|c| &c.1) {
            Some(Content::Picture(picture, _)) => (picture.width, picture.height),
            _ => (0, 0),
        };
        (picture, (body.right - body.left, body.bottom - body.top))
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
        let content = match self.preview.content.borrow().as_ref().map(|c| &c.1) {
            Some(Content::Picture(picture, size)) => {
                format!("obraz {} {size}", picture.width.max(picture.height) > 100)
            }
            Some(Content::Text(..)) => crate::text(self.preview.text.get()),
            Some(Content::Rich(..)) => crate::text(self.preview.rich.get()),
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
            let (key, content) = *Box::from_raw(lp.0 as *mut (Key, Option<Content>));
            if let Some(app) = app() {
                app.loaded_preview(key, content);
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
            WM_TIMER => {
                app.unveil();
                app.tick_preview();
            }
            WM_LBUTTONDOWN => app.click_preview(hwnd, lp),
            WM_MOUSEWHEEL => app.wheel_preview((wp.0 >> 16) as i16 as i32),
            WM_CLOSE => app.hide_preview(),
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
