#![windows_subsystem = "windows"]

mod menu;
mod places;
mod recent;
mod shell;
mod sidebar;
#[cfg(test)]
mod smoke;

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
    core::{Error, HSTRING, PCWSTR, Result, w},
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
const OPEN_RECENT: u32 = WM_APP + 5;
const BUTTONS: [(&str, i32); 9] = [
    ("←", 34),
    ("→", 34),
    ("↑  Wyżej", 84),
    ("Kopiuj ścieżkę", 119),
    ("Szczegóły", 89),
    ("Miniatury", 88),
    ("−", 32),
    ("+", 32),
    ("☆", 38),
];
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
    font: HFONT,
    tree_font: HFONT,
    dpi: i32,
    sidebar: Sidebar,
    recent: recent::Recent,
    browser: Browser,
    zoom: Cell<i32>,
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
            let make_font = |pixels: i32| {
                CreateFontW(
                    -pixels * dpi / 96,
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
                    w!("Segoe UI"),
                )
            };
            let font = make_font(15);
            let tree_font = make_font(13);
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
                SendMessageW(ctrl, WM_SETFONT, Some(WPARAM(font.0 as usize)), None);
                Ok(ctrl)
            };
            for (i, (label, _)) in BUTTONS.iter().enumerate() {
                child(BACK + i, w!("BUTTON"), label, BS_OWNERDRAW as u32)?;
            }
            let edit = child(110, w!("EDIT"), "", ES_AUTOHSCROLL as u32)?;
            let tree = child(
                111,
                WC_TREEVIEWW,
                "",
                TVS_HASBUTTONS | TVS_LINESATROOT | TVS_SHOWSELALWAYS | TVS_FULLROWSELECT,
            )?;
            SendMessageW(tree, WM_SETFONT, Some(WPARAM(tree_font.0 as usize)), None);
            let sidebar = Sidebar::new(tree, dpi);
            let recent = recent::Recent::new(
                child(
                    112,
                    WC_LISTVIEWW,
                    "Ostatnie",
                    LVS_REPORT | LVS_NOSORTHEADER | LVS_SINGLESEL | LVS_SHOWSELALWAYS,
                )?,
                dpi,
            );
            let browser = Browser::new(hwnd, Self::pane(hwnd, dpi))?;
            Ok(Self {
                hwnd,
                edit,
                font,
                tree_font,
                dpi,
                sidebar,
                recent,
                browser,
                zoom: Cell::new(0),
            })
        }
    }
    fn px(&self, n: i32) -> i32 {
        n * self.dpi / 96
    }
    fn pane(hwnd: HWND, dpi: i32) -> RECT {
        RECT {
            left: 250 * dpi / 96,
            top: 58 * dpi / 96,
            ..client(hwnd)
        }
    }
    fn layout(&self) {
        let pane = Self::pane(self.hwnd, self.dpi);
        unsafe {
            let _ = MoveWindow(
                self.sidebar.hwnd,
                self.px(5),
                pane.top + self.px(8),
                pane.left - self.px(10),
                pane.bottom - pane.top - self.px(8),
                true,
            );
            let _ = self.browser.inner.SetRect(None, pane);
            let _ = MoveWindow(
                self.recent.hwnd,
                pane.left,
                pane.top,
                pane.right - pane.left,
                pane.bottom - pane.top,
                true,
            );
            let mut x = self.px(10);
            for (i, (_, width)) in BUTTONS.iter().enumerate() {
                if BACK + i == COPY {
                    let right = pane.right
                        - self.px(10)
                        - BUTTONS[i..]
                            .iter()
                            .map(|(_, width)| self.px(width + 4))
                            .sum::<i32>();
                    let _ = MoveWindow(
                        self.edit,
                        x + self.px(9),
                        self.px(19),
                        right - x - self.px(18),
                        self.px(22),
                        true,
                    );
                    x = right;
                }
                if let Ok(button) = GetDlgItem(Some(self.hwnd), (BACK + i) as i32) {
                    let _ = MoveWindow(button, x, self.px(12), self.px(*width), self.px(34), true);
                }
                x += self.px(width + 4);
            }
            let _ = InvalidateRect(Some(self.hwnd), None, true);
        }
    }
    fn draw(&self, item: &DRAWITEMSTRUCT) {
        let id = item.CtlID as usize;
        let Some((label, _)) = BUTTONS.get(id.wrapping_sub(BACK)) else {
            return;
        };
        let pinned = id == PIN
            && !self.recent.active.get()
            && self.sidebar.pinned(&self.browser.nav.borrow().path);
        let label = if pinned { "★" } else { *label };
        let active = pinned || matches!((id, self.zoom.get()), (DETAILS, 0) | (TILES, 1..));
        let pressed = item.itemState.0 & ODS_SELECTED.0 != 0;
        let (bg, fg) = if item.itemState.0 & ODS_DISABLED.0 != 0 {
            (0xf9f5f1, 0x94897e)
        } else if pressed {
            (0x805424, 0xffffff)
        } else if active {
            (0xac631b, 0xffffff)
        } else if item.itemState.0 & ODS_HOTLIGHT.0 != 0 {
            (0xf6e6d5, 0x522d0a)
        } else {
            (0xf9f5f1, 0x50371f)
        };
        unsafe {
            let dc = item.hDC;
            let old = SelectObject(dc, self.font.into());
            SetDCBrushColor(dc, COLORREF(bg));
            FillRect(dc, &item.rcItem, HBRUSH(GetStockObject(DC_BRUSH).0));
            SetTextColor(dc, COLORREF(fg));
            SetBkMode(dc, TRANSPARENT);
            let mut rect = item.rcItem;
            DrawTextW(
                dc,
                &mut label.encode_utf16().collect::<Vec<_>>(),
                &mut rect,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
            if item.itemState.0 & ODS_FOCUS.0 != 0 {
                let _ = DrawFocusRect(dc, &rect);
            }
            SelectObject(dc, old);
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
                            "★ Usuń z ulubionych"
                        } else {
                            "☆ Dodaj do ulubionych"
                        };
                        let _ = SetWindowTextW(button, &HSTRING::from(label));
                    }
                    let _ = InvalidateRect(Some(button), None, false);
                }
            }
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
    fn navigated(&self) {
        self.recent.hide();
        places::record(&self.browser.nav.borrow().path);
        self.address();
        if self.zoom.get() > 0 {
            let _ = self.browser.set_size(self.zoom.get());
        } else {
            // Changing columns causes another enumeration. Coalesce rapid folder
            // changes and let the first rows paint before requesting metadata.
            unsafe {
                SetTimer(Some(self.hwnd), 1, 550, None);
            }
        }
        self.focus_list();
        if let Ok(view) = self.browser.view() {
            menu::attach(&view);
            let _ = self.browser.nav.borrow().restore(&view);
        }
    }
    fn action(&self, id: usize) -> Result<()> {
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
                    let _ = self.browser.show_duration();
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

impl Drop for App {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(self.font.into());
            let _ = DeleteObject(self.tree_font.into());
        }
    }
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
                WM_TIMER if wp.0 == 1 => {
                    let _ = KillTimer(Some(hwnd), 1);
                    if app.zoom.get() == 0 && !app.recent.active.get() {
                        let _ = app.browser.show_duration();
                    }
                }
                WM_DRAWITEM if (BACK..=PIN).contains(&wp.0) => {
                    app.draw(&*(lp.0 as *const DRAWITEMSTRUCT));
                    return LRESULT(1);
                }
                WM_COMMAND if wp.0 >> 16 == 0 && (BACK..=PIN).contains(&wp.0) => {
                    if let Err(e) = app.action(wp.0) {
                        display_error(hwnd, e);
                    }
                }
                WM_NOTIFY => {
                    let header = &*(lp.0 as *const NMHDR);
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
        let instance = GetModuleHandleW(None)?.into();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hbrBackground: GetSysColorBrush(COLOR_WINDOW),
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
            w!("Pliki  •  Explorer Rust"),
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
