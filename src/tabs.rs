// Several folders open in one window, shown in its title bar.
use crate::{
    App, app, client,
    disk::RECENT,
    list::{List, View},
    places, theme,
};
use std::cell::{Cell, RefCell};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{Controls::WM_MOUSELEAVE, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::{PCWSTR, w},
};

pub const FILE: &str = "tabs.json";
const CLASS: PCWSTR = w!("ExplorerRust.Tabs");
const WIDEST: i32 = 210;
const PLUS: i32 = 36;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Spot {
    Tab(usize),
    Cross(usize),
    Plus,
    Nothing,
}

// Which one is current, and all of them.
type Saved = (usize, Vec<String>);

#[derive(Default)]
struct Tab {
    view: View,
    // The list of the pane that shows this tab.
    pane: Option<HWND>,
    // Added only to fill a pane.
    extra: bool,
}
impl Tab {
    fn new(view: View) -> Self {
        Self {
            view,
            ..Default::default()
        }
    }
}

pub struct Tabs {
    strip: Cell<HWND>,
    // Those on screen are only as fresh as the last time they were left.
    all: RefCell<Vec<Tab>>,
    closed: RefCell<Vec<View>>,
    // Opened on a folder that another program asked for.
    guest: Cell<bool>,
    hover: Cell<Spot>,
    pressed: Cell<Spot>,
}
impl Default for Tabs {
    fn default() -> Self {
        Self {
            strip: Cell::default(),
            all: RefCell::new(vec![Tab::default()]),
            closed: RefCell::default(),
            guest: Cell::new(true),
            hover: Cell::new(Spot::Nothing),
            pressed: Cell::new(Spot::Nothing),
        }
    }
}

fn name(path: &str) -> String {
    match path.strip_suffix(r":\") {
        Some(letter) => format!("Dysk {letter}:"),
        None => places::label(path).into(),
    }
}
// Folders of many projects are called the same, so those get the parent too.
fn names(paths: &[String]) -> Vec<String> {
    let short: Vec<_> = paths.iter().map(|path| name(path)).collect();
    let same = |i: usize| {
        let mut others = short.iter().zip(paths);
        others.any(|(name, path)| *name == short[i] && !places::same(path, &paths[i]))
    };
    let parent = |path: &str| {
        let parent = std::path::Path::new(path).parent()?.to_str()?;
        Some(name(parent))
    };
    let full = |i: usize| match parent(&paths[i]) {
        Some(parent) if same(i) => format!("{} ({parent})", short[i]),
        _ => short[i].clone(),
    };
    (0..paths.len()).map(full).collect()
}

