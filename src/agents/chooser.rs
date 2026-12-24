// The list of programs under the button. A window with its own shape: rounded,
// with a soft shadow, drawn whole into a picture.
use super::{Found, icon};
use crate::{App, app, shell, theme};
use std::cell::{Cell, RefCell};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{LibraryLoader::GetModuleHandleW, SystemInformation::GetTickCount64},
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::{PCWSTR, Result, w},
};

const CLASS: PCWSTR = w!("ExplorerRust.Agents");
const ICON: u32 = WM_APP + 12;
const WIDTH: i32 = 252;
const ROW: i32 = 40;
const PAD: i32 = 6;
const SHADOW: i32 = 14;
const RADIUS: i32 = 10;
const PICTURE: i32 = 22;

#[derive(Default)]
pub struct Chooser {
    // Created with the first use.
    window: Cell<HWND>,
    button: Cell<usize>,
    rows: RefCell<Vec<Found>>,
    chosen: Cell<usize>,
    // Icons of the programs by the kind of their links, and their size.
    icons: RefCell<Vec<(&'static str, HBITMAP)>>,
    size: Cell<i32>,
    asked: RefCell<Vec<&'static str>>,
    // When a press on the button closed the list.
    pressed: Cell<u64>,
    #[cfg(test)]
    pub started: RefCell<Option<String>>,
}

impl App {
    pub(super) fn show_chooser(&self, button: usize, rows: Vec<Found>) {
        let own = &self.agents;
        // The press that closed the list ends with a click on the button.
        if unsafe { GetTickCount64() } < own.pressed.replace(0) + 1000 {
            self.focus_list();
            return;
        }
        let schemes = rows.iter().map(|row| row.scheme);
        if let Err(e) = self.load_icons(schemes) {
            return crate::display_error(self.hwnd, e);
        }
        own.button.set(button);
        own.chosen.set(0);
        *own.rows.borrow_mut() = rows;
        self.draw_chooser();
        let window = own.window.get();
        unsafe {
            let _ = ShowWindow(window, SW_SHOW);
        }
        crate::focus(window);
    }
    // Reading the icons takes a while, so the list does not wait for them. It
    // starts once, when the pointer reaches the button.
    pub(super) fn load_icons(&self, schemes: impl Iterator<Item = &'static str>) -> Result<()> {
        let own = &self.agents;
        if own.window.get().is_invalid() {
            own.window.set(create(self.hwnd)?);
        }
        let size = self.px(PICTURE);
        if own.size.replace(size) != size {
            own.asked.take();
            for (_, picture) in own.icons.take() {
                unsafe {
                    let _ = DeleteObject(picture.into());
                }
            }
        }
        let target = own.window.get().0 as usize;
        for scheme in schemes {
            if own.asked.borrow().contains(&scheme) {
                continue;
            }
            own.asked.borrow_mut().push(scheme);
            std::thread::spawn(move || {
                let _com = shell::Com::new();
                let Some(picture) = icon(scheme, size) else {
                    return;
                };
                let answer = Box::into_raw(Box::new((scheme, size, picture)));
                unsafe {
                    let window = Some(HWND(target as *mut _));
                    if PostMessageW(window, ICON, WPARAM(0), LPARAM(answer as isize)).is_err() {
                        drop(Box::from_raw(answer));
                    }
                }
            });
        }
        Ok(())
    }
    fn icon_ready(&self, scheme: &'static str, size: i32, picture: HBITMAP) {
        let own = &self.agents;
        let known = own.icons.borrow().iter().any(|(name, _)| *name == scheme);
        if known || size != own.size.get() {
            unsafe {
                let _ = DeleteObject(picture.into());
            }
            return;
        }
        own.icons.borrow_mut().push((scheme, picture));
        if unsafe { IsWindowVisible(own.window.get()).as_bool() } {
            self.draw_chooser();
        }
    }
    pub fn close_chooser(&self) {
        unsafe {
            let _ = ShowWindow(self.agents.window.get(), SW_HIDE);
        }
    }
    fn left_chooser(&self) {
        let (mut at, mut area) = (POINT::default(), RECT::default());
        unsafe {
            let _ = GetCursorPos(&mut at);
            let _ = GetWindowRect(self.button(self.agents.button.get()), &mut area);
            if GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0 && PtInRect(&area, at).as_bool() {
                self.agents.pressed.set(GetTickCount64());
            }
        }
        self.close_chooser();
    }
    fn start_row(&self, row: usize) {
        let agent = self.agents.rows.borrow().get(row).cloned();
        if let Some(agent) = agent {
            self.focus_list();
            self.close_chooser();
            self.start_agent(agent);
        }
    }
    // Whether the key was used up, or nothing when it is for others.
    pub fn chooser_key(&self, hwnd: HWND, key: VIRTUAL_KEY) -> Option<bool> {
        let own = &self.agents;
        if hwnd.is_invalid() || hwnd != own.window.get() {
            return None;
        }
        let count = own.rows.borrow().len().max(1);
        let step = match key {
            VK_ESCAPE => {
                self.focus_list();
                self.close_chooser();
                return Some(true);
            }
            VK_RETURN | VK_SPACE => {
                self.start_row(own.chosen.get());
                return Some(true);
            }
            VK_DOWN | VK_TAB => 1,
            VK_UP => count - 1,
            _ => return Some(true),
        };
        self.choose_row((own.chosen.get() + step) % count);
        Some(true)
    }
    fn choose_row(&self, row: usize) {
        if self.agents.chosen.replace(row) != row {
            self.draw_chooser();
        }
    }
    fn row_at(&self, lp: LPARAM) -> Option<usize> {
        let x = lp.0 as i16 as i32 - self.px(SHADOW);
        let y = (lp.0 >> 16) as i16 as i32 - self.px(SHADOW + PAD);
        let row = usize::try_from(y.div_euclid(self.px(ROW))).ok()?;
        let inside = (0..self.px(WIDTH)).contains(&x) && row < self.agents.rows.borrow().len();
        inside.then_some(row)
    }
    fn draw_chooser(&self) {
        let own = &self.agents;
        let rows = own.rows.borrow();
        let edge = self.px(SHADOW);
        let card = RECT {
            left: edge,
            top: edge,
            right: edge + self.px(WIDTH),
            bottom: edge + self.px(2 * PAD) + self.px(ROW) * rows.len() as i32,
        };
        let size = SIZE {
            cx: card.right + edge,
            cy: card.bottom + edge,
        };
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size.cx,
                biHeight: -size.cy,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let dc = CreateCompatibleDC(None);
            let mut bits = std::ptr::null_mut();
            let Ok(bitmap) = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)
            else {
                let _ = DeleteDC(dc);
                return;
            };
            let old = SelectObject(dc, bitmap.into());
            theme::fill(dc, &card, theme::PAPER);
            self.draw_rows(dc, &card, &rows);
            let _ = GdiFlush();
            let count = (size.cx * size.cy) as usize;
            let pixels = std::slice::from_raw_parts_mut(bits as *mut u32, count);
            cut_out(pixels, size.cx, &card, self.px(RADIUS), edge);
            let at = self.chooser_place(size, edge);
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
                ..Default::default()
            };
            let _ = UpdateLayeredWindow(
                own.window.get(),
                None,
                Some(&at),
                Some(&size),
                Some(dc),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
            SelectObject(dc, old);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(dc);
        }
    }
    // Under the button, but never past the edge of the screen.
    fn chooser_place(&self, size: SIZE, edge: i32) -> POINT {
        let mut area = RECT::default();
        let mut screen = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        unsafe {
            let _ = GetWindowRect(self.button(self.agents.button.get()), &mut area);
            let monitor = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
            let _ = GetMonitorInfoW(monitor, &mut screen);
        }
        let work = screen.rcWork;
        let right = work.right - size.cx + edge;
        let bottom = work.bottom - size.cy + edge;
        POINT {
            x: (area.left - edge).min(right).max(work.left - edge),
            y: (area.bottom + self.px(6) - edge).min(bottom),
        }
    }
    fn draw_rows(&self, dc: HDC, card: &RECT, rows: &[Found]) {
        let icons = self.agents.icons.borrow();
        for (i, agent) in rows.iter().enumerate() {
            let top = card.top + self.px(PAD) + self.px(ROW) * i as i32;
            let area = RECT {
                left: card.left + self.px(PAD),
                top,
                right: card.right - self.px(PAD),
                bottom: top + self.px(ROW),
            };
            if i == self.agents.chosen.get() {
                theme::shape(dc, &area, self.px(6), theme::CHOSEN, theme::PAPER);
            }
            let size = self.px(PICTURE);
            if let Some((_, picture)) = icons.iter().find(|(name, _)| *name == agent.scheme) {
                let (x, y) = (area.left + self.px(9), top + (self.px(ROW) - size) / 2);
                paste(dc, *picture, x, y, size);
            }
            let text = RECT {
                left: area.left + self.px(42),
                right: area.right - self.px(12),
                ..area
            };
            theme::label(dc, agent.name, &text, self.fonts.ui, theme::INK, DT_LEFT);
            theme::label(
                dc,
                agent.note,
                &text,
                self.fonts.tree,
                theme::MUTED,
                DT_RIGHT,
            );
        }
    }
    #[cfg(test)]
    pub fn chooser_window(&self) -> HWND {
        self.agents.window.get()
    }
    #[cfg(test)]
    pub fn chosen_row(&self) -> usize {
        self.agents.chosen.get()
    }
}

