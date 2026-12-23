#![windows_subsystem = "windows"]

mod menu;
mod places;
mod recent;
mod shell;
mod sidebar;
#[cfg(test)]
mod smoke;
mod theme;

use shell::{Browser, PC};
use sidebar::Sidebar;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{LibraryLoader::GetModuleHandleW, Ole::*},
        UI::{Controls::*, HiDpi::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
    },
    core::{Error, HSTRING, PCWSTR, PWSTR, Result, w},
};

const BACK: usize = 101;
const NEXT: usize = 102;
const UP: usize = 103;
const COPY: usize = 104;
const DETAILS: usize = 105;
const TILES: usize = 106;
const LESS: usize = 107;
const MORE: usize = 108;
const PIN: usize = 109;
const MINIMIZE: usize = 120;
const MAXIMIZE: usize = 121;
const CLOSE: usize = 122;
const COPIED_TIMER: usize = 3;
const OPEN_RECENT: u32 = WM_APP + 5;
const MEDIA_FOUND: u32 = WM_APP + 7;
// Identifier, icon in Segoe MDL2 Assets, tooltip and accessible name.
const BUTTONS: [(usize, &str, &str); 12] = [
    (BACK, "\u{e72b}", "Wstecz (Alt+←)"),
    (NEXT, "\u{e72a}", "Dalej (Alt+→)"),
    (UP, "\u{e74a}", "Folder wyżej (Alt+↑)"),
    (COPY, "\u{e8c8}", "Kopiuj ścieżkę"),
    (PIN, "\u{e734}", "Dodaj do ulubionych"),
    (DETAILS, "\u{e8fd}", "Szczegóły"),
    (TILES, "\u{eca5}", "Miniatury"),
    (LESS, "\u{e71f}", "Mniejsze miniatury"),
    (MORE, "\u{e8a3}", "Większe miniatury"),
    (MINIMIZE, "\u{e921}", "Minimalizuj"),
    (MAXIMIZE, "\u{e922}", "Maksymalizuj"),
    (CLOSE, "\u{e8bb}", "Zamknij"),
];
const SIDE_WIDTH: i32 = 256;
const TITLE_HEIGHT: i32 = 50;
const CARD_TOP: i32 = 100;
const CARD_MARGIN: i32 = 12;
const CARD_RADIUS: i32 = 10;
const TREE_OPEN: u32 = WM_APP + 3;
const CLASS: PCWSTR = w!("ExplorerRust.Main");

thread_local! {
    // All controls and Shell interfaces live on the same STA. Take a short-lived
    // Rc for each message because calls into the Shell can dispatch more messages.
    static APP:RefCell<Option<Rc<App>>>=const {RefCell::new(None)};
}
fn app() -> Option<Rc<App>> {
    APP.try_with(|slot| slot.borrow().clone()).ok().flatten()
}

struct App {
    hwnd: HWND,
    edit: HWND,
    tips: HWND,
    fonts: theme::Fonts,
    icon: HICON,
    dpi: i32,
    sidebar: Sidebar,
    recent: recent::Recent,
    browser: Browser,
    recorder: places::Recorder,
    zoom: Cell<i32>,
    hover: Cell<usize>,
    copied: Cell<bool>,
}

struct Areas {
    card: RECT,
    side: RECT,
    title: RECT,
    address: RECT,
    view: RECT,
    size: RECT,
}

fn tool(hwnd: HWND, button: HWND, text: &HSTRING) -> TTTOOLINFOW {
    TTTOOLINFOW {
        cbSize: size_of::<TTTOOLINFOW>() as u32,
        uFlags: TTF_IDISHWND | TTF_SUBCLASS,
        hwnd,
        uId: button.0 as usize,
        lpszText: PWSTR(text.as_ptr().cast_mut()),
        ..Default::default()
    }
}

// Owner-drawn buttons do not report hovering, so follow the pointer here.
extern "system" fn button_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    unsafe {
        if matches!(msg, WM_MOUSEMOVE | WM_MOUSELEAVE)
            && let Some(app) = app()
        {
            let now = if msg == WM_MOUSEMOVE { id } else { 0 };
            if app.hover.replace(now) != now {
                if now != 0 {
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut track);
                }
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }
}

