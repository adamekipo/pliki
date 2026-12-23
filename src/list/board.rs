// The page of recent places, arranged like Quick access in Windows: folders as
// tiles, files as rows, both under headings that fold. The control still keeps
// the items and their selection, so menus, dragging and shortcuts stay the
// same. Only its painting, scrolling and mouse are replaced here.
use super::*;
use windows::Win32::System::SystemServices::{MK_CONTROL, MK_LBUTTON, MK_SHIFT};

const MARGIN: i32 = 10;
const HEADING: i32 = 34;
const TILE: i32 = 68;
const TILE_WIDTH: i32 = 220;
const GAP: i32 = 12;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Spot {
    Nothing,
    Heading(usize),
    Item(i32),
}

// The rectangle drawn with the mouse, counted from the top of the page. It
// starts to work once the pointer has moved far enough.
#[derive(Clone, Copy)]
pub(super) struct Frame {
    from: POINT,
    // Relative to the window, to follow scrolling.
    now: POINT,
    active: bool,
}
pub const FRAME_TIMER: usize = 0x4652;

// Positions of everything, counted from the top of the page.
pub(super) struct Plan {
    counts: [usize; 2],
    closed: [bool; 2],
    width: i32,
    dpi: i32,
}
impl Plan {
    fn px(&self, n: i32) -> i32 {
        n * self.dpi / 96
    }
    fn columns(&self) -> usize {
        let room = self.width - 2 * self.px(MARGIN);
        (room / self.px(TILE_WIDTH)).max(1) as usize
    }
    fn body(&self, group: usize) -> i32 {
        if self.closed[group] {
            0
        } else if group == 0 {
            self.counts[0].div_ceil(self.columns()) as i32 * self.px(TILE)
        } else {
            self.counts[1] as i32 * self.px(ROW)
        }
    }
    fn block(&self, group: usize) -> i32 {
        if self.counts[group] == 0 {
            0
        } else {
            self.px(HEADING) + self.body(group) + self.px(GAP)
        }
    }
    fn height(&self) -> i32 {
        self.px(MARGIN) + self.block(0) + self.block(1)
    }
    fn heading(&self, group: usize) -> Option<RECT> {
        let top = self.px(MARGIN) + if group == 1 { self.block(0) } else { 0 };
        (self.counts[group] > 0).then(|| RECT {
            left: self.px(MARGIN),
            top,
            right: self.width - self.px(MARGIN),
            bottom: top + self.px(HEADING),
        })
    }
    fn group(&self, index: usize) -> usize {
        (index >= self.counts[0]) as usize
    }
    fn item(&self, index: usize) -> Option<RECT> {
        let group = self.group(index);
        if self.closed[group] || index >= self.counts[0] + self.counts[1] {
            return None;
        }
        let area = self.heading(group)?;
        if group == 1 {
            let top = area.bottom + (index - self.counts[0]) as i32 * self.px(ROW);
            let bottom = top + self.px(ROW);
            return Some(RECT {
                top,
                bottom,
                ..area
            });
        }
        let columns = self.columns();
        let width = ((area.right - area.left) / columns as i32).min(self.px(TILE_WIDTH + 90));
        let left = area.left + (index % columns) as i32 * width;
        let top = area.bottom + (index / columns) as i32 * self.px(TILE);
        Some(RECT {
            left,
            top,
            right: left + width,
            bottom: top + self.px(TILE),
        })
    }
    fn visible(&self) -> impl Iterator<Item = (usize, RECT)> {
        (0..self.counts[0] + self.counts[1]).filter_map(|i| Some((i, self.item(i)?)))
    }
    fn spot(&self, x: i32, y: i32) -> Spot {
        let inside = |r: &RECT| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
        for group in 0..2 {
            if self.heading(group).as_ref().is_some_and(inside) {
                return Spot::Heading(group);
            }
        }
        let found = self.visible().find(|(_, rect)| inside(rect));
        found.map_or(Spot::Nothing, |(i, _)| Spot::Item(i as i32))
    }
    fn touched(&self, frame: &RECT) -> impl Iterator<Item = i32> {
        let meets = |r: &RECT| {
            r.left < frame.right
                && r.right > frame.left
                && r.top < frame.bottom
                && r.bottom > frame.top
        };
        let found = self.visible().filter(move |(_, rect)| meets(rect));
        found.map(|(i, _)| i as i32)
    }
    // The nearest item above or below, also across the headings.
    fn beside(&self, from: usize, down: bool) -> Option<usize> {
        let old = self.item(from)?;
        let side = |r: &RECT| (r.left - old.left).abs();
        let further = self.visible().filter(|(_, r)| {
            if down {
                r.top > old.top
            } else {
                r.top < old.top
            }
        });
        let near = further.min_by_key(|(_, r)| ((r.top - old.top).abs(), side(r)));
        near.map(|(i, _)| i)
    }
}