fn paste(dc: HDC, picture: HBITMAP, x: i32, y: i32, size: i32) {
    unsafe {
        let mut info = BITMAP::default();
        let place = (&raw mut info).cast();
        GetObjectW(picture.into(), size_of::<BITMAP>() as i32, Some(place));
        let from = CreateCompatibleDC(Some(dc));
        let old = SelectObject(from, picture.into());
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
            ..Default::default()
        };
        let (w, h) = (info.bmWidth, info.bmHeight);
        let _ = AlphaBlend(dc, x, y, size, size, from, 0, 0, w, h, blend);
        SelectObject(from, old);
        let _ = DeleteDC(from);
    }
}

// How far a point lies outside a rounded rectangle, negative inside.
pub(super) fn distance(x: f32, y: f32, card: &RECT, radius: f32) -> f32 {
    let (w, h) = (card.right - card.left, card.bottom - card.top);
    let across = (x - (card.left + card.right) as f32 / 2.).abs() - w as f32 / 2. + radius;
    let down = (y - (card.top + card.bottom) as f32 / 2.).abs() - h as f32 / 2. + radius;
    across.max(0.).hypot(down.max(0.)) + across.max(down).min(0.) - radius
}
// GDI leaves no opacity behind. The card gets smooth corners and a thin edge,
// and the rest becomes its shadow.
fn cut_out(pixels: &mut [u32], width: i32, card: &RECT, radius: i32, shadow: i32) {
    const INK: [f32; 3] = [0x38 as f32, 0x23 as f32, 0x18 as f32];
    let below = shadow as f32 / 4.;
    for (i, pixel) in pixels.iter_mut().enumerate() {
        let x = (i as i32 % width) as f32 + 0.5;
        let y = (i as i32 / width) as f32 + 0.5;
        let away = distance(x, y, card, radius as f32);
        let cover = (0.5 - away).clamp(0., 1.);
        let line = (away + 1.5).clamp(0., 1.) * 0.16;
        let far = distance(x, y - below, card, radius as f32).max(0.);
        let dark = 0.20 * (1. - far / (shadow as f32 - below)).clamp(0., 1.).powi(2);
        let alpha = cover + dark * (1. - cover);
        let mut out = ((alpha * 255.).round() as u32) << 24;
        for (n, ink) in INK.iter().enumerate() {
            let color = (*pixel >> (8 * n) & 0xff) as f32;
            let color = color + (ink - color) * line;
            let mixed = color * cover + ink * dark * (1. - cover);
            out |= (mixed.round() as u32).min(255) << (8 * n);
        }
        *pixel = out;
    }
}

fn create(owner: HWND) -> Result<HWND> {
    unsafe {
        let instance = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassW(&class);
        let window = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW,
            CLASS,
            w!("Otwórz folder w programie z AI"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            Some(owner),
            None,
            Some(instance),
            None,
        )?;
        theme::at_once(window);
        Ok(window)
    }
}

extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if msg == ICON {
            let (scheme, size, picture) = *Box::from_raw(lp.0 as *mut (&'static str, i32, HBITMAP));
            if let Some(app) = app() {
                app.icon_ready(scheme, size, picture);
            }
            return LRESULT(0);
        }
        let Some(app) = app() else {
            return DefWindowProcW(hwnd, msg, wp, lp);
        };
        match msg {
            WM_CLOSE => app.close_chooser(),
            WM_ACTIVATE if wp.0 & 0xffff == WA_INACTIVE as usize => app.left_chooser(),
            WM_MOUSEMOVE => {
                if let Some(row) = app.row_at(lp) {
                    app.choose_row(row);
                }
            }
            WM_LBUTTONUP => {
                if let Some(row) = app.row_at(lp) {
                    app.start_row(row);
                }
            }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        LRESULT(0)
    }
}
