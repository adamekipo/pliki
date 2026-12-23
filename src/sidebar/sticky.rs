// Parents of the folders in sight stay at the top of the tree, one click away,
// however far it is scrolled. Known from code editors as sticky scroll.
use super::*;
use crate::{app, client};
use windows::Win32::{System::SystemServices::SS_NOTIFY, UI::Input::KeyboardAndMouse::*};

const MOST: usize = 8;

pub(super) struct Strip {
    pub hwnd: HWND,
    pub rows: RefCell<Vec<isize>>,
    hover: Cell<i32>,
    shift: Cell<i32>,
}

// How many rows to pin, given the parents of the item at each visible place.
// The pinned rows cover the items below them, which changes the answer.
fn settle(parents: impl Fn(usize) -> usize, most: usize) -> usize {
    let mut count = 0;
    while count < most {
        let depth = parents(count);
        if depth < count {
            // The next folder belongs elsewhere, so leave its predecessor.
            return count - 1;
        }
        if depth == count {
            break;
        }
        count += 1;
    }
    count
}

impl Strip {
    pub fn new(tree: HWND) -> Self {
        let hwnd = unsafe {
            let _ = SetWindowSubclass(tree, Some(tree_proc), 1, 0);
            let strip = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("Foldery nadrzędne"),
                WS_CHILD | WS_CLIPSIBLINGS | WINDOW_STYLE(SS_NOTIFY.0),
                0,
                0,
                0,
                0,
                GetParent(tree).ok(),
                Some(HMENU(113 as *mut _)),
                None,
                None,
            )
            .unwrap_or_default();
            let _ = SetWindowSubclass(strip, Some(strip_proc), 1, 0);
            strip
        };
        Self {
            hwnd,
            rows: RefCell::default(),
            hover: Cell::new(-1),
            shift: Cell::new(0),
        }
    }
}

impl Sidebar {
    fn next(&self, which: u32, item: isize) -> isize {
        send(self.hwnd, TVM_GETNEXTITEM, which as usize, item)
    }
    fn height(&self) -> i32 {
        (send(self.hwnd, TVM_GETITEMHEIGHT, 0, 0) as i32).max(1)
    }
    fn chain(&self, item: isize) -> Vec<isize> {
        let mut chain = Vec::new();
        let mut parent = self.next(TVGN_PARENT, item);
        while parent != 0 {
            chain.push(parent);
            parent = self.next(TVGN_PARENT, parent);
        }
        chain.reverse();
        chain
    }
    // The parents to pin, and how many higher ones did not fit.
    fn sticky(&self) -> (Vec<isize>, i32) {
        let fits = (client(self.hwnd).bottom / self.height()).max(0) as usize;
        let most = (fits * 2 / 5).clamp(1, MOST);
        let mut item = self.next(TVGN_FIRSTVISIBLE, 0);
        let mut chains = Vec::new();
        while chains.len() <= most && item != 0 {
            chains.push(self.chain(item));
            item = self.next(TVGN_NEXTVISIBLE, item);
        }
        let depth = |i: usize| chains.get(i).map_or(0, Vec::len);
        let count = settle(depth, most);
        let Some(chain) = chains.get(count) else {
            return (Vec::new(), 0);
        };
        // The nearest parents matter most when not all of them fit.
        let skip = if count == most {
            chain.len().saturating_sub(count)
        } else {
            0
        };
        let rows = chain.iter().skip(skip).take(count).copied().collect();
        (rows, skip as i32)
    }
    // Deep folders would leave the panel on the right side. The whole tree is
    // drawn further to the left by the levels that are not shown.
    pub fn shift(&self) -> i32 {
        self.strip.shift.get()
    }
    pub(super) fn stick(&self) {
        let (rows, skip) = self.sticky();
        let shift = skip * send(self.hwnd, TVM_GETINDENT, 0, 0) as i32;
        if self.strip.shift.replace(shift) != shift {
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
        }
        let area = client(self.hwnd);
        let mut place = RECT {
            bottom: rows.len() as i32 * self.height(),
            ..area
        };
        let strip = self.strip.hwnd;
        unsafe {
            let changed = *self.strip.rows.borrow() != rows;
            if changed {
                *self.strip.rows.borrow_mut() = rows;
                self.strip.hover.set(-1);
            }
            let old = client(strip);
            let shown = IsWindowVisible(strip).as_bool();
            if (old.right, old.bottom) != (place.right, place.bottom) || shown != (place.bottom > 0)
            {
                let parent = GetParent(self.hwnd).ok();
                let points = std::slice::from_raw_parts_mut((&raw mut place).cast(), 2);
                MapWindowPoints(Some(self.hwnd), parent, points);
                let show = if place.bottom > place.top {
                    SWP_SHOWWINDOW
                } else {
                    SWP_HIDEWINDOW
                };
                let _ = SetWindowPos(
                    strip,
                    Some(HWND_TOP),
                    place.left,
                    place.top,
                    place.right - place.left,
                    place.bottom - place.top,
                    SWP_NOACTIVATE | show,
                );
            }
            // The chosen folder may be among the pinned ones, so always redraw.
            let _ = InvalidateRect(Some(strip), None, false);
        }
    }
    // Scrolls back until the pinned rows no longer cover this item.
    pub(super) fn uncover(&self, item: isize) {
        for _ in 0..2 * MOST {
            let covered = self.sticky().0.len();
            let first = self.next(TVGN_FIRSTVISIBLE, 0);
            let mut at = first;
            let mut under = false;
            for _ in 0..covered {
                under |= at == item;
                at = self.next(TVGN_NEXTVISIBLE, at);
            }
            let above = self.next(TVGN_PREVIOUSVISIBLE, first);
            if !under || above == 0 {
                break;
            }
            send(self.hwnd, TVM_SELECTITEM, TVGN_FIRSTVISIBLE as usize, above);
        }
        self.stick();
    }
    fn caret(&self) -> isize {
        self.next(TVGN_CARET, 0)
    }