fn client(hwnd: HWND) -> RECT {
    let mut rect = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut rect);
    }
    rect
}
fn display_error(hwnd: HWND, error: Error) {
    unsafe {
        MessageBoxW(
            Some(hwnd),
            &HSTRING::from(format!(
                "Nie udało się otworzyć widoku.\n{}",
                error.message()
            )),
            w!("Pliki"),
            MB_OK | MB_ICONWARNING,
        );
    }
}
fn focus(hwnd: HWND) {
    unsafe {
        let _ = SetFocus(Some(hwnd));
    }
}
fn key_down(k: VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(k.0 as i32) < 0 }
}
fn text(hwnd: HWND) -> String {
    unsafe {
        let mut buf = vec![0; GetWindowTextLengthW(hwnd) as usize + 1];
        let n = GetWindowTextW(hwnd, &mut buf);
        String::from_utf16_lossy(&buf[..n as usize])
    }
}
fn select_all(hwnd: HWND) {
    unsafe {
        SendMessageW(hwnd, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
    }
}

impl App {
    fn new(hwnd: HWND) -> Result<Self> {
        unsafe {
            let dpi = GetDpiForWindow(hwnd) as i32;
            let fonts = theme::Fonts::new(dpi);
            let child = |id: usize, class: PCWSTR, title: &str, style: u32| -> Result<HWND> {
                let ctrl = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    class,
                    &HSTRING::from(title),
                    WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(style),
                    0,
                    0,
                    0,
                    0,
                    Some(hwnd),
                    Some(HMENU(id as *mut _)),
                    None,
                    None,
                )?;
                SendMessageW(ctrl, WM_SETFONT, Some(WPARAM(fonts.ui.0 as usize)), None);
                Ok(ctrl)
            };
            let tips = CreateWindowExW(
                WS_EX_TOPMOST,
                TOOLTIPS_CLASSW,
                None,
                WS_POPUP | WINDOW_STYLE(TTS_ALWAYSTIP | TTS_NOPREFIX),
                0,
                0,
                0,
                0,
                Some(hwnd),
                None,
                None,
                None,
            )?;
            for (id, _, name) in BUTTONS {
                let button = child(id, w!("BUTTON"), name, BS_OWNERDRAW as u32)?;
                let _ = SetWindowSubclass(button, Some(button_proc), id, 0);
                let text = HSTRING::from(name);
                let info = tool(hwnd, button, &text);
                SendMessageW(
                    tips,
                    TTM_ADDTOOLW,
                    None,
                    Some(LPARAM(&info as *const _ as isize)),
                );
            }
            let edit = child(110, w!("EDIT"), "", ES_AUTOHSCROLL as u32)?;
            let tree = child(
                111,
                WC_TREEVIEWW,
                "",
                TVS_HASBUTTONS
                    | TVS_LINESATROOT
                    | TVS_SHOWSELALWAYS
                    | TVS_FULLROWSELECT
                    | TVS_NOHSCROLL
                    | TVS_TRACKSELECT,
            )?;
            SendMessageW(tree, WM_SETFONT, Some(WPARAM(fonts.tree.0 as usize)), None);
            let sidebar = Sidebar::new(tree, dpi);
            let recent = recent::Recent::new(
                child(
                    112,
                    WC_LISTVIEWW,
                    "Ostatnie",
                    LVS_REPORT
                        | LVS_SHAREIMAGELISTS
                        | LVS_NOSORTHEADER
                        | LVS_SINGLESEL
                        | LVS_SHOWSELALWAYS,
                )?,
                dpi,
            );
            let browser = Browser::new(hwnd, Self::pane(hwnd, dpi))?;
            Ok(Self {
                hwnd,
                edit,
                tips,
                fonts,
                icon: LoadImageW(
                    Some(GetModuleHandleW(None)?.into()),
                    PCWSTR(1 as _),
                    IMAGE_ICON,
                    24 * dpi / 96,
                    24 * dpi / 96,
                    LR_SHARED,
                )
                .map(|icon| HICON(icon.0))
                .unwrap_or_default(),
                dpi,
                sidebar,
                recent,
                browser,
                recorder: places::Recorder::new(),
                zoom: Cell::new(0),
                hover: Cell::new(0),
                copied: Cell::new(false),
            })
        }
    }
    fn px(&self, n: i32) -> i32 {
        n * self.dpi / 96
    }
    fn card(hwnd: HWND, dpi: i32) -> RECT {
        let all = client(hwnd);
        let margin = CARD_MARGIN * dpi / 96;
        RECT {
            left: SIDE_WIDTH * dpi / 96,
            top: CARD_TOP * dpi / 96,
            right: all.right - margin,
            bottom: all.bottom - margin,
        }
    }
    fn pane(hwnd: HWND, dpi: i32) -> RECT {
        theme::inset(Self::card(hwnd, dpi), 8 * dpi / 96, 6 * dpi / 96)
    }
    fn areas(&self) -> Areas {
        let all = client(self.hwnd);
        let side = self.px(SIDE_WIDTH);
        let rect = |left, top, right, bottom| RECT {
            left,
            top: self.px(top),
            right,
            bottom: self.px(bottom),
        };
        let size = rect(
            all.right - self.px(CARD_MARGIN + 74),
            54,
            all.right - self.px(CARD_MARGIN),
            88,
        );
        let view = rect(size.left - self.px(8 + 82), 54, size.left - self.px(8), 88);
        Areas {
            card: Self::card(self.hwnd, self.dpi),
            side: RECT { right: side, ..all },
            title: rect(
                side + self.px(126),
                2,
                all.right - self.px(3 * 46 + 16),
                TITLE_HEIGHT,
            ),
            address: rect(side, 54, view.left - self.px(12), 88),
            view,
            size,
        }
    }
    fn button(&self, id: usize) -> HWND {
        unsafe { GetDlgItem(Some(self.hwnd), id as i32) }.unwrap_or_default()
    }
    fn layout(&self) {
        let pane = Self::pane(self.hwnd, self.dpi);
        let a = self.areas();
        let place = |hwnd: HWND, x: i32, y: i32, w: i32, h: i32| unsafe {
            let _ = MoveWindow(hwnd, x, y, w, h, true);
        };
        let px = |n| self.px(n);
        for (i, id) in [BACK, NEXT, UP].into_iter().enumerate() {
            let x = a.card.left + px(38 * i as i32);
            place(self.button(id), x, px(9), px(36), px(34));
        }
        for (i, id) in [CLOSE, MAXIMIZE, MINIMIZE].into_iter().enumerate() {
            let x = client(self.hwnd).right - px(46) * (i as i32 + 1);
            place(self.button(id), x, 0, px(46), px(32));
        }
        for (group, ids, width) in [
            (a.view, [DETAILS, TILES], 38),
            (a.size, [LESS, MORE], 34),
            (
                RECT {
                    left: a.address.right - px(74),
                    ..a.address
                },
                [COPY, PIN],
                34,
            ),
        ] {
            for (i, id) in ids.into_iter().enumerate() {
                let x = group.left + px(3 + width * i as i32);
                place(self.button(id), x, group.top + px(3), px(width), px(28));
            }
        }
        place(
            self.edit,
            a.address.left + px(12),
            a.address.top + px(7),
            a.address.right - a.address.left - px(92),
            px(20),
        );
        place(
            self.sidebar.hwnd,
            0,
            px(TITLE_HEIGHT + 4),
            a.side.right - px(4),
            a.card.bottom - px(TITLE_HEIGHT + 4),
        );
        unsafe {
            let _ = self.browser.inner.SetRect(None, pane);
        }
        place(
            self.recent.hwnd,
            pane.left,
            pane.top,
            pane.right - pane.left,
            pane.bottom - pane.top,
        );
        self.recent.fit(self.dpi);
        unsafe {
            let _ = InvalidateRect(Some(self.button(MAXIMIZE)), None, false);
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }
    fn paint(&self) {
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let screen = BeginPaint(self.hwnd, &mut ps);
            let all = client(self.hwnd);
            let dirty = ps.rcPaint;
            let (w, h) = (dirty.right - dirty.left, dirty.bottom - dirty.top);
            let dc = CreateCompatibleDC(Some(screen));
            let bitmap = CreateCompatibleBitmap(screen, w.max(1), h.max(1));
            let old = SelectObject(dc, bitmap.into());
            let _ = SetViewportOrgEx(dc, -dirty.left, -dirty.top, None);
            let a = self.areas();
            theme::fill(dc, &all, theme::FROST);
            // The list is a square child window, so it sits inside a rounded card.
            theme::round(dc, &a.card, self.px(CARD_RADIUS), theme::PAPER);
            let icon = self.px(24);
            let _ = DrawIconEx(
                dc,
                self.px(16),
                self.px(14),
                self.icon,
                icon,
                icon,
                0,
                None,
                DI_NORMAL,
            );
            let name = RECT {
                left: self.px(50),
                top: self.px(4),
                right: a.side.right,
                bottom: self.px(TITLE_HEIGHT - 2),
            };
            let (strong, text) = (self.fonts.strong, theme::INK);
            theme::label(dc, "Pliki", &name, strong, text, DT_LEFT);
            theme::label(
                dc,
                &self.place(),
                &a.title,
                self.fonts.title,
                theme::INK,
                DT_LEFT,
            );
            let radius = self.px(8);
            if GetFocus() == self.edit {
                theme::round(dc, &a.address, radius, theme::ACCENT);
                let inner = theme::inset(a.address, self.px(2), self.px(2));
                theme::round(dc, &inner, radius - self.px(2), theme::PAPER);
            } else {
                theme::round(dc, &a.address, radius, theme::PAPER);
            }
            theme::round(dc, &a.view, radius, theme::PAPER);
            theme::round(dc, &a.size, radius, theme::PAPER);
            let (x, y) = (dirty.left, dirty.top);
            let _ = BitBlt(screen, x, y, w, h, Some(dc), x, y, SRCCOPY);
            SelectObject(dc, old);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(dc);
            let _ = EndPaint(self.hwnd, &ps);
        }
    }
    fn place(&self) -> String {
        if self.recent.active.get() {
            return sidebar::RECENT.into();
        }
        let path = &self.browser.nav.borrow().path;
        match path.strip_suffix(r":\") {
            Some(letter) => format!("Dysk {letter}:"),
            None => places::label(path).into(),
        }
    }
    fn draw(&self, item: &DRAWITEMSTRUCT) {
        let id = item.CtlID as usize;
        let Some((_, icon, _)) = BUTTONS.iter().find(|(other, ..)| *other == id) else {
            return;
        };
        let state = item.itemState.0;
        let caption = id >= MINIMIZE;
        let pinned = id == PIN
            && !self.recent.active.get()
            && self.sidebar.pinned(&self.browser.nav.borrow().path);
        let icon = match id {
            PIN if pinned => "\u{e735}",
            COPY if self.copied.get() => "\u{e73e}",
            MAXIMIZE if unsafe { IsZoomed(self.hwnd) }.as_bool() => "\u{e923}",
            _ => icon,
        };
        let base = if caption || id <= UP {
            theme::FROST
        } else {
            theme::PAPER
        };
        let disabled = state & ODS_DISABLED.0 != 0;
        let active = !disabled && matches!((id, self.zoom.get()), (DETAILS, 0) | (TILES, 1..));
        let hover = self.hover.get() == id;
        let pressed = state & ODS_SELECTED.0 != 0;
        let (bg, fg) = if disabled {
            (base, theme::DISABLED)
        } else if active {
            (theme::ACCENT, theme::PAPER)
        } else if id == CLOSE && (hover || pressed) {
            (theme::CLOSE, theme::PAPER)
        } else {
            let fg = if pinned || id == COPY && self.copied.get() {
                theme::ACCENT
            } else {
                theme::INK
            };
            let bg = if pressed {
                theme::PRESSED
            } else if hover {
                theme::HOVER
            } else {
                base
            };
            (bg, fg)
        };
        // Draw off-screen: background and shape in two steps would flicker.
        unsafe {
            let area = item.rcItem;
            let dc = CreateCompatibleDC(Some(item.hDC));
            let bitmap = CreateCompatibleBitmap(item.hDC, area.right.max(1), area.bottom.max(1));
            let old = SelectObject(dc, bitmap.into());
            theme::fill(dc, &area, if caption { bg } else { base });
            let mut inner = area;
            if state & ODS_FOCUS.0 != 0 && state & ODS_NOFOCUSRECT.0 == 0 {
                theme::round(dc, &area, self.px(6), theme::ACCENT);
                inner = theme::inset(area, self.px(2), self.px(2));
            }
            if !caption {
                theme::round(dc, &inner, self.px(6), bg);
            }
            let font = if caption {
                self.fonts.small_icon
            } else {
                self.fonts.icon
            };
            theme::label(dc, icon, &area, font, fg, DT_CENTER);
            let _ = BitBlt(
                item.hDC,
                0,
                0,
                area.right,
                area.bottom,
                Some(dc),
                0,
                0,
                SRCCOPY,
            );
            SelectObject(dc, old);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(dc);
        }
    }
    fn address(&self) {
        let path = if self.recent.active.get() {
            sidebar::RECENT.to_string()
        } else {
            self.browser.nav.borrow().path.clone()
        };
        unsafe {
            let _ = SetWindowTextW(self.edit, &HSTRING::from(&path));
            for id in [PIN, COPY, DETAILS, TILES, LESS, MORE] {
                if let Ok(button) = GetDlgItem(Some(self.hwnd), id as i32) {
                    let enabled = !self.recent.active.get()
                        && (id != PIN || std::path::Path::new(&path).is_absolute());
                    let _ = EnableWindow(button, enabled);
                    if id == PIN {
                        let label = if self.sidebar.pinned(&path) {
                            "Usuń z ulubionych"
                        } else {
                            "Dodaj do ulubionych"
                        };
                        let label = HSTRING::from(label);
                        let _ = SetWindowTextW(button, &label);
                        let info = tool(self.hwnd, button, &label);
                        SendMessageW(
                            self.tips,
                            TTM_UPDATETIPTEXTW,
                            None,
                            Some(LPARAM(&info as *const _ as isize)),
                        );
                    }
                    let _ = InvalidateRect(Some(button), None, false);
                }
            }
        }
        unsafe {
            let _ = SetWindowTextW(
                self.hwnd,
                &HSTRING::from(format!("{} – Pliki", self.place())),
            );
            let _ = InvalidateRect(Some(self.hwnd), Some(&self.areas().title), false);
        }
        self.sidebar.mark(&path);
    }
    fn focus_list(&self) {
        if self.recent.active.get() {
            focus(self.recent.hwnd);
            return;
        }
        if let Ok(view) = self.browser.view() {
            unsafe {
                let _ = view.UIActivate(SVUIA_ACTIVATE_FOCUS.0 as u32);
            }
        }
    }
    // The length column makes the Shell list the folder again, which is visible
    // as a flash. Ask for it only where some file can have a length.
    fn find_media(&self) {
        let path = self.browser.nav.borrow().path.clone();
        if !std::path::Path::new(&path).is_absolute() {
            return;
        }
        let window = self.hwnd.0 as usize;
        std::thread::spawn(move || {
            if places::has_media(&path) {
                let path = Box::into_raw(Box::new(path));
                unsafe {
                    let window = Some(HWND(window as *mut _));
                    if PostMessageW(window, MEDIA_FOUND, WPARAM(0), LPARAM(path as isize)).is_err()
                    {
                        drop(Box::from_raw(path));
                    }
                }
            }
        });
    }
    fn navigated(&self) {
        self.recent.hide();
        self.recorder.later(&self.browser.nav.borrow().path);
        self.address();
        if self.zoom.get() > 0 {
            let _ = self.browser.set_size(self.zoom.get());
        } else {
            self.find_media();
        }
        self.focus_list();
        if let Ok(view) = self.browser.view() {
            menu::attach(&view);
            shell::style(&view);
            let _ = self.browser.nav.borrow().restore(&view);
        }
    }
    fn action(&self, id: usize) -> Result<()> {
        let command = match id {
            MINIMIZE => SC_MINIMIZE,
            CLOSE => SC_CLOSE,
            MAXIMIZE if unsafe { IsZoomed(self.hwnd) }.as_bool() => SC_RESTORE,
            MAXIMIZE => SC_MAXIMIZE,
            _ => 0,
        };
        if command != 0 {
            self.focus_list();
            return unsafe {
                PostMessageW(
                    Some(self.hwnd),
                    WM_SYSCOMMAND,
                    WPARAM(command as usize),
                    LPARAM(0),
                )
            };
        }
        if self.recent.active.get() {
            if matches!(id, BACK | UP) {
                self.recent.hide();
                self.address();
                self.focus_list();
            }
            return Ok(());
        }
        match id {
            PIN => {
                let path = self.browser.nav.borrow().path.clone();
                if std::path::Path::new(&path).is_absolute() {
                    match places::toggle(&path) {
                        Ok(paths) => {
                            self.sidebar.update_favorites(paths);
                            self.address();
                            self.focus_list();
                        }
                        Err(e) => unsafe {
                            MessageBoxW(
                                Some(self.hwnd),
                                &HSTRING::from(e.to_string()),
                                w!("Nie zapisano ulubionych"),
                                MB_ICONWARNING,
                            );
                        },
                    }
                }
            }
            BACK => {
                let _ = self.browser.travel(SBSP_NAVIGATEBACK);
            }
            NEXT => {
                let _ = self.browser.travel(SBSP_NAVIGATEFORWARD);
            }
            UP => {
                let _ = self.browser.travel(SBSP_PARENT);
            }
            COPY => {
                self.address();
                focus(self.edit);
                select_all(self.edit);
                unsafe {
                    SendMessageW(self.edit, WM_COPY, None, None);
                    self.copied.set(true);
                    SetTimer(Some(self.hwnd), COPIED_TIMER, 1500, None);
                    let _ = InvalidateRect(Some(self.button(COPY)), None, false);
                }
            }
            DETAILS | TILES | LESS | MORE => {
                let size = match id {
                    DETAILS => 0,
                    TILES => 96,
                    LESS => (self.zoom.get() - 32).max(32),
                    _ => (self.zoom.get() + 32).clamp(64, 256),
                };
                self.browser.set_size(size)?;
                if size == 0 {
                    self.find_media();
                }
                self.zoom.set(size);
                for button in [DETAILS, TILES] {
                    unsafe {
                        let _ = InvalidateRect(
                            Some(GetDlgItem(Some(self.hwnd), button as i32)?),
                            None,
                            false,
                        );
                    }
                }
                self.focus_list();
            }
            _ => {}
        }
        Ok(())
    }
    fn keyboard(&self, msg: &MSG) -> bool {
        if !matches!(msg.message, WM_KEYDOWN | WM_SYSKEYDOWN) {
            return false;
        }
        let key = VIRTUAL_KEY(msg.wParam.0 as u16);
        let ctrl = key_down(VK_CONTROL);
        let alt = key_down(VK_MENU);
        let tree = self.sidebar.hwnd;
        if matches!(key, VK_BROWSER_BACK | VK_BROWSER_FORWARD) {
            let _ = self.action(if key == VK_BROWSER_BACK { BACK } else { NEXT });
        } else if ctrl && key == VK_L || alt && key == VK_D {
            focus(self.edit);
            select_all(self.edit);
        } else if msg.hwnd == self.edit && !alt {
            match key {
                VK_RETURN => {
                    let path = text(self.edit);
                    if self.recent.active.get() && path == sidebar::RECENT {
                        self.focus_list();
                    } else if path == self.browser.nav.borrow().path {
                        self.recent.hide();
                        self.address();
                        self.focus_list();
                    } else if let Err(e) = self.browser.open(path.trim().trim_matches('"')) {
                        display_error(self.hwnd, e);
                    }
                }
                VK_ESCAPE => {
                    self.address();
                    self.focus_list();
                }
                VK_A if ctrl => select_all(self.edit),
                VK_TAB => self.focus_list(),
                _ => return false,
            }
        } else if alt && matches!(key, VK_LEFT | VK_RIGHT | VK_UP) {
            let _ = self.action(match key {
                VK_LEFT => BACK,
                VK_RIGHT => NEXT,
                _ => UP,
            });
        } else if key == VK_F6 || key == VK_TAB && msg.hwnd != tree {
            focus(tree);
            if self.sidebar.selected().is_none() {
                unsafe {
                    SendMessageW(
                        tree,
                        TVM_SELECTITEM,
                        Some(WPARAM(TVGN_CARET as usize)),
                        Some(LPARAM(
                            SendMessageW(
                                tree,
                                TVM_GETNEXTITEM,
                                Some(WPARAM(TVGN_ROOT as usize)),
                                None,
                            )
                            .0,
                        )),
                    );
                }
            }
        } else if msg.hwnd == tree {
            match key {
                VK_RETURN => self.open_selected(),
                VK_TAB => self.focus_list(),
                _ => return false,
            }
        } else if msg.hwnd == self.recent.hwnd {
            match key {
                VK_BACK | VK_ESCAPE => {
                    let _ = self.action(BACK);
                }
                VK_F5 => self.recent.refresh(self.hwnd),
                VK_RETURN => self.open_recent(),
                _ => return false,
            }
        } else {
            let mut name = [0u16; 64];
            let n = unsafe { GetClassNameW(msg.hwnd, &mut name) };
            if String::from_utf16_lossy(&name[..n as usize]).eq_ignore_ascii_case("Edit") {
                return false;
            }
            if key == VK_BACK {
                let _ = self.action(UP);
            } else if key == VK_F5 {
                let path = self.browser.nav.borrow().path.clone();
                self.sidebar.refresh(&path);
                if let Ok(v) = self.browser.view() {
                    unsafe {
                        let _ = v.Refresh();
                    }
                }
            } else if let Ok(view) = self.browser.view() {
                return unsafe { view.TranslateAccelerator(msg) == S_OK };
            } else {
                return false;
            }
        }
        true
    }
    fn open_selected(&self) {
        let Some(path) = self.sidebar.selected() else {
            return;
        };
        if path == sidebar::RECENT {
            self.recent.show(self.hwnd);
            self.address();
        } else if self.recent.active.get() && path == self.browser.nav.borrow().path {
            let _ = self.action(BACK);
        } else if let Err(e) = self.browser.open(&path) {
            display_error(self.hwnd, e);
            self.address();
        }
    }
    fn open_recent(&self) {
        let Some((path, folder)) = self.recent.selected() else {
            return;
        };
        if folder {
            if path == self.browser.nav.borrow().path {
                let _ = self.action(BACK);
                places::record(&path);
            } else if let Err(e) = self.browser.open(&path) {
                display_error(self.hwnd, e);
            }
        } else {
            let result = unsafe {
                ShellExecuteW(
                    Some(self.hwnd),
                    PCWSTR::null(),
                    &HSTRING::from(&path),
                    PCWSTR::null(),
                    PCWSTR::null(),
                    SW_SHOWNORMAL,
                )
            };
            if result.0 as usize > 32 {
                places::record(&path);
                self.recent.refresh(self.hwnd);
            } else {
                unsafe {
                    MessageBoxW(
                        Some(self.hwnd),
                        w!("Nie udało się otworzyć pliku."),
                        w!("Ostatnie"),
                        MB_ICONWARNING,
                    );
                }
            }
        }
    }
}

