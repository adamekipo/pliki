// Selecting with a rectangle drawn with the mouse, in every view.
use super::*;
use windows::Win32::System::SystemServices::MK_LBUTTON;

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

// The control has noticed the movement, which began at this point.
pub const BEGIN: u32 = WM_APP + 61;

impl List {
    // How far the view is scrolled, in pixels.
    fn scroll_top(&self) -> i32 {
        if self.board.get() {
            self.offset.get()
        } else {
            -self.place(0).top
        }
    }
    pub(super) fn start_frame(&self, point: POINT, keep: bool) {
        let mut kept = self.kept.borrow_mut();
        kept.clear();
        self.inside.borrow_mut().clear();
        if keep {
            let all = 0..self.files.borrow().len() as i32;
            kept.extend(all.filter(|i| self.chosen(*i)));
        } else if !self.board.get() {
            self.state(-1, LVIS_SELECTED.0, 0);
        }
        self.frame.set(Some(Frame {
            from: POINT {
                y: point.y + self.scroll_top(),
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
        let y = frame.now.y + self.scroll_top();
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
        let area = self.frame_rect(&frame);
        let inside: HashSet<i32> = if self.board.get() {
            self.plan().touched(&area).collect()
        } else {
            self.touched(&area)
        };
        let old = self.inside.replace(inside.clone());
        for i in old.symmetric_difference(&inside) {
            // With Ctrl the frame turns the items inside it over.
            let want = inside.contains(i) != self.kept.borrow().contains(i);
            let state = if want { LVIS_SELECTED.0 } else { 0 };
            self.state(*i, LVIS_SELECTED.0, state);
        }
        self.repaint();
    }
    pub(super) fn draw_frame(&self, dc: HDC) {
        let Some(frame) = self.frame.get().filter(|frame| frame.active) else {
            return;
        };
        let mut area = self.frame_rect(&frame);
        area.top -= self.scroll_top();
        area.bottom -= self.scroll_top();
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
    pub(super) fn frame_message(&self, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<isize> {
        let frame = self.frame.get()?;
        match msg {
            WM_CAPTURECHANGED | WM_LBUTTONUP => self.end_frame(),
            WM_MOUSEMOVE if wp.0 as u32 & MK_LBUTTON.0 == 0 => self.end_frame(),
            WM_MOUSEMOVE => {
                let point = POINT {
                    x: lp.0 as i16 as i32,
                    y: (lp.0 >> 16) as i16 as i32,
                };
                self.stretch(frame, point);
            }
            WM_TIMER if wp.0 == FRAME_TIMER => {
                let bottom = client(self.hwnd).bottom;
                let y = frame.now.y;
                let step = (y - y.clamp(self.covered(), bottom)).clamp(-self.px(60), self.px(60));
                if step != 0 {
                    if self.board.get() {
                        self.scroll_to(self.offset.get() + step);
                    } else {
                        send(self.hwnd, LVM_SCROLL, 0, step as isize);
                    }
                    self.stretch(frame, frame.now);
                }
            }
            _ => return None,
        }
        Some(0)
    }
}