impl List {
    pub(super) fn plan(&self) -> Plan {
        let files = self.files.borrow();
        let folders = files.iter().take_while(|f| f.folder).count();
        Plan {
            counts: [folders, files.len() - folders],
            closed: self.closed.get(),
            width: client(self.hwnd).right,
            dpi: self.dpi,
        }
    }
    // Called while the control is empty, on the way to or from this page.
    pub(super) fn set_board(&self, on: bool) {
        if self.board.replace(on) == on {
            return;
        }
        self.offset.set(0);
        self.press.set(None);
        if on {
            send(self.hwnd, LVM_SETVIEW, LV_VIEW_ICON as usize, 0);
            return;
        }
        self.scrollbar(0, 0);
        let view = if self.zoom.get() > 0 {
            LV_VIEW_ICON
        } else {
            LV_VIEW_DETAILS
        };
        send(self.hwnd, LVM_SETVIEW, view as usize, 0);
        // The control has not been told about new sizes in the meantime.
        let area = client(self.hwnd);
        let size = (area.bottom << 16 | area.right & 0xffff) as isize;
        send(self.hwnd, WM_SIZE, 0, size);
    }
    fn scrollbar(&self, height: i32, page: i32) {
        let info = SCROLLINFO {
            cbSize: size_of::<SCROLLINFO>() as u32,
            fMask: SIF_RANGE | SIF_PAGE | SIF_POS,
            nMax: (height - 1).max(0),
            nPage: page as u32,
            nPos: self.offset.get(),
            ..Default::default()
        };
        unsafe {
            SetScrollInfo(self.hwnd, SB_VERT, &info, true);
        }
    }
    pub(super) fn board_top(&self) -> i32 {
        self.offset.get()
    }
    pub(super) fn scroll_to(&self, top: i32) {
        let (height, page) = (self.plan().height(), client(self.hwnd).bottom);
        self.offset.set(top.clamp(0, (height - page).max(0)));
        self.scrollbar(height, page);
        self.repaint();
    }
    #[cfg(test)]
    pub fn board_state(&self) -> (i32, i32, i32) {
        let height = self.plan().height();
        (self.offset.get(), height, client(self.hwnd).bottom)
    }
    #[cfg(test)]
    pub fn board_heading(&self, group: usize) -> Option<RECT> {
        self.plan().heading(group)
    }
    pub fn board_rect(&self, index: i32) -> RECT {
        let mut rect = self.plan().item(index as usize).unwrap_or_default();
        rect.top -= self.offset.get();
        rect.bottom -= self.offset.get();
        rect
    }
    pub(super) fn spot(&self, point: POINT) -> Spot {
        self.plan().spot(point.x, point.y + self.offset.get())
    }
    fn reveal(&self, index: i32) {
        let plan = self.plan();
        let Some(rect) = plan.item(index as usize) else {
            return;
        };
        let (top, page) = (self.offset.get(), client(self.hwnd).bottom);
        // The first row comes with its heading.
        let first = plan
            .heading(plan.group(index as usize))
            .filter(|heading| heading.bottom == rect.top)
            .map_or(rect.top, |heading| heading.top - self.px(MARGIN));
        if first < top {
            self.scroll_to(first);
        } else if rect.bottom > top + page {
            self.scroll_to(rect.bottom - page + self.px(4));
        }
    }
    pub(super) fn select_shown(&self) {
        for (i, _) in self.plan().visible() {
            self.state(i as i32, LVIS_SELECTED.0, LVIS_SELECTED.0);
        }
    }
    fn choose_to(&self, index: i32) {
        let from = send(self.hwnd, LVM_GETSELECTIONMARK, 0, 0) as i32;
        let from = if from < 0 { index } else { from };
        self.state(-1, LVIS_SELECTED.0 | LVIS_FOCUSED.0, 0);
        for (i, _) in self.plan().visible() {
            if (from.min(index)..=from.max(index)).contains(&(i as i32)) {
                self.state(i as i32, LVIS_SELECTED.0, LVIS_SELECTED.0);
            }
        }
        self.state(index, LVIS_FOCUSED.0, LVIS_FOCUSED.0);
        send(self.hwnd, LVM_ENSUREVISIBLE, index as usize, 0);
    }
    fn chosen(&self, index: i32) -> bool {
        send(
            self.hwnd,
            LVM_GETITEMSTATE,
            index as usize,
            LVIS_SELECTED.0 as isize,
        ) != 0
    }
    fn fold(&self, group: usize) {
        let mut closed = self.closed.get();
        closed[group] = !closed[group];
        self.closed.set(closed);
        // Nothing out of sight may stay selected.
        let plan = self.plan();
        for i in 0..self.files.borrow().len() {
            if plan.item(i).is_none() {
                self.state(i as i32, LVIS_SELECTED.0 | LVIS_FOCUSED.0, 0);
            }
        }
        self.scroll_to(self.offset.get());
    }