fn frame() -> i32 {
    unsafe { GetSystemMetrics(SM_CYSIZEFRAME) + GetSystemMetrics(SM_CXPADDEDBORDER) }
}

extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_GETMINMAXINFO => {
                let dpi = GetDpiForWindow(hwnd) as i32;
                (*(lp.0 as *mut MINMAXINFO)).ptMinTrackSize = POINT {
                    x: 820 * dpi / 96,
                    y: 420 * dpi / 96,
                };
                return LRESULT(0);
            }
            // The toolbar replaces the caption. Side and bottom borders stay with
            // the system, which keeps resizing, snapping and the window shadow.
            WM_NCCALCSIZE if wp.0 != 0 => {
                let rect = &mut (*(lp.0 as *mut NCCALCSIZE_PARAMS)).rgrc[0];
                let top = rect.top;
                DefWindowProcW(hwnd, msg, wp, lp);
                rect.top = top;
                if IsZoomed(hwnd).as_bool() {
                    rect.top += frame();
                }
                return LRESULT(0);
            }
            WM_NCHITTEST => {
                let hit = DefWindowProcW(hwnd, msg, wp, lp);
                if hit.0 != HTCLIENT as isize {
                    return hit;
                }
                let mut point = POINT {
                    x: lp.0 as i16 as i32,
                    y: (lp.0 >> 16) as i16 as i32,
                };
                let _ = ScreenToClient(hwnd, &mut point);
                let dpi = GetDpiForWindow(hwnd) as i32;
                return LRESULT(if point.y < 6 && !IsZoomed(hwnd).as_bool() {
                    HTTOP
                } else if point.y < TITLE_HEIGHT * dpi / 96 {
                    HTCAPTION
                } else {
                    HTCLIENT
                } as isize);
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_CLOSE => {
                let old = APP.with_borrow_mut(Option::take);
                drop(old);
                let _ = DestroyWindow(hwnd);
                return LRESULT(0);
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                return LRESULT(0);
            }
            _ => {}
        }
        if let Some(app) = app() {
            match msg {
                WM_APPCOMMAND => {
                    // APPCOMMAND_BROWSER_BACKWARD / FORWARD, excluding device bits.
                    let direction = match (lp.0 >> 16) & 0xfff {
                        1 => BACK,
                        2 => NEXT,
                        _ => return DefWindowProcW(hwnd, msg, wp, lp),
                    };
                    let _ = app.action(direction);
                    return LRESULT(1);
                }
                WM_SIZE if wp.0 != SIZE_MINIMIZED as usize => app.layout(),
                MEDIA_FOUND => {
                    let path = Box::from_raw(lp.0 as *mut String);
                    if app.zoom.get() == 0
                        && !app.recent.active.get()
                        && *path == app.browser.nav.borrow().path
                    {
                        let _ = app.browser.show_duration();
                    }
                }
                WM_TIMER if wp.0 == COPIED_TIMER => {
                    let _ = KillTimer(Some(hwnd), COPIED_TIMER);
                    app.copied.set(false);
                    let _ = InvalidateRect(Some(app.button(COPY)), None, false);
                }
                WM_PAINT => app.paint(),
                WM_CTLCOLOREDIT => {
                    let dc = HDC(wp.0 as *mut _);
                    SetTextColor(dc, theme::INK);
                    SetBkColor(dc, theme::PAPER);
                    SetDCBrushColor(dc, theme::PAPER);
                    return LRESULT(GetStockObject(DC_BRUSH).0 as isize);
                }
                WM_LBUTTONDOWN => {
                    let point = POINT {
                        x: lp.0 as i16 as i32,
                        y: (lp.0 >> 16) as i16 as i32,
                    };
                    if PtInRect(&app.areas().address, point).as_bool() {
                        focus(app.edit);
                        select_all(app.edit);
                    }
                }
                WM_COMMAND if matches!((wp.0 >> 16) as u32, EN_SETFOCUS | EN_KILLFOCUS) => {
                    let _ = InvalidateRect(Some(hwnd), Some(&app.areas().address), false);
                }
                WM_DRAWITEM if (BACK..=CLOSE).contains(&wp.0) => {
                    app.draw(&*(lp.0 as *const DRAWITEMSTRUCT));
                    return LRESULT(1);
                }
                WM_COMMAND if wp.0 >> 16 == 0 && (BACK..=CLOSE).contains(&wp.0) => {
                    if let Err(e) = app.action(wp.0) {
                        display_error(hwnd, e);
                    }
                }
                WM_NOTIFY => {
                    let header = &*(lp.0 as *const NMHDR);
                    if header.hwndFrom == app.sidebar.hwnd && header.code == NM_CUSTOMDRAW {
                        let event = &*(lp.0 as *const NMTVCUSTOMDRAW);
                        return LRESULT(app.sidebar.draw(event, &app.fonts, app.dpi) as isize);
                    }
                    if header.hwndFrom == app.sidebar.hwnd && header.code == TVN_ITEMEXPANDINGW {
                        let event = &*(lp.0 as *const NMTREEVIEWW);
                        if event.action == TVE_EXPAND {
                            app.sidebar.expand(event.itemNew.hItem);
                        }
                    }
                    if header.hwndFrom == app.recent.hwnd && header.code == LVN_ITEMACTIVATE {
                        let _ = PostMessageW(Some(hwnd), OPEN_RECENT, WPARAM(0), LPARAM(0));
                    }
                    if header.hwndFrom == app.sidebar.hwnd && header.code == NM_CLICK {
                        let mut hit = TVHITTESTINFO::default();
                        let _ = GetCursorPos(&mut hit.pt);
                        let _ = ScreenToClient(header.hwndFrom, &mut hit.pt);
                        SendMessageW(
                            header.hwndFrom,
                            TVM_HITTEST,
                            None,
                            Some(LPARAM(&mut hit as *mut _ as isize)),
                        );
                        if hit.hItem != HTREEITEM(0) && !hit.flags.contains(TVHT_ONITEMBUTTON) {
                            let _ = PostMessageW(Some(hwnd), TREE_OPEN, WPARAM(0), LPARAM(0));
                        }
                    }
                }
                TREE_OPEN => app.open_selected(),
                WM_TIMER if wp.0 == sidebar::BRANCH_TIMER => {
                    let _ = KillTimer(Some(hwnd), sidebar::BRANCH_TIMER);
                    app.sidebar.ready(hwnd);
                }
                sidebar::BRANCH_READY => app.sidebar.ready(hwnd),
                OPEN_RECENT => app.open_recent(),
                recent::LOADED => app.recent.loaded(),
                WM_ACTIVATEAPP if wp.0 != 0 && app.recent.active.get() => app.recent.refresh(hwnd),
                shell::NAVIGATED => app.navigated(),
                shell::FAILED => app.address(),
                _ => return DefWindowProcW(hwnd, msg, wp, lp),
            }
            return LRESULT(0);
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}