    fn paint_strip(&self, fonts: &Fonts, dpi: i32) {
        let strip = self.strip.hwnd;
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let screen = BeginPaint(strip, &mut ps);
            let area = client(strip);
            let dc = CreateCompatibleDC(Some(screen));
            let bitmap = CreateCompatibleBitmap(screen, area.right.max(1), area.bottom.max(1));
            let old = SelectObject(dc, bitmap.into());
            theme::fill(dc, &area, theme::FROST);
            let height = self.height();
            for (i, id) in self.strip.rows.borrow().iter().enumerate() {
                let i = i as i32;
                let rc = RECT {
                    top: i * height,
                    bottom: (i + 1) * height,
                    ..area
                };
                let look = Look {
                    left: self.text_left(*id) - self.shift(),
                    hot: self.strip.hover.get() == i,
                    focus: false,
                    arrow: false,
                };
                self.row(dc, rc, *id, look, fonts, dpi);
            }
            let line = RECT {
                top: area.bottom - (dpi / 96).max(1),
                ..area
            };
            theme::fill(dc, &line, theme::PRESSED);
            let (w, h) = (area.right, area.bottom);
            let _ = BitBlt(screen, 0, 0, w, h, Some(dc), 0, 0, SRCCOPY);
            SelectObject(dc, old);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(dc);
            let _ = EndPaint(strip, &ps);
        }
    }
    fn point_strip(&self, row: i32) {
        if self.strip.hover.replace(row) != row {
            unsafe {
                let _ = InvalidateRect(Some(self.strip.hwnd), None, false);
            }
        }
    }
    // The folder to open, or nothing for a heading, which only comes into view.
    fn press_strip(&self, y: i32) -> Option<String> {
        let row = (y / self.height()) as usize;
        let item = *self.strip.rows.borrow().get(row)?;
        let path = self.path_of(item);
        if path.is_none() {
            self.follow.set(false);
            send(self.hwnd, TVM_SELECTITEM, TVGN_FIRSTVISIBLE as usize, item);
            self.stick();
        }
        path
    }
    #[cfg(test)]
    pub fn sticky_paths(&self) -> Vec<Option<String>> {
        let rows = self.strip.rows.borrow();
        rows.iter().map(|id| self.path_of(*id)).collect()
    }
    #[cfg(test)]
    pub fn strip(&self) -> HWND {
        self.strip.hwnd
    }
    #[cfg(test)]
    pub fn caret_row(&self) -> Option<i32> {
        let mut item = self.next(TVGN_FIRSTVISIBLE, 0);
        for row in 0..100 {
            if item == self.caret() {
                return Some(row);
            }
            item = self.next(TVGN_NEXTVISIBLE, item);
        }
        None
    }
}

