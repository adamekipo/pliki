#![windows_subsystem = "windows"]

mod agents;
mod awake;
mod copy;
mod crumbs;
mod disk;
mod drop;
mod filter;
mod icons;
mod jobs;
mod jump;
mod list;
mod looks;
mod menu;
mod panes;
mod place;
mod places;
mod preview;
mod setup;
mod shell;
mod sidebar;
mod sizes;
#[cfg(test)]
mod smoke;
mod tabs;
mod theme;
mod toolbox;
mod watch;
mod work;
mod zoom;

use disk::{PC, RECENT};
use list::How;
use sidebar::Sidebar;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{
            DataExchange::GetClipboardSequenceNumber, LibraryLoader::GetModuleHandleW, Ole::*,
        },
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
const PIN: usize = 109;
const AGENTS: usize = 116;
const SEARCH: usize = 123;
const CREATE: usize = 117;
// 110 to 113 are the address, the tree, the list and the pinned folders.
const CONSOLE: usize = 114;
const MINIMIZE: usize = 120;
const MAXIMIZE: usize = 121;
const CLOSE: usize = 122;
const COPIED_TIMER: usize = 3;
const OPEN_FILES: u32 = WM_APP + 7;
const OPEN_PATH: u32 = WM_APP + 8;
// Identifier, icon in Segoe MDL2 Assets, tooltip and accessible name.
const BUTTONS: &[(usize, &str, &str)] = &[
    (BACK, "\u{e72b}", "Wstecz (Alt+←)"),
    (NEXT, "\u{e72a}", "Dalej (Alt+→)"),
    (UP, "\u{e74a}", "Folder wyżej (Alt+↑)"),
    (COPY, "\u{e8c8}", "Kopiuj ścieżkę"),
    (filter::BUTTON, "\u{e71c}", "Filtruj ten folder (Ctrl+F)"),
    (PIN, "\u{e734}", "Dodaj do ulubionych"),
    (AGENTS, "\u{e99a}", "Otwórz folder w programie z AI"),
    (CONSOLE, "\u{e756}", "Otwórz tu PowerShell"),
    (SEARCH, "\u{e721}", "Szukaj plików (Ctrl+Shift+F)"),
    (CREATE, "\u{e8f4}", "Nowy folder (Ctrl+Shift+N)"),
    (DETAILS, "\u{e8fd}", "Szczegóły (Ctrl+Shift+6)"),
    (jump::BUTTON, "\u{e8b7}", "Skocz do folderu (Ctrl+P)"),
    (
        TILES,
        "\u{eca5}",
        "Miniatury (Ctrl+Shift+2, rozmiar: Ctrl+kółko)",
    ),
    (MINIMIZE, "\u{e921}", "Minimalizuj"),
    (MAXIMIZE, "\u{e922}", "Maksymalizuj"),
    (CLOSE, "\u{e8bb}", "Zamknij"),
    (panes::ONE, "", "Jedna kolumna (Ctrl+Alt+1)"),
    (panes::ONE + 1, "", "Dwie kolumny (Ctrl+Alt+2)"),
    (panes::ONE + 2, "", "Trzy kolumny (Ctrl+Alt+3)"),
    (panes::FOUR, "", "Cztery kafle (Ctrl+Alt+4)"),
];
// Those inside the address field, in their order on screen.
const INSIDE: [usize; 3] = [COPY, filter::BUTTON, PIN];
// Other programs that open the current folder.
const PROGRAMS: [usize; 3] = [SEARCH, AGENTS, CONSOLE];
const TITLE_HEIGHT: i32 = 50;
const CARD_TOP: i32 = 100;
// Opening more things at once by mistake would flood the screen.
const MANY: usize = 15;
const CARD_MARGIN: i32 = 12;
const CARD_RADIUS: i32 = 10;
const TREE_OPEN: u32 = WM_APP + 3;
const STARTED: u32 = WM_APP + 62;
// The keyboard has left the address.
const ADDRESS_LEFT: u32 = WM_APP + 63;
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
    panes: panes::Panes,
    crumbs: crumbs::Bar,
    // Where the keyboard was when another program took over.
    away: Cell<HWND>,
    filter: filter::Bar,
    recorder: places::Recorder,
    preview: preview::Preview,
    jobs: jobs::Jobs,
    jump: jump::Jump,
    agents: agents::Chooser,
    transfers: RefCell<Vec<drop::Transfer>>,
    closing: Cell<bool>,
    tabs: tabs::Tabs,
    hover: Cell<usize>,
    copied: Cell<bool>,
}