fn create(start: &str) -> Result<HWND> {
    unsafe {
        InitCommonControls();
        theme::start();
        let instance = GetModuleHandleW(None)?.into();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hIcon: LoadIconW(Some(instance), PCWSTR(1 as _)).unwrap_or_default(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return Err(Error::from_thread());
        }
        let dpi = GetDpiForSystem() as i32;
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            w!("Pliki"),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            (1120 * dpi / 96).min(GetSystemMetrics(SM_CXSCREEN) - 40),
            (710 * dpi / 96).min(GetSystemMetrics(SM_CYSCREEN) - 80),
            None,
            None,
            Some(instance),
            None,
        )?;
        let app = Rc::new(App::new(hwnd)?);
        APP.with_borrow_mut(|slot| *slot = Some(app.clone()));
        // Apply WM_NCCALCSIZE before the first frame.
        SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        )?;
        app.layout();
        let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
        if let Err(e) = app.browser.open(start) {
            display_error(hwnd, e);
            app.browser.open(PC)?;
        }
        Ok(hwnd)
    }
}
fn dispatch(msg: &MSG) {
    // Consume both halves before child controls can generate WM_APPCOMMAND.
    if matches!(
        msg.message,
        WM_XBUTTONDOWN | WM_XBUTTONDBLCLK | WM_XBUTTONUP
    ) && let Some(a) = app()
        && (msg.hwnd == a.hwnd || unsafe { IsChild(a.hwnd, msg.hwnd).as_bool() })
    {
        let button = (msg.wParam.0 >> 16) as u16;
        if matches!(button, XBUTTON1 | XBUTTON2) {
            if msg.message == WM_XBUTTONUP {
                let _ = a.action(if button == XBUTTON1 { BACK } else { NEXT });
            }
            return;
        }
    }
    if !app().is_some_and(|app| app.keyboard(msg)) {
        unsafe {
            let _ = TranslateMessage(msg);
            DispatchMessageW(msg);
        }
    }
}
fn run() -> Result<()> {
    create(&std::env::args().nth(1).unwrap_or_else(|| PC.into()))?;
    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
        dispatch(&msg);
    }
    Ok(())
}
fn main() -> Result<()> {
    unsafe {
        OleInitialize(None)?;
    }
    let result = run();
    unsafe {
        OleUninitialize();
    }
    result
}