    // Beside the name of a file, where a frame may start.
    fn beside_name(&self, index: i32, x: i32, fonts: &Fonts) -> bool {
        let Some(entry) = self.at(index).filter(|entry| !entry.folder) else {
            return false;
        };
        let units: Vec<u16> = entry.name.encode_utf16().collect();
        let mut size = SIZE::default();
        unsafe {
            let dc = GetDC(Some(self.hwnd));
            let old = SelectObject(dc, fonts.tree.into());
            let _ = GetTextExtentPoint32W(dc, &units, &mut size);
            SelectObject(dc, old);
            ReleaseDC(Some(self.hwnd), dc);
        }
        let row = self.board_rect(index);
        let (name, middle, _) = self.parts(&row);
        x > (name + size.cx).min(middle - self.px(12)) + self.px(6)
    }
    fn start_frame(&self, point: POINT, keep: bool) {
        let mut kept = self.kept.borrow_mut();
        kept.clear();
        if keep {
            let all = 0..self.files.borrow().len() as i32;
            kept.extend(all.filter(|i| self.chosen(*i)));
        }
        self.frame.set(Some(Frame {
            from: POINT {
                y: point.y + self.offset.get(),
                ..point
            },
            now: point,
            active: false,
        }));
        unsafe {
            SetCapture(self.hwnd);
        }
    }
    pub(super) fn end_frame(&self) {
        if self.frame.take().is_some() {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), FRAME_TIMER);
                let _ = ReleaseCapture();
            }
            self.repaint();
        }
    }
    fn frame_rect(&self, frame: &Frame) -> RECT {
        let y = frame.now.y + self.offset.get();
        RECT {
            left: frame.from.x.min(frame.now.x),
            top: frame.from.y.min(y),
            right: frame.from.x.max(frame.now.x) + 1,
            bottom: frame.from.y.max(y) + 1,
        }
    }
    fn stretch(&self, mut frame: Frame, now: POINT) {
        frame.now = now;
        if !frame.active {
            let (x, y) = unsafe { (GetSystemMetrics(SM_CXDRAG), GetSystemMetrics(SM_CYDRAG)) };
            let area = self.frame_rect(&frame);
            if area.right - area.left <= x && area.bottom - area.top <= y {
                return;
            }
            frame.active = true;
            unsafe {
                // Keeps scrolling while the pointer rests outside.
                SetTimer(Some(self.hwnd), FRAME_TIMER, 30, None);
            }
        }
        self.frame.set(Some(frame));
        let plan = self.plan();
        let inside: HashSet<i32> = plan.touched(&self.frame_rect(&frame)).collect();
        let kept = self.kept.borrow().clone();
        for (i, _) in plan.visible() {
            let i = i as i32;
            // With Ctrl the frame turns the items inside it over.
            let want = inside.contains(&i) != kept.contains(&i);
            if want != self.chosen(i) {
                let state = if want { LVIS_SELECTED.0 } else { 0 };
                self.state(i, LVIS_SELECTED.0, state);
            }
        }
        self.repaint();
    }
    fn draw_frame(&self, dc: HDC, frame: &Frame) {
        let mut area = self.frame_rect(frame);
        area.top -= self.offset.get();
        area.bottom -= self.offset.get();
        let (w, h) = (area.right - area.left, area.bottom - area.top);
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            SourceConstantAlpha: 40,
            ..Default::default()
        };
        unsafe {
            let dot = CreateCompatibleDC(Some(dc));
            let bitmap = CreateCompatibleBitmap(dc, 1, 1);
            let old = SelectObject(dot, bitmap.into());
            let one = RECT {
                left: 0,
                top: 0,
                right: 1,
                bottom: 1,
            };
            theme::fill(dot, &one, theme::ACCENT);
            let _ = AlphaBlend(dc, area.left, area.top, w, h, dot, 0, 0, 1, 1, blend);
            SelectObject(dot, old);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(dot);
            SetDCBrushColor(dc, theme::ACCENT);
            FrameRect(dc, &area, HBRUSH(GetStockObject(DC_BRUSH).0));
        }
    }

    fn press(&self, point: POINT, keys: u32, fonts: &Fonts) {
        unsafe {
            let _ = SetFocus(Some(self.hwnd));
        }
        self.press.set(None);
        let index = match self.spot(point) {
            Spot::Heading(group) => return self.fold(group),
            Spot::Nothing => {
                let keep = keys & MK_CONTROL.0 != 0;
                if !keep {
                    self.state(-1, LVIS_SELECTED.0, 0);
                }
                return self.start_frame(point, keep);
            }
            Spot::Item(index) => index,
        };
        let chosen = self.chosen(index);
        let plain = keys & (MK_SHIFT.0 | MK_CONTROL.0) == 0;
        if plain && !chosen && self.beside_name(index, point.x, fonts) {
            // A click still selects the file, a movement draws a frame.
            self.select_only(index);
            return self.start_frame(point, false);
        }
        if keys & MK_SHIFT.0 != 0 {
            self.choose_to(index);
        } else if keys & MK_CONTROL.0 != 0 {
            self.state(-1, LVIS_FOCUSED.0, 0);
            let new = if chosen { 0 } else { LVIS_SELECTED.0 };
            let both = LVIS_SELECTED.0 | LVIS_FOCUSED.0;
            self.state(index, both, new | LVIS_FOCUSED.0);
            send(self.hwnd, LVM_SETSELECTIONMARK, 0, index as isize);
        } else if !chosen {
            self.select_only(index);
        }
        // A press on one of many selected items may start dragging them all.
        let single = chosen && plain;
        self.press.set(Some((point, index, single)));
    }
    fn walk(&self, key: VIRTUAL_KEY, shift: bool) -> bool {
        let plan = self.plan();
        let shown: Vec<usize> = plan.visible().map(|(i, _)| i).collect();
        let (Some(&first), Some(&last)) = (shown.first(), shown.last()) else {
            return false;
        };
        let focused = self.next_item(-1, LVNI_FOCUSED);
        let at = shown.iter().position(|i| *i as i32 == focused);
        let page = (client(self.hwnd).bottom / self.px(ROW) - 2).max(1);
        let steps =
            |down| (0..page).fold(focused as usize, |i, _| plan.beside(i, down).unwrap_or(i));
        let new = match (key, at) {
            (VK_HOME, _) => first,
            (VK_END, _) => last,
            (VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN | VK_PRIOR | VK_NEXT, None) => first,
            (VK_LEFT, Some(at)) => shown[at.saturating_sub(1)],
            (VK_RIGHT, Some(at)) => shown[(at + 1).min(shown.len() - 1)],
            (VK_UP | VK_DOWN, Some(_)) => {
                let i = focused as usize;
                plan.beside(i, key == VK_DOWN).unwrap_or(i)
            }
            (VK_PRIOR, Some(_)) => steps(false),
            (VK_NEXT, Some(_)) => steps(true),
            (VK_SPACE, Some(_)) => focused as usize,
            _ => return false,
        };
        if shift {
            self.choose_to(new as i32);
        } else {
            self.select_only(new as i32);
        }
        true
    }
    fn typed(&self, letter: char) {
        let shown: Vec<usize> = self.plan().visible().map(|(i, _)| i).collect();
        let focused = self.next_item(-1, LVNI_FOCUSED);
        let start = shown.iter().position(|i| *i as i32 > focused).unwrap_or(0);
        let letter = letter.to_lowercase().to_string();
        let names = self.files.borrow().clone();
        let mut order = shown[start..].iter().chain(&shown[..start]);
        if let Some(i) = order.find(|i| names[**i].name.to_lowercase().starts_with(&letter)) {
            self.select_only(*i as i32);
        }
    }

    // Messages that the control must not see on this page.
    pub(super) fn board_message(
        &self,
        fonts: &Fonts,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
    ) -> Option<isize> {
        let point = POINT {
            x: lp.0 as i16 as i32,
            y: (lp.0 >> 16) as i16 as i32,
        };
        let keys = wp.0 as u32;
        match msg {
            WM_PAINT => self.paint_board(fonts),
            WM_ERASEBKGND => return Some(1),
            WM_SIZE => self.scroll_to(self.offset.get()),
            WM_SETFOCUS | WM_KILLFOCUS => {
                self.repaint();
                return None;
            }
            LVM_SCROLL => self.scroll_to(self.offset.get() + lp.0 as i32),
            LVM_ENSUREVISIBLE => self.reveal(wp.0 as i32),
            WM_MOUSEWHEEL => {
                let turn = (wp.0 >> 16) as i16 as i32;
                self.scroll_to(self.offset.get() - turn * self.px(3 * ROW) / 120);
            }
            WM_VSCROLL => {
                let page = client(self.hwnd).bottom;
                let top = self.offset.get();
                self.scroll_to(match SCROLLBAR_COMMAND((keys & 0xffff) as i32) {
                    SB_LINEUP => top - self.px(ROW),
                    SB_LINEDOWN => top + self.px(ROW),
                    SB_PAGEUP => top - page,
                    SB_PAGEDOWN => top + page,
                    SB_TOP => 0,
                    SB_BOTTOM => i32::MAX,
                    SB_THUMBTRACK | SB_THUMBPOSITION => {
                        let mut info = SCROLLINFO {
                            cbSize: size_of::<SCROLLINFO>() as u32,
                            fMask: SIF_TRACKPOS,
                            ..Default::default()
                        };
                        let read = unsafe { GetScrollInfo(self.hwnd, SB_VERT, &mut info) };
                        if read.is_ok() { info.nTrackPos } else { top }
                    }
                    _ => top,
                });
            }
            WM_LBUTTONDOWN => self.press(point, keys, fonts),
            WM_CAPTURECHANGED => self.end_frame(),
            WM_TIMER if wp.0 == FRAME_TIMER => {
                if let Some(frame) = self.frame.get() {
                    let bottom = client(self.hwnd).bottom;
                    let y = frame.now.y;
                    let step = (y - y.clamp(0, bottom)).clamp(-self.px(60), self.px(60));
                    if step != 0 {
                        self.scroll_to(self.offset.get() + step);
                        self.stretch(frame, frame.now);
                    }
                }
            }
            WM_LBUTTONUP => {
                self.end_frame();
                if let Some((_, index, true)) = self.press.take() {
                    self.select_only(index);
                }
            }
            WM_LBUTTONDBLCLK => match self.spot(point) {
                Spot::Item(_) => unsafe {
                    let open = crate::OPEN_FILES;
                    let _ = PostMessageW(Some(self.parent), open, WPARAM(0), LPARAM(0));
                },
                Spot::Heading(group) => self.fold(group),
                Spot::Nothing => {}
            },
            WM_RBUTTONDOWN => {
                self.press.set(None);
                unsafe {
                    let _ = SetFocus(Some(self.hwnd));
                }
                match self.spot(point) {
                    Spot::Item(index) if !self.chosen(index) => self.select_only(index),
                    Spot::Item(_) => {}
                    _ => self.state(-1, LVIS_SELECTED.0, 0),
                }
            }
            // Windows turns it into a request for the menu.
            WM_RBUTTONUP => return Some(unsafe { DefWindowProcW(self.hwnd, msg, wp, lp) }.0),
            WM_MOUSEMOVE if self.frame.get().is_some() => {
                if keys & MK_LBUTTON.0 == 0 {
                    self.end_frame();
                } else if let Some(frame) = self.frame.get() {
                    self.stretch(frame, point);
                }
            }
            WM_MOUSEMOVE => {
                if let Some((start, ..)) = self.press.get() {
                    let (x, y) =
                        unsafe { (GetSystemMetrics(SM_CXDRAG), GetSystemMetrics(SM_CYDRAG)) };
                    if keys & MK_LBUTTON.0 == 0 {
                        self.press.set(None);
                    } else if (point.x - start.x).abs() > x || (point.y - start.y).abs() > y {
                        self.press.set(None);
                        self.drag();
                    }
                }
                return None;
            }
            WM_KEYDOWN => {
                let key = VIRTUAL_KEY(wp.0 as u16);
                if key == VK_RETURN {
                    let open = crate::OPEN_FILES;
                    unsafe {
                        let _ = PostMessageW(Some(self.parent), open, WPARAM(0), LPARAM(0));
                    }
                } else if !self.walk(key, unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0) {
                    return None;
                }
            }
            WM_CHAR => {
                if let Some(letter) = char::from_u32(keys).filter(|c| *c > ' ') {
                    self.typed(letter);
                }
            }
            _ => return None,
        }
        Some(0)
    }

    fn paint_board(&self, fonts: &Fonts) {
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let screen = BeginPaint(self.hwnd, &mut ps);
            let area = client(self.hwnd);
            let dc = CreateCompatibleDC(Some(screen));
            let bitmap = CreateCompatibleBitmap(screen, area.right.max(1), area.bottom.max(1));
            let old = SelectObject(dc, bitmap.into());
            self.draw_board(dc, &area, fonts);
            let _ = BitBlt(
                screen,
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
            let _ = EndPaint(self.hwnd, &ps);
        }
    }
    fn draw_board(&self, dc: HDC, area: &RECT, fonts: &Fonts) {
        theme::fill(dc, area, theme::PAPER);
        let files = self.files.borrow().clone();
        if files.is_empty() {
            let text = "Nie ma tu jeszcze żadnych folderów ani plików.";
            let row = RECT {
                top: self.px(24),
                bottom: self.px(56),
                ..*area
            };
            theme::label(dc, text, &row, fonts.tree, theme::MUTED, DT_CENTER);
            return;
        }
        let plan = self.plan();
        let offset = self.offset.get();
        let shift = |rect: RECT| RECT {
            top: rect.top - offset,
            bottom: rect.bottom - offset,
            ..rect
        };
        let titles = ["Często używane foldery", "Ostatnio używane pliki"];
        for (group, title) in titles.into_iter().enumerate() {
            if let Some(rect) = plan.heading(group) {
                let title = format!("{title} ({})", plan.counts[group]);
                self.draw_heading(dc, &shift(rect), &title, group, fonts);
            }
        }
        for (i, rect) in plan.visible() {
            let rect = shift(rect);
            if rect.bottom <= 0 || rect.top >= area.bottom {
                continue;
            }
            let entry = &files[i];
            let path = self.full(entry);
            let (back, faint, ring) = self.look(i as i32, entry, &path);
            if i < plan.counts[0] {
                self.draw_place(dc, rect, entry, &path, (back, faint, ring), fonts);
            } else {
                self.draw_recent(dc, rect, entry, &path, (back, faint, ring), fonts);
            }
        }
        if let Some(frame) = self.frame.get().filter(|frame| frame.active) {
            self.draw_frame(dc, &frame);
        }
    }
    fn draw_heading(&self, dc: HDC, rect: &RECT, title: &str, group: usize, fonts: &Fonts) {
        if self.hover.get() == -2 - group as i32 {
            theme::shape(
                dc,
                &theme::inset(*rect, 0, self.px(3)),
                self.px(5),
                theme::FROST,
                theme::PAPER,
            );
        }
        let arrow = RECT {
            right: rect.left + self.px(24),
            ..*rect
        };
        let icon = if self.closed.get()[group] {
            "\u{e76c}"
        } else {
            "\u{e70d}"
        };
        theme::label(dc, icon, &arrow, fonts.small_icon, theme::MUTED, DT_CENTER);
        let text = RECT {
            left: arrow.right + self.px(2),
            ..*rect
        };
        theme::label(dc, title, &text, fonts.group, theme::ACCENT_INK, DT_LEFT);
        let mut size = SIZE::default();
        let units: Vec<u16> = title.encode_utf16().collect();
        unsafe {
            let old = SelectObject(dc, fonts.group.into());
            let _ = GetTextExtentPoint32W(dc, &units, &mut size);
            SelectObject(dc, old);
        }
        let middle = (rect.top + rect.bottom) / 2;
        let line = RECT {
            left: text.left + size.cx + self.px(12),
            top: middle,
            right: rect.right - self.px(8),
            bottom: middle + self.px(1).max(1),
        };
        if line.right > line.left {
            theme::fill(dc, &line, theme::HOVER);
        }
    }
    fn draw_icon(&self, dc: HDC, list: HIMAGELIST, icon: i32, at: (i32, i32), size: i32, dim: u32) {
        unsafe {
            let _ = ImageList_DrawEx(
                list,
                icon,
                dc,
                at.0,
                at.1,
                size,
                size,
                COLORREF(CLR_NONE as u32),
                theme::PAPER,
                IMAGE_LIST_DRAW_STYLE(ILD_TRANSPARENT.0 | dim),
            );
        }
    }
    fn draw_place(
        &self,
        dc: HDC,
        rect: RECT,
        entry: &Entry,
        path: &str,
        (back, faint, ring): (COLORREF, bool, bool),
        fonts: &Fonts,
    ) {
        let plate = theme::inset(rect, self.px(2), self.px(2));
        self.plate(dc, &plate, back, ring);
        let size = self.px(48);
        let list = self.large.as_ref();
        let list = list.map_or(self.icons, |l| HIMAGELIST(l.as_raw() as isize));
        let at = (
            plate.left + self.px(6),
            (plate.top + plate.bottom - size) / 2,
        );
        let dim = if faint { ILD_BLEND50.0 } else { 0 };
        self.draw_icon(dc, list, self.icon(entry, path), at, size, dim);
        let line = self.px(18);
        let lines = 2 + entry.pinned as i32;
        let top = (plate.top + plate.bottom - lines * line) / 2;
        let row = |n: i32| RECT {
            left: at.0 + size + self.px(8),
            top: top + n * line,
            right: plate.right - self.px(6),
            bottom: top + (n + 1) * line,
        };
        let ink = if faint { theme::MUTED } else { theme::INK };
        theme::label(dc, &entry.name, &row(0), fonts.tree, ink, DT_LEFT);
        let mut place = self.text(entry, Place);
        if place.is_empty() {
            place = PC.into();
        }
        theme::label(dc, &place, &row(1), fonts.tree, theme::MUTED, DT_LEFT);
        if entry.pinned {
            let font = fonts.small_icon;
            theme::label(dc, "\u{e718}", &row(2), font, theme::MUTED, DT_LEFT);
        }
    }
    // Where the name, the location and the date of a file begin.
    fn parts(&self, row: &RECT) -> (i32, i32, i32) {
        let from = row.left + self.px(8 + 16 + 8);
        let end = row.right - self.px(8);
        let date = if end - from > self.px(560) {
            self.px(130)
        } else {
            0
        };
        (from, from + (end - from - date) * 45 / 100, end - date)
    }
    fn draw_recent(
        &self,
        dc: HDC,
        rect: RECT,
        entry: &Entry,
        path: &str,
        (back, faint, ring): (COLORREF, bool, bool),
        fonts: &Fonts,
    ) {
        self.plate(dc, &rect, back, ring);
        let small = self.px(16);
        let mut dim = if faint { ILD_BLEND50.0 } else { 0 };
        if entry.extension() == "lnk" && self.link > 0 {
            dim |= (self.link as u32) << 8;
        }
        let at = (rect.left + self.px(8), (rect.top + rect.bottom - small) / 2);
        self.draw_icon(dc, self.icons, self.icon(entry, path), at, small, dim);
        let (from, middle, date) = self.parts(&rect);
        let end = rect.right - self.px(8);
        let part = |left, right| RECT {
            left,
            right,
            ..rect
        };
        let ink = if faint { theme::MUTED } else { theme::INK };
        let name = part(from, middle - self.px(12));
        theme::label(dc, &entry.name, &name, fonts.tree, ink, DT_LEFT);
        let place = part(middle, date - self.px(8));
        let text = self.text(entry, Place);
        theme::label(dc, &text, &place, fonts.tree, theme::MUTED, DT_LEFT);
        if date < end {
            let text = self.text(entry, Time);
            let area = part(date, end);
            theme::label(dc, &text, &area, fonts.tree, theme::MUTED, DT_RIGHT);
        }
    }
}

#[test]
fn board_places_folders_above_files() {
    let mut plan = Plan {
        counts: [5, 20],
        closed: [false; 2],
        width: 780,
        dpi: 96,
    };
    assert_eq!(plan.columns(), 3);
    let at = |plan: &Plan, i: usize| {
        let r = plan.item(i).unwrap();
        plan.spot(r.left + 5, r.top + 5)
    };
    for i in 0..25 {
        assert_eq!(at(&plan, i), Spot::Item(i as i32));
    }
    // Two rows of tiles, then the first file. The gap belongs to nothing.
    assert_eq!(plan.beside(1, true), Some(4));
    assert_eq!(plan.beside(4, true), Some(5));
    assert_eq!(plan.beside(5, false), Some(3));
    assert_eq!(plan.beside(24, true), None);
    let end = plan.item(24).unwrap().bottom;
    assert_eq!(plan.spot(50, end + 1), Spot::Nothing);
    plan.closed[0] = true;
    assert!(plan.item(0).is_none());
    assert_eq!(
        plan.spot(50, plan.heading(1).unwrap().top),
        Spot::Heading(1)
    );
    assert_eq!(at(&plan, 5), Spot::Item(5));
}