struct Areas {
    programs: RECT,
    card: RECT,
    side: RECT,
    title: RECT,
    address: RECT,
    create: RECT,
    panes: RECT,
    view: RECT,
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
                    if now == AGENTS {
                        app.expect_agents();
                    }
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
            for &(id, _, name) in BUTTONS {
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
            let _ = ShowWindow(edit, SW_HIDE);
            let field = child(filter::FIELD, w!("EDIT"), "", ES_AUTOHSCROLL as u32)?;
            let style = (WS_VSCROLL | WS_CLIPSIBLINGS).0;
            let tree = child(111, sidebar::class(), "", style)?;
            let sidebar = Sidebar::new(tree, dpi);
            let panes = panes::Panes::new(hwnd, fonts.tree, dpi)?;
            let app = Self {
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
                panes,
                crumbs: crumbs::Bar::default(),
                away: Cell::default(),
                filter: filter::Bar::new(field),
                recorder: places::Recorder::new(),
                preview: preview::Preview::default(),
                jobs: jobs::Jobs::default(),
                jump: jump::Jump::default(),
                agents: agents::Chooser::default(),
                transfers: RefCell::default(),
                closing: Cell::new(false),
                tabs: Default::default(),
                hover: Cell::new(0),
                copied: Cell::new(false),
            };
            app.assign_tab(0, app.list().hwnd);
            Ok(app)
        }
    }
    fn px(&self, n: i32) -> i32 {
        n * self.dpi / 96
    }
    fn card(hwnd: HWND, dpi: i32) -> RECT {
        let all = client(hwnd);
        let margin = CARD_MARGIN * dpi / 96;
        RECT {
            left: place::side(hwnd, dpi),
            top: CARD_TOP * dpi / 96,
            right: all.right - margin,
            bottom: all.bottom - margin,
        }
    }
    #[cfg(test)]
    fn pane(hwnd: HWND, dpi: i32) -> RECT {
        theme::inset(Self::card(hwnd, dpi), 8 * dpi / 96, 6 * dpi / 96)
    }
    fn areas(&self) -> Areas {
        let all = client(self.hwnd);
        let side = place::side(self.hwnd, self.dpi);
        let rect = |left, top, right, bottom| RECT {
            left,
            top: self.px(top),
            right,
            bottom: self.px(bottom),
        };
        let edge = all.right - self.px(CARD_MARGIN);
        let view = rect(edge - self.px(82), 54, edge, 88);
        let gap = self.px(8);
        let width = self.px(if self.all_pane_buttons() { 142 } else { 42 });
        let panes = rect(view.left - gap - width, 54, view.left - gap, 88);
        let create = rect(panes.left - gap - self.px(42), 54, panes.left - gap, 88);
        let programs = rect(create.left - gap - self.px(108), 54, create.left - gap, 88);
        Areas {
            card: Self::card(self.hwnd, self.dpi),
            side: RECT { right: side, ..all },
            title: rect(
                side + self.px(126),
                2,
                all.right - self.px(3 * 46 + 16),
                TITLE_HEIGHT,
            ),
            address: rect(side, 54, programs.left - gap, 88),
            programs,
            create,
            panes,
            view,
        }
    }
    fn button(&self, id: usize) -> HWND {
        unsafe { GetDlgItem(Some(self.hwnd), id as i32) }.unwrap_or_default()
    }
    fn layout(&self) {
        self.place_tabs();
        let a = self.areas();
        // Without SWP_NOCOPYBITS Windows moves the old picture of a button, and by
        // then a neighbour may already stand in that place.
        let place = |hwnd: HWND, x: i32, y: i32, w: i32, h: i32| unsafe {
            let flags = SWP_NOCOPYBITS | SWP_NOZORDER | SWP_NOACTIVATE;
            let _ = SetWindowPos(hwnd, None, x, y, w, h, flags);
        };
        let px = |n| self.px(n);
        for (i, id) in [BACK, NEXT, UP].into_iter().enumerate() {
            let x = a.card.left + px(38 * i as i32);
            place(self.button(id), x, px(9), px(36), px(34));
        }
        let x = a.side.right - px(50);
        place(self.button(jump::BUTTON), x, px(9), px(36), px(34));
        for (i, id) in [CLOSE, MAXIMIZE, MINIMIZE].into_iter().enumerate() {
            let x = client(self.hwnd).right - px(46) * (i as i32 + 1);
            place(self.button(id), x, 0, px(46), px(32));
        }
        let layouts = panes::ONE..=panes::FOUR;
        let current = panes::ONE + self.pane_count() - 1;
        let (shown, hidden): (Vec<_>, Vec<_>) =
            layouts.partition(|id| self.all_pane_buttons() || *id == current);
        for (ids, how) in [(&shown, SW_SHOWNA), (&hidden, SW_HIDE)] {
            for id in ids {
                unsafe {
                    let _ = ShowWindow(self.button(*id), how);
                }
            }
        }
        let layout_width = if shown.len() > 1 { 34 } else { 36 };
        let tools = px(34 * INSIDE.len() as i32);
        for (group, ids, width) in [
            (a.view, &[DETAILS, TILES][..], 38),
            (a.programs, &PROGRAMS, 34),
            (a.create, &[CREATE], 36),
            (a.panes, &shown, layout_width),
            (
                RECT {
                    left: a.address.right - tools - px(6),
                    ..a.address
                },
                &INSIDE,
                34,
            ),
        ] {
            for (i, &id) in ids.iter().enumerate() {
                let x = group.left + px(3 + width * i as i32);
                place(self.button(id), x, group.top + px(3), px(width), px(28));
            }
        }
        place(
            self.edit,
            a.address.left + px(12),
            a.address.top + px(7),
            a.address.right - a.address.left - tools - px(24),
            px(20),
        );
        place(
            self.sidebar.hwnd,
            0,
            px(TITLE_HEIGHT + 4),
            a.side.right - px(4),
            a.card.bottom - px(TITLE_HEIGHT + 4),
        );
        self.layout_panes();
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
            self.paint_panes(dc);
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
            if self.typing() {
                let edge = self.px(2);
                theme::framed(dc, &a.address, radius, theme::PAPER, theme::FROST, edge);
            } else {
                theme::shape(dc, &a.address, radius, theme::PAPER, theme::FROST);
            }
            theme::shape(dc, &a.programs, radius, theme::PAPER, theme::FROST);
            theme::shape(dc, &a.create, radius, theme::PAPER, theme::FROST);
            theme::shape(dc, &a.panes, radius, theme::PAPER, theme::FROST);
            theme::shape(dc, &a.view, radius, theme::PAPER, theme::FROST);
            self.paint_crumbs(dc);
            self.paint_filter(dc);
            let (x, y) = (dirty.left, dirty.top);
            let _ = BitBlt(screen, x, y, w, h, Some(dc), x, y, SRCCOPY);
            SelectObject(dc, old);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(dc);
            let _ = EndPaint(self.hwnd, &ps);
        }
    }
    fn place(&self) -> String {
        let path = self.list().path();
        match path.strip_suffix(r":\") {
            Some(letter) => format!("Dysk {letter}:"),
            None => places::label(&path).into(),
        }
    }
    fn draw(&self, item: &DRAWITEMSTRUCT) {
        let id = item.CtlID as usize;
        let Some((_, icon, _)) = BUTTONS.iter().find(|(other, ..)| *other == id) else {
            return;
        };
        let state = item.itemState.0;
        let caption = (MINIMIZE..=CLOSE).contains(&id);
        let layout = id >= panes::ONE;
        let pinned = id == PIN && self.sidebar.pinned(&self.list().path());
        let icon = match id {
            PIN if pinned => "\u{e735}",
            COPY if self.copied.get() => "\u{e73e}",
            MAXIMIZE if unsafe { IsZoomed(self.hwnd) }.as_bool() => "\u{e923}",
            _ => icon,
        };
        let base = if caption || id <= UP || id == jump::BUTTON {
            theme::FROST
        } else {
            theme::PAPER
        };
        let disabled = state & ODS_DISABLED.0 != 0;
        let active = !disabled
            && (matches!((id, self.list().zoom()), (DETAILS, 0) | (TILES, 1..))
                || layout && id + 1 - panes::ONE == self.pane_count());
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
            let mut around = base;
            if state & ODS_FOCUS.0 != 0 && state & ODS_NOFOCUSRECT.0 == 0 {
                theme::shape(dc, &area, self.px(6), theme::ACCENT, base);
                around = theme::ACCENT;
                inner = theme::inset(area, self.px(2), self.px(2));
            }
            if !caption {
                theme::shape(dc, &inner, self.px(6), bg, around);
            }
            let font = if caption {
                self.fonts.small_icon
            } else {
                self.fonts.icon
            };
            if layout {
                self.draw_panes(dc, &area, id + 1 - panes::ONE, fg, bg);
            } else {
                theme::label(dc, icon, &area, font, fg, DT_CENTER);
            }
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
        let path = self.list().path();
        unsafe {
            let _ = SetWindowTextW(self.edit, &HSTRING::from(&path));
            // The page of recent places has one look, as in Windows.
            for id in [DETAILS, TILES] {
                if let Ok(button) = GetDlgItem(Some(self.hwnd), id as i32) {
                    let _ = EnableWindow(button, path != RECENT);
                }
            }
            for id in INSIDE.into_iter().chain(PROGRAMS).chain([CREATE]) {
                if let Ok(button) = GetDlgItem(Some(self.hwnd), id as i32) {
                    let enabled = id == SEARCH || std::path::Path::new(&path).is_absolute();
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
        self.repaint_address();
        self.sidebar.mark(&path);
    }
    fn focus_list(&self) {
        focus(self.list().hwnd);
    }
    // The buttons that show how the active list looks.
    fn repaint_views(&self) {
        for id in [DETAILS, TILES].into_iter().chain(panes::ONE..=panes::FOUR) {
            unsafe {
                let _ = InvalidateRect(Some(self.button(id)), None, false);
            }
        }
    }
    fn navigated(&self, list: &list::List) {
        self.tab_moved(list);
        if list.hwnd != self.list().hwnd {
            return;
        }
        self.show_filter(false);
        self.recorder.later(&self.list().path());
        self.hide_preview();
        self.address();
        self.repaint_views();
        // The first time takes Windows long, so the start does it at the end.
        if unsafe { IsWindowVisible(self.hwnd) }.as_bool() {
            self.focus_list();
        }
    }
    fn finished(&self, done: jobs::Done) {
        if let Some(record) = done.record {
            self.jobs.remember(record);
        }
        let transfer = {
            let mut all = self.transfers.borrow_mut();
            let found = all.iter().position(|t| t.ticket == done.ticket);
            found.map(|i| all.remove(i))
        };
        if let Some(transfer) = transfer {
            transfer.end(&done.result);
        }
        unsafe {
            // Cut files were moved, so they cannot be pasted again.
            if done.ticket != 0
                && done.result.is_ok()
                && done.ticket == GetClipboardSequenceNumber() as usize
            {
                let _ = OleSetClipboard(None);
                self.mark_cut(&[]);
            }
        }
        self.sidebar.renew();
        for list in self.lists() {
            let folder = list.path();
            let inside = |path: &&String| {
                let parent = std::path::Path::new(path).parent();
                parent == Some(std::path::Path::new(&folder))
            };
            let shown = done.show.iter().filter(inside);
            let shown: Vec<_> = shown.map(|path| places::label(path).to_string()).collect();
            if shown.is_empty() {
                list.refresh();
            } else {
                list.want(shown, false);
            }
        }
        if let Err(e) = done.result {
            menu::report(self.hwnd, e);
        }
        if self.closing.get() && !self.jobs.busy() {
            unsafe {
                let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
    }
    fn mark_cut(&self, paths: &[String]) {
        for list in self.lists() {
            list.mark_cut(paths.to_vec());
        }
    }
    // Background work of a list has something to show.
    fn loaded(&self, list: &list::List) {
        while let Some(event) = list.loaded() {
            match event {
                Some(list::Event::Opened) => self.navigated(list),
                Some(list::Event::Failed(path, error)) => {
                    // Only a folder that was just asked for deserves a message.
                    if list.path().is_empty() && path != RECENT && std::env::args().len() == 1 {
                        list.open(RECENT);
                    } else if list.hwnd == self.list().hwnd {
                        self.failed(&path, error);
                    } else if list.path().is_empty() && path != RECENT {
                        list.open(RECENT);
                    }
                    self.tab_failed(list);
                }
                None => {}
            }
        }
        self.refresh_filter();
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
        match id {
            PIN => {
                let path = self.list().path();
                if std::path::Path::new(&path).is_absolute() {
                    self.pin(&path);
                }
            }
            BACK => self.list().travel(How::Back),
            filter::BUTTON => self.show_filter(true),
            NEXT => self.list().travel(How::Next),
            SEARCH => toolbox::launch("search", &self.list().path(), &[]),
            CONSOLE => self.console(),
            AGENTS => self.show_agents(AGENTS),
            UP => self.list().up(),
            CREATE => {
                self.focus_list();
                menu::run(self, menu::CREATE);
            }
            jump::BUTTON => self.show_jump(),
            COPY => {
                self.address();
                self.type_address();
                unsafe {
                    SendMessageW(self.edit, WM_COPY, None, None);
                    self.copied.set(true);
                    SetTimer(Some(self.hwnd), COPIED_TIMER, 1500, None);
                    let _ = InvalidateRect(Some(self.button(COPY)), None, false);
                }
            }
            DETAILS | TILES => {
                self.zoom_list(&self.list(), if id == DETAILS { 0 } else { zoom::tiles() });
                self.focus_list();
            }
            panes::ONE..=panes::FOUR => self.pane_button(id),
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
        if ctrl && key == VK_F && key_down(VK_SHIFT) {
            toolbox::launch("search", &self.list().path(), &[]);
            return true;
        }
        let fields = [self.edit, self.filter.edit, self.jump.field()];
        if key == VK_BACK && ctrl && !msg.hwnd.is_invalid() && fields.contains(&msg.hwnd) {
            erase_word(msg.hwnd);
            return true;
        }
        if self.list().editing()
            && msg.hwnd == self.list().hwnd
            && let Some(used) =
                (self.list()).edit_key(key, ctrl, key_down(VK_MENU), key_down(VK_SHIFT))
        {
            return used;
        }
        if let Some(used) = self.preview_key(msg.hwnd, key, ctrl) {
            return used;
        }
        if let Some(used) = self.filter_key(msg.hwnd, key, ctrl) {
            return used;
        }
        let alt = key_down(VK_MENU);
        if let Some(used) = self.chooser_key(msg.hwnd, key) {
            return used;
        }
        if let Some(used) = self.jump_key(msg.hwnd, key, ctrl) {
            return used;
        }
        let tree = self.sidebar.hwnd;
        if let Some(used) = self.tab_key(key, ctrl, alt) {
            return used;
        }
        if matches!(key, VK_BROWSER_BACK | VK_BROWSER_FORWARD) {
            let _ = self.action(if key == VK_BROWSER_BACK { BACK } else { NEXT });
        } else if ctrl && !alt && key == VK_N && !key_down(VK_SHIFT) {
            self.new_window();
        } else if ctrl && key == VK_L || alt && key == VK_D || key == VK_F4 && !alt && !ctrl {
            self.type_address();
        } else if msg.hwnd == self.edit && !alt {
            match key {
                VK_RETURN => {
                    let path = text(self.edit);
                    if matches!(path.as_str(), toolbox::SHELF | toolbox::BIG) {
                        toolbox::launch(&path, &self.list().path(), &[]);
                    } else if path == self.list().path() {
                        self.address();
                        self.focus_list();
                    } else {
                        self.list().open(&disk::expand(&path));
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
        } else if key == VK_TAB && !alt {
            self.next_part(msg.hwnd == tree, key_down(VK_SHIFT));
        } else if key == VK_F6 {
            self.sidebar.take_focus();
        } else if msg.hwnd == tree {
            match key {
                VK_RETURN if !alt => self.open_selected(),
                VK_BACK => {
                    let _ = self.action(UP);
                }
                VK_F5 => self.reload(),
                // The tree stands on the folder that the list shows.
                VK_V | VK_Z | VK_N
                    if ctrl && self.sidebar.selected().as_ref() == Some(&self.list().path()) =>
                {
                    self.focus_list();
                    return menu::shortcut(self, key, ctrl, key_down(VK_SHIFT), alt);
                }
                _ => return false,
            }
        } else if msg.hwnd == self.list().hwnd {
            match key {
                VK_BACK => {
                    let _ = self.action(UP);
                }
                VK_F5 => self.reload(),
                _ => return menu::shortcut(self, key, ctrl, key_down(VK_SHIFT), alt),
            }
        } else {
            return false;
        }
        true
    }
    fn reload(&self) {
        let path = self.list().path();
        sizes::forget(&path);
        self.sidebar.refresh(&path);
        self.list().refresh();
    }
    fn new_window(&self) {
        looks::save();
        let path = self.list().path();
        let Ok(program) = std::env::current_exe() else {
            return;
        };
        let mut command = std::process::Command::new(program);
        if std::path::Path::new(&path).is_absolute() {
            command.arg(path);
        }
        if let Err(e) = command.spawn() {
            menu::report(self.hwnd, Error::new(E_FAIL, e.to_string()));
        }
    }
    fn open_selected(&self) {
        if let Some(path) = self.sidebar.selected() {
            if matches!(path.as_str(), toolbox::SHELF | toolbox::BIG) {
                toolbox::launch(&path, &self.list().path(), &[]);
            } else if path == self.list().path() {
                self.focus_list();
            } else {
                self.list().open(&path);
            }
        }
    }
    // Opens what is selected in the list. Programs start on their own thread,
    // so a slow one never freezes the window.
    fn pin(&self, path: &str) {
        match places::toggle(path) {
            Ok(paths) => {
                self.sidebar.update_favorites(paths);
                self.address();
                self.focus_list();
            }
            Err(e) => unsafe {
                MessageBoxW(
                    Some(self.hwnd),
                    &HSTRING::from(disk::plain(&e)),
                    w!("Nie zapisano ulubionych"),
                    MB_ICONWARNING,
                );
            },
        }
    }
    // Folders in tabs behind this one, in their order.
    fn open_behind(&self, paths: &[&String]) {
        for path in paths.iter().rev() {
            self.open_tab(path, false);
        }
    }
    fn agrees(&self, count: usize) -> bool {
        let question = format!("Otworzyć wszystkie zaznaczone elementy ({count})?");
        let answer = unsafe {
            MessageBoxW(
                Some(self.hwnd),
                &HSTRING::from(question),
                w!("Pliki"),
                MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
            )
        };
        answer == IDYES
    }
    fn open_files(&self) {
        let chosen = self.list().selected();
        if let [(path, true)] = &chosen[..] {
            self.list().open(path);
            return;
        }
        if chosen.len() > MANY && !self.agrees(chosen.len()) {
            return;
        }
        let folders = chosen.iter().filter(|(_, folder)| *folder);
        self.open_behind(&folders.map(|(path, _)| path).collect::<Vec<_>>());
        for (path, _) in chosen.into_iter().filter(|(_, folder)| !folder) {
            self.recorder.later(&path);
            let window = self.hwnd.0 as usize;
            std::thread::spawn(move || {
                let _com = shell::Com::new();
                let window = HWND(window as *mut _);
                if path.to_lowercase().ends_with(".lnk")
                    && let Some(target) = places::target(std::path::Path::new(&path))
                    && std::path::Path::new(&target).is_dir()
                {
                    send_path(window, target);
                    return;
                }
                let parent = std::path::Path::new(&path).parent().unwrap();
                launch(window, &path, "", &parent.to_string_lossy());
            });
        }
    }
    fn console(&self) {
        let dir = self.list().path();
        if !std::path::Path::new(&dir).is_absolute() {
            return;
        }
        let window = self.hwnd.0 as usize;
        std::thread::spawn(move || {
            let _com = shell::Com::new();
            // The full path, so that no file in the folder can take its place.
            let system = places::known(&FOLDERID_System).unwrap_or_default();
            let program = format!(r"{system}\WindowsPowerShell\v1.0\powershell.exe");
            launch(HWND(window as *mut _), &program, "", &dir);
        });
        self.focus_list();
    }
    fn failed(&self, path: &str, error: std::io::Error) {
        // What was typed stays, ready to be corrected.
        let typed = unsafe { GetFocus() } == self.edit;
        if !typed {
            self.address();
        }
        unsafe {
            MessageBoxW(
                Some(self.hwnd),
                &HSTRING::from(format!(
                    "Nie udało się otworzyć folderu:\n{path}\n\n{}",
                    disk::plain(&error)
                )),
                w!("Pliki"),
                MB_OK | MB_ICONWARNING,
            );
        }
        if self.list().path().is_empty() {
            self.list().open(PC);
        }
    }
}

fn send_path(window: HWND, path: String) {
    let path = Box::into_raw(Box::new(path));
    unsafe {
        if PostMessageW(Some(window), OPEN_PATH, WPARAM(0), LPARAM(path as isize)).is_err() {
            std::mem::drop(Box::from_raw(path));
        }
    }
}

fn launch(window: HWND, file: &str, args: &str, dir: &str) {
    let [file, args, dir] = [file, args, dir].map(HSTRING::from);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        // Windows reports a failure in its own message.
        fMask: SEE_MASK_NOASYNC,
        hwnd: window,
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        lpDirectory: PCWSTR(dir.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe {
        let _ = ShellExecuteExW(&mut info);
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
            WM_TIMER if wp.0 == awake::TIMER => {
                awake::tick(hwnd);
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
            WM_ENDSESSION if wp.0 != 0 => {
                if let Some(app) = app() {
                    places::closed(&app.list().path());
                    app.save_tabs();
                    place::save(hwnd);
                }
            }
            WM_CLOSE => {
                if let Some(app) = app() {
                    places::closed(&app.list().path());
                    app.save_tabs();
                    place::save(hwnd);
                }
                // Finish copying first. Its progress window stays visible.
                if let Some(app) = app()
                    && app.jobs.busy()
                {
                    app.closing.set(true);
                    let _ = ShowWindow(hwnd, SW_HIDE);
                    return LRESULT(0);
                }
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
        if let Some(result) = menu::message(msg, wp, lp) {
            return result;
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
                OPEN_PATH => app.list().open(&Box::from_raw(lp.0 as *mut String)),
                OPEN_FILES => app.open_files(),
                preview::FOLLOW => app.follow_preview(),
                WM_COMMAND if wp.0 == (EN_CHANGE as usize) << 16 | filter::FIELD => {
                    app.filter_changed();
                }
                sizes::COUNTED => {
                    sizes::counted(&app, *Box::from_raw(lp.0 as *mut sizes::Report));
                }
                jobs::DONE => {
                    let done = *Box::from_raw(lp.0 as *mut jobs::Done);
                    app.jobs.finished();
                    app.finished(done);
                }
                list::RENAMED => {
                    let (path, name) = *Box::from_raw(lp.0 as *mut (String, String));
                    match menu::rename(hwnd, &path, &name) {
                        Ok(()) => {
                            app.sidebar.renew();
                            let lists = app.lists();
                            let shown = lists.iter().filter(|list| list.renamed(&path, &name));
                            let shown: Vec<_> = shown.collect();
                            let new = std::path::Path::new(&path).with_file_name(&name);
                            let new = new.to_string_lossy().into_owned();
                            app.jobs.remember(jobs::Record {
                                label: "zmianę nazwy",
                                steps: vec![jobs::Step::Moved { old: path, new }],
                                lost: None,
                            });
                            for list in shown {
                                // Another name is being typed, so stay with it.
                                if list.editing() {
                                    list.changed();
                                    continue;
                                }
                                list.want(vec![name.clone()], false);
                            }
                        }
                        Err(e) => menu::report(hwnd, e),
                    }
                }
                // A drive was connected or removed.
                WM_DEVICECHANGE => {
                    app.sidebar.update_drives();
                    for list in app.lists().iter().filter(|list| list.path() == PC) {
                        list.changed();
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
                WM_LBUTTONDBLCLK
                    if app.reset_border(POINT {
                        x: lp.0 as i16 as i32,
                        y: (lp.0 >> 16) as i16 as i32,
                    }) => {}
                WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                    let point = POINT {
                        x: lp.0 as i16 as i32,
                        y: (lp.0 >> 16) as i16 as i32,
                    };
                    if PtInRect(&app.areas().address, point).as_bool() {
                        app.press_address(point);
                    } else {
                        app.press_panes(point);
                    }
                }
                WM_MOUSEMOVE => {
                    let point = POINT {
                        x: lp.0 as i16 as i32,
                        y: (lp.0 >> 16) as i16 as i32,
                    };
                    app.drag_border(point);
                    app.point_crumb(Some(point));
                }
                WM_MOUSELEAVE => app.point_crumb(None),
                WM_LBUTTONUP | WM_CAPTURECHANGED => {
                    app.release_border();
                    if msg == WM_LBUTTONUP {
                        app.release_address(POINT {
                            x: lp.0 as i16 as i32,
                            y: (lp.0 >> 16) as i16 as i32,
                        });
                    }
                }
                WM_MBUTTONUP => app.open_crumb(
                    POINT {
                        x: lp.0 as i16 as i32,
                        y: (lp.0 >> 16) as i16 as i32,
                    },
                    true,
                ),
                // Coming back from another program or a message, Windows gives
                // the keyboard to the window, where it does nothing.
                WM_ACTIVATE => {
                    if wp.0 as u32 & 0xffff == WA_INACTIVE {
                        app.away.set(GetFocus());
                    }
                    return DefWindowProcW(hwnd, msg, wp, lp);
                }
                WM_SETFOCUS => {
                    // A part of the window that has just been hidden gives the
                    // keyboard to the list.
                    let before = HWND(wp.0 as *mut _);
                    let own = IsChild(hwnd, before).as_bool();
                    let last = if own { before } else { app.away.get() };
                    if IsChild(hwnd, last).as_bool() && IsWindowVisible(last).as_bool() {
                        focus(last);
                    } else {
                        app.focus_list();
                    }
                }
                ADDRESS_LEFT => app.left_address(),
                WM_SETCURSOR if wp.0 == hwnd.0 as usize && lp.0 as u32 & 0xffff == HTCLIENT => {
                    let typing = || app.over_free_address().then_some(IDC_IBEAM);
                    let Some(cursor) = app.border_cursor().or_else(typing) else {
                        return DefWindowProcW(hwnd, msg, wp, lp);
                    };
                    SetCursor(LoadCursorW(None, cursor).ok());
                    return LRESULT(1);
                }
                WM_COMMAND if matches!((wp.0 >> 16) as u32, EN_SETFOCUS | EN_KILLFOCUS) => {
                    app.repaint_address();
                    if lp.0 == app.edit.0 as isize && (wp.0 >> 16) as u32 == EN_KILLFOCUS {
                        let _ = PostMessageW(Some(hwnd), ADDRESS_LEFT, WPARAM(0), LPARAM(0));
                    }
                }
                WM_DRAWITEM if (BACK..=panes::FOUR).contains(&wp.0) => {
                    app.draw(&*(lp.0 as *const DRAWITEMSTRUCT));
                    return LRESULT(1);
                }
                WM_COMMAND if wp.0 >> 16 == 0 && (BACK..=panes::FOUR).contains(&wp.0) => {
                    if let Err(e) = app.action(wp.0) {
                        display_error(hwnd, e);
                    }
                }
                WM_NOTIFY => {
                    let header = &*(lp.0 as *const NMHDR);
                    if let Some(list) = app.list_of(header.hwndFrom) {
                        if header.code == LVN_ITEMACTIVATE {
                            let _ = PostMessageW(Some(hwnd), OPEN_FILES, WPARAM(0), LPARAM(0));
                        }
                        return LRESULT(list.notify(lp, &app.fonts));
                    }
                }
                TREE_OPEN => app.open_selected(),
                // Takes Windows tens of milliseconds, so it waits for the picture.
                STARTED => {
                    app.open_panes();
                    for (hwnd, zone) in [
                        (app.strip(), drop::Zone::Tabs),
                        (app.sidebar.hwnd, drop::Zone::Tree),
                    ] {
                        let _ = drop::Target::register(hwnd, zone);
                    }
                }
                WM_ACTIVATEAPP if wp.0 != 0 => {
                    for list in app.lists().iter().filter(|list| list.path() == RECENT) {
                        list.refresh();
                    }
                }
                _ => return DefWindowProcW(hwnd, msg, wp, lp),
            }
            return LRESULT(0);
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}

#[cfg(test)]
fn create(start: &str) -> Result<HWND> {
    let hwnd = build()?;
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
    }
    unsafe {
        let _ = PostMessageW(Some(hwnd), STARTED, WPARAM(0), LPARAM(0));
    }
    app().unwrap().list().open(start);
    Ok(hwnd)
}
// Makes the whole window without showing it yet.
fn build() -> Result<HWND> {
    unsafe {
        InitCommonControls();
        theme::start();
        disk::load_settings();
        let instance = GetModuleHandleW(None)?.into();
        let wc = WNDCLASSW {
            style: CS_DBLCLKS,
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
        theme::at_once(hwnd);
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
        awake::poke(hwnd);
        Ok(hwnd)
    }
}
// Where the word before this place starts, also inside a path.
fn word_start(text: &[u16], from: usize) -> usize {
    let gap = |i: &usize| {
        let unit = char::from_u32(text[i - 1] as u32);
        unit.is_some_and(|c| !c.is_alphanumeric())
    };
    let end = (1..=from).rev().find(|i| !gap(i)).unwrap_or(0);
    (1..=end).rev().find(gap).unwrap_or(0)
}
#[test]
fn words_end_at_separators() {
    let start = |text: &str| {
        let units: Vec<u16> = text.encode_utf16().collect();
        word_start(&units, units.len())
    };
    assert_eq!(start(r"C:\Zdjęcia\Łąka"), 11);
    assert_eq!(start(r"C:\Zdjęcia\"), 3);
    assert_eq!((start("dwa słowa"), start(""), start("  ")), (4, 0, 0));
}
// The control itself would type a square instead.
fn erase_word(edit: HWND) {
    let units: Vec<u16> = text(edit).encode_utf16().collect();
    let (mut from, mut to) = (0u32, 0u32);
    unsafe {
        let ends = (&mut from as *mut u32, &mut to as *mut u32);
        let (first, last) = (WPARAM(ends.0 as usize), LPARAM(ends.1 as isize));
        SendMessageW(edit, EM_GETSEL, Some(first), Some(last));
        if from == to {
            let start = word_start(&units, (from as usize).min(units.len()));
            let (start, end) = (WPARAM(start), LPARAM(to as isize));
            SendMessageW(edit, EM_SETSEL, Some(start), Some(end));
        }
        let nothing = LPARAM(w!("").as_ptr() as isize);
        SendMessageW(edit, EM_REPLACESEL, Some(WPARAM(1)), Some(nothing));
    }
}
fn dispatch(msg: &MSG) {
    if awake::input(msg.message)
        && let Some(a) = app()
    {
        awake::poke(a.hwnd);
    }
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
    if app().is_some_and(|app| app.zoom_wheel(msg) || app.tab_click(msg)) {
        return;
    }
    if !app().is_some_and(|app| app.keyboard(msg)) {
        unsafe {
            let _ = TranslateMessage(msg);
            DispatchMessageW(msg);
        }
    }
}
// Windows passes a drive as "C:\", where the last quote gets escaped.
fn start_path(argument: Option<String>) -> String {
    let Some(mut path) = argument else {
        let last = places::last_closed();
        return last.unwrap_or_else(|| RECENT.into());
    };
    if path.ends_with('"') {
        path.pop();
        path.push('\\');
    }
    let full = std::path::absolute(&path).unwrap_or_default();
    [&path, full.to_string_lossy().as_ref()]
        .into_iter()
        .find_map(disk::resolve)
        .unwrap_or_else(|| PC.into())
}
#[test]
fn start_path_understands_windows() {
    let start = |text: &str| start_path(Some(text.into()));
    assert_eq!(start("C:\""), "C:\\");
    assert_eq!(start(r"C:\"), "C:\\");
    assert_eq!(start(r"C:\Windows\"), r"C:\Windows");
    assert_eq!(start(PC), PC);
}
fn run() -> Result<()> {
    let start = start_path(std::env::args().nth(1));
    // Windows starts us inside the folder, which would block deleting it.
    if let Some(dir) = std::env::var_os("SystemRoot") {
        let _ = std::env::set_current_dir(dir);
    }
    setup::sweep_later();
    let ready = list::prepare(&start);
    let hwnd = build()?;
    let how = place::restore(hwnd);
    if let Some(app) = app() {
        app.restore_tabs(&start, std::env::args().len() > 1);
        // The first picture already has the files in it.
        app.list().open_ready(&start, ready);
    }
    unsafe {
        let _ = ShowWindow(hwnd, how);
        if let Some(app) = app() {
            // Files first, then the rest of the window, then what is not seen.
            let _ = UpdateWindow(app.list().hwnd);
            let _ = RedrawWindow(Some(hwnd), None, None, RDW_UPDATENOW | RDW_ALLCHILDREN);
            app.focus_list();
        }
        let _ = PostMessageW(Some(hwnd), STARTED, WPARAM(0), LPARAM(0));
    }
    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
        dispatch(&msg);
    }
    Ok(())
}
fn main() -> Result<()> {
    if setup::handled() {
        return Ok(());
    }
    unsafe {
        OleInitialize(None)?;
    }
    let result = run();
    toolbox::finish();
    unsafe {
        OleUninitialize();
    }
    result
}
