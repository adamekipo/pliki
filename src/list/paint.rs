// The rows and the tiles are placed and painted here. The control is asked only
// where the first item is: questions about every tile made it draw each of them
// on the screen first, about 2 ms a piece.
use super::*;

// Where all items are, calculated from the first one.
struct Grid {
    first: RECT,
    step: SIZE,
    columns: i32,
}
impl Grid {
    fn item(&self, index: i32) -> RECT {
        let (x, y) = (
            index % self.columns * self.step.cx,
            index / self.columns * self.step.cy,
        );
        RECT {
            left: self.first.left + x,
            top: self.first.top + y,
            right: self.first.right + x,
            bottom: self.first.bottom + y,
        }
    }
    // Items that touch the part between two heights. One more line would mean a
    // dozen photos to decode that nobody sees yet.
    fn between(&self, top: i32, bottom: i32, count: usize) -> std::ops::Range<i32> {
        let line = |y: i32| (y - self.first.top).div_euclid(self.step.cy);
        let from = line(top).max(0) * self.columns;
        let to = (line(bottom - 1) + 1).max(0) * self.columns;
        from..to.min(count as i32)
    }
}

impl List {
    pub(super) fn header(&self) -> HWND {
        HWND(send(self.hwnd, LVM_GETHEADER, 0, 0) as *mut _)
    }
    fn grid(&self) -> Grid {
        if self.zoom.get() == 0 {
            let first = self.rect(0, LVIR_BOUNDS);
            let step = SIZE {
                cx: 0,
                cy: (first.bottom - first.top).max(1),
            };
            return Grid {
                first,
                step,
                columns: 1,
            };
        }
        let spacing = send(self.hwnd, LVM_GETITEMSPACING, 0, 0);
        let step = SIZE {
            cx: (spacing as i32 & 0xffff).max(1),
            cy: (spacing as i32 >> 16).max(1),
        };
        Grid {
            first: self.rect(0, LVIR_ICON),
            step,
            columns: (client(self.hwnd).right / step.cx).max(1),
        }
    }
    // The rectangle to draw in: a whole row or the icon of a tile.
    pub fn place(&self, index: i32) -> RECT {
        self.grid().item(index)
    }
    #[cfg(test)]
    pub fn agrees(&self) -> bool {
        let grid = self.grid();
        let part = if self.zoom.get() > 0 {
            LVIR_ICON
        } else {
            LVIR_BOUNDS
        };
        let shown = grid.between(0, client(self.hwnd).bottom, self.files.borrow().len());
        shown.into_iter().all(|i| {
            let (own, real) = (grid.item(i), self.rect(i, part));
            if own != real {
                println!("   {i}: {own:?} a powinno być {real:?}");
            }
            own == real
        })
    }
    // The control does not know how big our tiles are, so it asks for too little.
    fn widen(&self) {
        let mut asked = RECT::default();
        let any = unsafe { GetUpdateRect(self.hwnd, Some(&mut asked), false) }.as_bool();
        if !any || self.zoom.get() == 0 {
            return;
        }
        let grid = self.grid();
        for index in grid.between(asked.top, asked.bottom, self.files.borrow().len()) {
            let tile = self.whole_tile(&grid.item(index));
            if tile.left < asked.right && tile.right > asked.left {
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), Some(&tile), false);
                }
            }
        }
    }
    pub(super) fn paint(&self, fonts: &Fonts) {
        unsafe {
            self.widen();
            let all = client(self.hwnd);
            let mut ps = PAINTSTRUCT::default();
            let screen = BeginPaint(self.hwnd, &mut ps);
            let area = ps.rcPaint;
            let (w, h) = (area.right - area.left, area.bottom - area.top);
            if w > 0 && h > 0 {
                let dc = CreateCompatibleDC(Some(screen));
                let bitmap = CreateCompatibleBitmap(screen, w, h);
                let old = SelectObject(dc, bitmap.into());
                let _ = SetViewportOrgEx(dc, -area.left, -area.top, None);
                theme::fill(dc, &area, theme::PAPER);
                self.paint_items(dc, &all, &area, fonts);
                self.draw_frame(dc);
                self.draw_edit(dc, fonts);
                let _ = BitBlt(
                    screen,
                    area.left,
                    area.top,
                    w,
                    h,
                    Some(dc),
                    area.left,
                    area.top,
                    SRCCOPY,
                );
                SelectObject(dc, old);
                let _ = DeleteObject(bitmap.into());
                let _ = DeleteDC(dc);
            }
            let _ = EndPaint(self.hwnd, &ps);
        }
    }
    // The height of the header, which hides the top of the rows.
    pub(super) fn covered(&self) -> i32 {
        if self.zoom.get() > 0 || self.board.get() {
            return 0;
        }
        client(self.header()).bottom
    }
    // Items that meet an area counted from the top of the first one.
    pub(super) fn touched(&self, area: &RECT) -> HashSet<i32> {
        let mut grid = self.grid();
        let old = grid.first.top;
        grid.first.top = 0;
        grid.first.bottom -= old;
        let near = grid.between(area.top, area.bottom, self.files.borrow().len());
        let meets = |i: &i32| {
            let mut body = grid.item(*i);
            if self.zoom.get() > 0 {
                body = self.whole_tile(&body);
            }
            body.left < area.right
                && body.right > area.left
                && body.top < area.bottom
                && body.bottom > area.top
        };
        near.filter(meets).collect()
    }
    fn paint_items(&self, dc: HDC, all: &RECT, area: &RECT, fonts: &Fonts) {
        let files = self.files.borrow().clone();
        if files.is_empty() {
            // Nothing has been read yet, so the folder may not be empty.
            if !self.path.borrow().is_empty() {
                let top = client(self.header()).bottom + self.px(12);
                let line = RECT {
                    top,
                    bottom: top + self.px(32),
                    ..*all
                };
                let text = self.nothing();
                theme::label(dc, text, &line, fonts.tree, theme::MUTED, DT_CENTER);
            }
            return;
        }
        self.measure();
        let grid = self.grid();
        for index in grid.between(area.top, area.bottom, files.len()) {
            let entry = &files[index as usize];
            let path = self.full(entry);
            let look = self.look(index, entry, &path);
            if self.zoom.get() > 0 {
                self.draw_tile(dc, &grid.item(index), entry, path, look, fonts);
            } else {
                self.draw_row(dc, &grid.item(index), entry, &path, look, fonts);
            }
        }
    }
    pub(super) fn nothing(&self) -> &'static str {
        if self.filter.borrow().is_empty() {
            "Ten folder jest pusty."
        } else {
            "Żadna nazwa nie pasuje do filtra."
        }
    }
}