extern "system" fn tree_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    unsafe {
        // The control knows nothing about the shifted picture.
        let mut lp = lp;
        if (WM_MOUSEFIRST..=WM_MOUSELAST).contains(&msg)
            && msg != WM_MOUSEWHEEL
            && let Some(app) = app()
        {
            let x = lp.0 as i16 as i32 + app.sidebar.shift();
            lp.0 = lp.0 & !0xffff | x as u16 as isize;
        }
        match msg {
            WM_NCDESTROY => {
                let _ = RemoveWindowSubclass(hwnd, Some(tree_proc), id);
            }
            // Most changes of the picture end here, whatever caused them.
            WM_PAINT => {
                if let Some(app) = app() {
                    app.sidebar.stick();
                }
            }
            WM_KEYDOWN => {
                let result = DefSubclassProc(hwnd, msg, wp, lp);
                if let Some(app) = app() {
                    app.sidebar.uncover(app.sidebar.caret());
                }
                return result;
            }
            // Nothing gets painted when only the part under the pinned rows
            // has changed.
            WM_VSCROLL | WM_MOUSEWHEEL | WM_LBUTTONDOWN => {
                if let Some(app) = app() {
                    app.sidebar.follow.set(false);
                }
                let result = DefSubclassProc(hwnd, msg, wp, lp);
                if let Some(app) = app() {
                    app.sidebar.stick();
                }
                return result;
            }
            _ => {}
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }
}

extern "system" fn strip_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    unsafe {
        if msg == WM_NCDESTROY {
            let _ = RemoveWindowSubclass(hwnd, Some(strip_proc), id);
        }
        let Some(app) = app() else {
            return DefSubclassProc(hwnd, msg, wp, lp);
        };
        let bar = &app.sidebar;
        let y = (lp.0 >> 16) as i16 as i32;
        match msg {
            WM_PAINT => bar.paint_strip(&app.fonts, app.dpi),
            WM_ERASEBKGND => return LRESULT(1),
            WM_MOUSEMOVE => {
                if bar.strip.hover.get() < 0 {
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut track);
                }
                bar.point_strip(y / bar.height());
            }
            WM_MOUSELEAVE => bar.point_strip(-1),
            WM_MOUSEWHEEL => return SendMessageW(bar.hwnd, msg, Some(wp), Some(lp)),
            WM_LBUTTONDOWN => {
                if let Some(path) = bar.press_strip(y) {
                    if path == app.list.path() {
                        bar.mark(&path);
                        app.focus_list();
                    } else {
                        app.list.open(&path);
                    }
                }
            }
            WM_LBUTTONUP | WM_LBUTTONDBLCLK => {}
            _ => return DefSubclassProc(hwnd, msg, wp, lp),
        }
        LRESULT(0)
    }
}

#[test]
fn pinned_rows_follow_the_folder_below_them() {
    let count = |depths: &[usize], most| settle(|i| *depths.get(i).unwrap_or(&0), most);
    assert_eq!(count(&[0, 1, 1], 5), 0);
    // Deep inside: as many rows as parents.
    assert_eq!(count(&[4, 4, 4, 4, 4, 4], 9), 4);
    // The covered items may be parents themselves.
    assert_eq!(count(&[1, 2, 3, 4, 4, 4], 9), 4);
    // Too deep for the window.
    assert_eq!(count(&[8; 9], 3), 3);
    // The end of a branch, followed by a folder of a higher level.
    assert_eq!(count(&[3, 3, 1, 1], 9), 1);
    assert_eq!(count(&[], 9), 0);
}