impl App {
    pub fn tab_paths(&self) -> Vec<String> {
        let all = self.tabs.all.borrow();
        all.iter().map(|tab| tab.view.path.clone()).collect()
    }
    // The tab in a pane, and in the active one.
    pub fn tab_of(&self, pane: HWND) -> Option<usize> {
        let all = self.tabs.all.borrow();
        all.iter().position(|tab| tab.pane == Some(pane))
    }
    pub fn current_tab(&self) -> usize {
        self.tab_of(self.list().hwnd).unwrap_or(0)
    }
    pub fn pane_name(&self, pane: HWND) -> String {
        let mut names = names(&self.tab_paths());
        self.tab_of(pane)
            .map(|tab| names.swap_remove(tab))
            .unwrap_or_default()
    }
    #[cfg(test)]
    pub fn tab_count(&self) -> usize {
        self.tabs.all.borrow().len()
    }
    #[cfg(test)]
    pub fn tab_point(&self, index: usize, cross: bool) -> (HWND, LPARAM) {
        let (tabs, plus) = self.tab_places();
        let area = match tabs.get(index) {
            Some(tab) if cross => self.cross(tab),
            Some(tab) => RECT {
                right: tab.left + self.px(20),
                ..*tab
            },
            None => plus,
        };
        let (x, y) = ((area.left + area.right) / 2, (area.top + area.bottom) / 2);
        (self.tabs.strip.get(), LPARAM((y << 16 | x) as isize))
    }
    pub fn restore_tabs(&self, start: &str, guest: bool) {
        self.tabs.guest.set(guest);
        let saved: Option<Saved> = serde_json::from_slice(&places::load(FILE)).ok();
        let Some((current, mut paths)) = saved.filter(|_| !guest) else {
            return;
        };
        let before = paths.len();
        paths.retain(|path| !path.is_empty());
        let whole = paths.len() == before;
        let known = |path: &String| places::same(path, start);
        let current = if paths.get(current).is_some_and(known) {
            current
        } else if let Some(i) = paths.iter().position(known) {
            i
        } else if start == RECENT && current < paths.len() {
            // The folder of this tab is gone.
            paths[current] = start.into();
            current
        } else {
            paths.push(start.into());
            paths.len() - 1
        };
        self.single_pane();
        let tabs = paths.iter().map(|path| Tab::new(View::new(path)));
        *self.tabs.all.borrow_mut() = tabs.collect();
        self.assign_tab(current, self.list().hwnd);
        if whole {
            self.restore_panes(paths.len(), current);
        }
        self.repaint_tabs();
    }
    pub fn save_tabs(&self) {
        crate::looks::save();
        let paths = self.tab_paths();
        // A folder shown for a moment must not replace the set of projects.
        if self.tabs.guest.get() && paths.len() < 2 {
            return;
        }
        let current = self.current_tab();
        self.save_panes();
        if let Ok(bytes) = serde_json::to_vec(&(current, paths)) {
            let _ = places::save(FILE, &bytes);
        }
    }
    // The list has just opened another folder.
    pub fn tab_moved(&self, list: &List) {
        let Some(index) = self.tab_of(list.hwnd) else {
            return;
        };
        let path = list.path();
        {
            let tab = &mut self.tabs.all.borrow_mut()[index];
            tab.extra &= tab.view.path == path;
            tab.view.path = path;
        }
        self.repaint_tabs();
        if self.pane_count() > 1 {
            self.repaint_panes();
        }
    }
    pub fn tab_failed(&self, list: &List) {
        let Some(index) = self.tab_of(list.hwnd) else {
            return;
        };
        let path = self.tabs.all.borrow()[index].view.path.clone();
        if !path.is_empty() && !places::same(&path, &list.path()) {
            list.open(RECENT);
        }
    }
    fn leave_tab(&self, list: &List) {
        let Some(index) = self.tab_of(list.hwnd) else {
            return;
        };
        let tab = &mut self.tabs.all.borrow_mut()[index];
        // Otherwise this tab is still waiting for its folder.
        if tab.view.path == list.path() {
            tab.view = list.view();
        }
    }
    // Only notes which pane shows the tab.
    pub fn assign_tab(&self, index: usize, pane: HWND) {
        for (i, tab) in self.tabs.all.borrow_mut().iter_mut().enumerate() {
            if i == index {
                tab.pane = Some(pane);
            } else if tab.pane == Some(pane) {
                tab.pane = None;
            }
        }
    }
    pub fn fill_pane(&self, index: usize, list: &List) {
        let view = self.tabs.all.borrow()[index].view.clone();
        list.switch(view);
    }
    fn enter_tab(&self, index: usize, list: &List) {
        self.assign_tab(index, list.hwnd);
        self.repaint_tabs();
        self.fill_pane(index, list);
    }
    // A tab for a new pane: the next one in the background, or a new one with
    // the same folder.
    pub fn spare_tab(&self) -> usize {
        let current = self.current_tab();
        let mut all = self.tabs.all.borrow_mut();
        let count = all.len();
        let mut others = (current + 1..count).chain(0..current);
        if let Some(index) = others.find(|i| all[*i].pane.is_none()) {
            return index;
        }
        let path = all[current].view.path.clone();
        all.push(Tab {
            extra: true,
            ..Tab::new(View::new(&path))
        });
        count
    }
    // The pane of this tab goes away.
    pub fn free_tab(&self, list: &List) {
        self.leave_tab(list);
        let Some(index) = self.tab_of(list.hwnd) else {
            return;
        };
        let mut all = self.tabs.all.borrow_mut();
        all[index].pane = None;
        let path = &all[index].view.path;
        let same = |(i, tab): (usize, &Tab)| i != index && tab.view.path == *path;
        if all[index].extra && all.iter().enumerate().any(same) {
            all.remove(index);
        }
    }
    pub fn show_tab(&self, index: usize) {
        let pane = match self.tabs.all.borrow().get(index) {
            Some(tab) => tab.pane,
            None => return,
        };
        let list = self.list();
        match pane {
            Some(pane) if pane == list.hwnd => {}
            Some(pane) => {
                self.activate(pane);
                self.focus_list();
            }
            None => {
                self.leave_tab(&list);
                self.enter_tab(index, &list);
            }
        }
    }
    pub fn open_tab(&self, path: &str, show: bool) {
        self.add_tab(View::new(path), show);
    }
    fn add_tab(&self, tab: View, show: bool) {
        let list = self.list();
        self.leave_tab(&list);
        let index = self.current_tab() + 1;
        self.tabs.all.borrow_mut().insert(index, Tab::new(tab));
        if show {
            self.enter_tab(index, &list);
        }
        self.repaint_tabs();
    }
    pub fn close_tab(&self, index: usize) {
        if self.tabs.all.borrow().len() < 2 {
            unsafe {
                let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            return;
        }
        let pane = self.tabs.all.borrow()[index].pane;
        let list = pane.and_then(|pane| self.list_of(pane));
        if let Some(list) = &list {
            self.leave_tab(list);
        }
        let tab = self.tabs.all.borrow_mut().remove(index);
        self.tabs.closed.borrow_mut().push(tab.view);
        if let Some(list) = list {
            let next = {
                let all = self.tabs.all.borrow();
                let mut others = (index..all.len()).chain((0..index).rev());
                others.find(|i| all[*i].pane.is_none())
            };
            match next {
                Some(next) => self.enter_tab(next, &list),
                None => self.remove_pane(list.hwnd),
            }
        }
        self.repaint_tabs();
    }
    // Whether the key was used up, or nothing when it is for others.
    pub fn tab_key(&self, key: VIRTUAL_KEY, ctrl: bool, alt: bool) -> Option<bool> {
        if ctrl && alt && matches!(key, VK_1 | VK_2 | VK_3 | VK_4) {
            self.show_panes(key.0 as usize - 0x30);
            return Some(true);
        }
        // Both together are the right Alt, which writes Polish letters.
        if !ctrl || alt {
            return None;
        }
        let shift = crate::key_down(VK_SHIFT);
        let (current, count) = (self.current_tab(), self.tabs.all.borrow().len());
        match key {
            VK_T if shift => {
                let tab = self.tabs.closed.borrow_mut().pop();
                if let Some(tab) = tab {
                    self.add_tab(tab, true);
                }
            }
            VK_T => self.open_tab(RECENT, true),
            VK_W => self.close_tab(current),
            VK_TAB if shift => self.show_tab((current + count - 1) % count),
            VK_TAB => self.show_tab((current + 1) % count),
            VK_9 => self.show_tab(count - 1),
            VIRTUAL_KEY(n @ 0x31..=0x38) if !shift => self.show_tab(n as usize - 0x31),
            _ if shift => return self.zoom_key(key),
            _ => return None,
        }
        Some(true)
    }
    // The middle button opens a folder beside the current one.
    pub fn tab_click(&self, msg: &MSG) -> bool {
        if msg.message != WM_MBUTTONUP {
            return false;
        }
        let point = POINT {
            x: msg.lParam.0 as i16 as i32,
            y: (msg.lParam.0 >> 16) as i16 as i32,
        };
        let path = if let Some(list) = self.list_of(msg.hwnd) {
            list.folder_at(list.hit(point))
        } else if msg.hwnd == self.sidebar.hwnd {
            self.sidebar.folder_at(point)
        } else {
            return false;
        };
        if let Some(path) = path {
            self.open_tab(&path, false);
        }
        true
    }

    // The tab under dragged files. Without a point the mark goes away.
    pub fn tab_under(&self, point: Option<POINT>) -> Option<(usize, String)> {
        let index = match point.map(|point| self.spot(point)) {
            Some(Spot::Tab(i) | Spot::Cross(i)) => i,
            _ => {
                self.point_tab(Spot::Nothing);
                return None;
            }
        };
        self.point_tab(Spot::Tab(index));
        let path = self.tabs.all.borrow()[index].view.path.clone();
        Some((index, path))
    }
    pub fn strip(&self) -> HWND {
        self.tabs.strip.get()
    }

    // The strip on screen
    pub fn place_tabs(&self) {
        let title = self.areas().title;
        let (w, h) = (title.right - title.left, title.bottom - title.top);
        unsafe {
            if self.tabs.strip.get().is_invalid() {
                let Ok(instance) = GetModuleHandleW(None) else {
                    return;
                };
                let class = WNDCLASSW {
                    lpfnWndProc: Some(strip_proc),
                    hInstance: instance.into(),
                    hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                    lpszClassName: CLASS,
                    ..Default::default()
                };
                RegisterClassW(&class);
                let strip = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    CLASS,
                    w!("Karty"),
                    WS_CHILD | WS_VISIBLE,
                    0,
                    0,
                    0,
                    0,
                    Some(self.hwnd),
                    None,
                    Some(instance.into()),
                    None,
                );
                self.tabs.strip.set(strip.unwrap_or_default());
            }
            let _ = MoveWindow(self.tabs.strip.get(), title.left, title.top, w, h, true);
        }
        // The widths of the tabs depend on the whole strip.
        self.repaint_tabs();
    }
    pub fn repaint_tabs(&self) {
        unsafe {
            let _ = InvalidateRect(Some(self.tabs.strip.get()), None, false);
        }
    }
    // Rectangles of the tabs and of the button that adds one.
    fn tab_places(&self) -> (Vec<RECT>, RECT) {
        let all = client(self.tabs.strip.get());
        let count = self.tabs.all.borrow().len() as i32;
        let room = (all.right - self.px(PLUS + 4)).max(0);
        let mut width = self.px(WIDEST).min(room / count);
        if count == 1 {
            // A lonely tab looks like a plain title.
            width = (self.title_width() + self.px(12)).min(room);
        }
        let place = |left, right| RECT {
            left,
            top: self.px(7),
            right,
            bottom: all.bottom - self.px(7),
        };
        let gap = if count > 1 { self.px(4) } else { 0 };
        let tabs = (0..count).map(|i| place(i * width, (i + 1) * width - gap));
        let end = count * width;
        (tabs.collect(), place(end, end + self.px(PLUS)))
    }
    fn title_width(&self) -> i32 {
        let text: Vec<u16> = names(&self.tab_paths())[0].encode_utf16().collect();
        let mut size = SIZE::default();
        unsafe {
            let dc = GetDC(None);
            let old = SelectObject(dc, self.fonts.title.into());
            let _ = GetTextExtentPoint32W(dc, &text, &mut size);
            SelectObject(dc, old);
            ReleaseDC(None, dc);
        }
        size.cx
    }
    fn cross(&self, tab: &RECT) -> RECT {
        let side = self.px(24);
        let top = (tab.top + tab.bottom - side) / 2;
        RECT {
            left: tab.right - side - self.px(5),
            top,
            right: tab.right - self.px(5),
            bottom: top + side,
        }
    }
    fn spot(&self, point: POINT) -> Spot {
        let (tabs, plus) = self.tab_places();
        let inside = |rect: &RECT| unsafe { PtInRect(rect, point) }.as_bool();
        if inside(&plus) {
            return Spot::Plus;
        }
        // A lonely tab is a handle for moving the window.
        match tabs.iter().position(inside) {
            Some(i) if tabs.len() > 1 && inside(&self.cross(&tabs[i])) => Spot::Cross(i),
            Some(i) if tabs.len() > 1 => Spot::Tab(i),
            _ => Spot::Nothing,
        }
    }
    fn paint_tabs(&self) {
        let strip = self.tabs.strip.get();
        let all = client(strip);
        let (tabs, plus) = self.tab_places();
        let names = names(&self.tab_paths());
        let (current, hover) = (self.current_tab(), self.tabs.hover.get());
        let shown: Vec<_> = (self.tabs.all.borrow().iter())
            .map(|tab| tab.pane.is_some())
            .collect();
        let radius = self.px(8);
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let screen = BeginPaint(strip, &mut ps);
            let dc = CreateCompatibleDC(Some(screen));
            let bitmap = CreateCompatibleBitmap(screen, all.right.max(1), all.bottom.max(1));
            let old = SelectObject(dc, bitmap.into());
            theme::fill(dc, &all, theme::FROST);
            for (i, (tab, name)) in tabs.iter().zip(&names).enumerate() {
                if tabs.len() == 1 {
                    let area = RECT { top: 0, ..*tab };
                    let area = RECT {
                        bottom: all.bottom,
                        ..area
                    };
                    theme::label(dc, name, &area, self.fonts.title, theme::INK, DT_LEFT);
                    break;
                }
                let over = matches!(hover, Spot::Tab(n) | Spot::Cross(n) if n == i);
                let back = match (i == current, over) {
                    (true, _) => theme::PAPER,
                    (_, true) => theme::HOVER,
                    _ if shown[i] => theme::HOVER,
                    _ => theme::FROST,
                };
                if back != theme::FROST {
                    theme::shape(dc, tab, radius, back, theme::FROST);
                }
                let cross = self.cross(tab);
                // Narrow tabs keep the place for their names.
                let closing = over || i == current && tab.right - tab.left > self.px(90);
                let text = RECT {
                    left: tab.left + self.px(12),
                    right: if closing {
                        cross.left
                    } else {
                        tab.right - self.px(8)
                    },
                    ..*tab
                };
                let color = if shown[i] { theme::INK } else { theme::MUTED };
                theme::label(dc, name, &text, self.fonts.ui, color, DT_LEFT);
                if closing {
                    if hover == Spot::Cross(i) {
                        theme::shape(dc, &cross, self.px(6), theme::PRESSED, back);
                    }
                    let font = self.fonts.small_icon;
                    theme::label(dc, "\u{e8bb}", &cross, font, theme::MUTED, DT_CENTER);
                }
            }
            if hover == Spot::Plus {
                theme::shape(dc, &plus, radius, theme::HOVER, theme::FROST);
            }
            let font = self.fonts.small_icon;
            theme::label(dc, "\u{e710}", &plus, font, theme::MUTED, DT_CENTER);
            let _ = BitBlt(screen, 0, 0, all.right, all.bottom, Some(dc), 0, 0, SRCCOPY);
            SelectObject(dc, old);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(dc);
            let _ = EndPaint(strip, &ps);
        }
    }
    fn point_tab(&self, spot: Spot) {
        if self.tabs.hover.replace(spot) != spot {
            self.repaint_tabs();
        }
    }
    // A held tab changes places with the one under the mouse.
    fn drag_tab(&self, x: i32) {
        let Spot::Tab(from) = self.tabs.pressed.get() else {
            return;
        };
        let (tabs, _) = self.tab_places();
        let Some(to) = tabs
            .iter()
            .position(|tab| (tab.left..tab.right).contains(&x))
        else {
            return;
        };
        if to != from && from < tabs.len() {
            let tab = self.tabs.all.borrow_mut().remove(from);
            self.tabs.all.borrow_mut().insert(to, tab);
            self.tabs.pressed.set(Spot::Tab(to));
            self.point_tab(Spot::Tab(to));
            self.repaint_tabs();
        }
    }
}

