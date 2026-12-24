// Names of the columns. The control keeps their widths and the mouse.
use super::*;

pub(super) extern "system" fn header_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    unsafe {
        match msg {
            WM_ERASEBKGND => return LRESULT(1),
            WM_PAINT => {
                if let Some(app) = app()
                    && let Ok(parent) = GetParent(hwnd)
                    && let Some(list) = app.list_of(parent)
                {
                    list.paint_header(hwnd, &app.fonts);
                    return LRESULT(0);
                }
            }
            _ => {}
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }
}

impl List {
    fn paint_header(&self, hwnd: HWND, fonts: &Fonts) {
        unsafe {
            let all = client(hwnd);
            let mut ps = PAINTSTRUCT::default();
            let screen = BeginPaint(hwnd, &mut ps);
            let dc = CreateCompatibleDC(Some(screen));
            let bitmap = CreateCompatibleBitmap(screen, all.right.max(1), all.bottom.max(1));
            let old = SelectObject(dc, bitmap.into());
            theme::fill(dc, &all, theme::PAPER);
            let mut mouse = HDHITTESTINFO::default();
            let _ = GetCursorPos(&mut mouse.pt);
            let over = WindowFromPoint(mouse.pt) == hwnd;
            let _ = ScreenToClient(hwnd, &mut mouse.pt);
            send(hwnd, HDM_HITTEST, 0, &mut mouse as *mut _ as isize);
            let path = self.path();
            let (by, down) = self.sort_of(&path);
            for (i, column) in self.columns.borrow().iter().enumerate() {
                let mut area = RECT::default();
                send(hwnd, HDM_GETITEMRECT, i, &mut area as *mut _ as isize);
                if over && mouse.iItem == i as i32 && mouse.flags.0 & HHT_ONHEADER.0 != 0 {
                    let plate = theme::inset(area, self.px(2), self.px(1));
                    theme::shape(dc, &plate, self.px(5), theme::FROST, theme::PAPER);
                }
                let line = RECT {
                    left: area.right - self.px(1).max(1),
                    top: area.top + self.px(6),
                    bottom: area.bottom - self.px(6),
                    ..area
                };
                theme::fill(dc, &line, theme::HOVER);
                let sorted = absolute(&path) && sort_by(*column) == Some(by);
                let right = matches!(column, Size | Length | Free);
                let arrow = self.px(if sorted { 16 } else { 0 });
                let mut name = theme::inset(area, self.px(6), 0);
                let mut mark = name;
                if right {
                    name.left += arrow;
                    mark.right = mark.left + arrow;
                } else {
                    name.right -= arrow;
                    mark.left = mark.right - arrow;
                }
                let align = if right { DT_RIGHT } else { DT_LEFT };
                let color = if sorted { theme::INK } else { theme::MUTED };
                theme::label(dc, column.caption(&path), &name, fonts.tree, color, align);
                if sorted {
                    let glyph = if down { "\u{e70d}" } else { "\u{e70e}" };
                    let icon = fonts.small_icon;
                    theme::label(dc, glyph, &mark, icon, theme::ACCENT, DT_CENTER);
                }
            }
            let (w, h) = (all.right, all.bottom);
            let _ = BitBlt(screen, 0, 0, w, h, Some(dc), 0, 0, SRCCOPY);
            SelectObject(dc, old);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(dc);
            let _ = EndPaint(hwnd, &ps);
        }
    }
}