extern "system" fn strip_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        let Some(app) = app() else {
            return DefWindowProcW(hwnd, msg, wp, lp);
        };
        let mut point = POINT {
            x: lp.0 as i16 as i32,
            y: (lp.0 >> 16) as i16 as i32,
        };
        match msg {
            // Empty places belong to the title bar, which moves the window.
            WM_NCHITTEST => {
                let _ = ScreenToClient(hwnd, &mut point);
                let empty = app.spot(point) == Spot::Nothing;
                return LRESULT(if empty {
                    HTTRANSPARENT
                } else {
                    HTCLIENT as i32
                } as isize);
            }
            WM_PAINT => app.paint_tabs(),
            WM_ERASEBKGND => return LRESULT(1),
            WM_MOUSEMOVE => {
                if wp.0 & 1 != 0 {
                    app.drag_tab(point.x);
                    return LRESULT(0);
                }
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut track);
                app.point_tab(app.spot(point));
            }
            WM_MOUSELEAVE => app.point_tab(Spot::Nothing),
            WM_LBUTTONDOWN => {
                let spot = app.spot(point);
                app.tabs.pressed.set(spot);
                SetCapture(hwnd);
                if let Spot::Tab(i) = spot {
                    app.show_tab(i);
                    app.focus_list();
                }
            }
            WM_LBUTTONUP => {
                let pressed = app.tabs.pressed.replace(Spot::Nothing);
                let _ = ReleaseCapture();
                match app.spot(point) {
                    spot if spot != pressed => {}
                    Spot::Cross(i) => app.close_tab(i),
                    Spot::Plus => app.open_tab(RECENT, true),
                    _ => {}
                }
            }
            WM_MBUTTONUP => {
                if let Spot::Tab(i) | Spot::Cross(i) = app.spot(point) {
                    app.close_tab(i);
                }
            }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        LRESULT(0)
    }
}

#[test]
fn same_names_get_parents() {
    let paths = [r"D:\Sklep\src", r"D:\Blog\src", r"C:\", RECENT].map(String::from);
    let found = names(&paths);
    assert_eq!(found[..3], ["src (Sklep)", "src (Blog)", "Dysk C:"]);
    assert_eq!(found[3], RECENT);
}
