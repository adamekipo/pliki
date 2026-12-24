// Palette, fonts and the few drawing primitives shared by all custom-drawn parts.
use std::cell::RefCell;
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*, GdiPlus::*},
    },
    core::{BOOL, PCWSTR, w},
};

const fn rgb(hex: u32) -> COLORREF {
    COLORREF((hex & 0xff) << 16 | hex & 0xff00 | hex >> 16)
}

// Contrast on both FROST and PAPER: INK and MUTED exceed 4.5:1.
pub const FROST: COLORREF = rgb(0xe9eef6);
pub const PAPER: COLORREF = rgb(0xffffff);
pub const INK: COLORREF = rgb(0x182338);
pub const MUTED: COLORREF = rgb(0x55627a);
pub const DISABLED: COLORREF = rgb(0xa8b3c6);
pub const HOVER: COLORREF = rgb(0xd9e2f1);
pub const PRESSED: COLORREF = rgb(0xc5d2ea);
// A selected row while the list has the keyboard.
pub const CHOSEN: COLORREF = rgb(0xd5e1fb);
pub const ACCENT: COLORREF = rgb(0x2f5bd0);
pub const FOLDER: COLORREF = rgb(0x5b7fdc);
pub const ACCENT_INK: COLORREF = rgb(0x1f47b0);
pub const CLOSE: COLORREF = rgb(0xc42b1c);

// Windows fades a new window in for a quarter of a second, which is longer than
// opening the folder in it. Here it appears, minimizes and closes at once.
pub fn at_once(hwnd: HWND) {
    let yes = BOOL::from(true);
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_TRANSITIONS_FORCEDISABLED,
            &raw const yes as *const _,
            size_of::<BOOL>() as u32,
        );
    }
}

// Hides a window that stays ready. Showing a hidden window the usual way makes
// Windows wait now and then, even for half a second.
pub fn cloak(hwnd: HWND, on: bool) {
    let on = BOOL::from(on);
    unsafe {
        let place = (&raw const on).cast();
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_CLOAK, place, size_of::<BOOL>() as u32);
    }
}

pub struct Fonts {
    pub ui: HFONT,
    pub strong: HFONT,
    pub title: HFONT,
    pub tree: HFONT,
    pub group: HFONT,
    pub icon: HFONT,
    pub small_icon: HFONT,
}
impl Fonts {
    pub fn new(dpi: i32) -> Self {
        let make = |face: PCWSTR, pixels: i32, weight: i32, quality| unsafe {
            CreateFontW(
                -pixels * dpi / 96,
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                quality,
                0,
                face,
            )
        };
        let (text, icon) = (w!("Segoe UI"), w!("Segoe MDL2 Assets"));
        Self {
            ui: make(text, 14, 400, CLEARTYPE_QUALITY),
            strong: make(text, 16, 600, CLEARTYPE_QUALITY),
            title: make(text, 20, 600, CLEARTYPE_QUALITY),
            tree: make(text, 13, 400, CLEARTYPE_QUALITY),
            group: make(text, 13, 600, CLEARTYPE_QUALITY),
            icon: make(icon, 15, 400, ANTIALIASED_QUALITY),
            small_icon: make(icon, 10, 400, CLEARTYPE_QUALITY),
        }
    }
}
impl Drop for Fonts {
    fn drop(&mut self) {
        for font in [
            self.ui,
            self.strong,
            self.title,
            self.tree,
            self.group,
            self.icon,
            self.small_icon,
        ] {
            unsafe {
                let _ = DeleteObject(font.into());
            }
        }
    }
}

pub fn start() {
    let input = GdiplusStartupInput {
        GdiplusVersion: 1,
        ..Default::default()
    };
    // Kept for the lifetime of the process, which releases it on exit.
    unsafe {
        GdiplusStartup(&mut 0, &input, std::ptr::null_mut());
    }
}

pub fn fill(dc: HDC, rect: &RECT, color: COLORREF) {
    unsafe {
        SetDCBrushColor(dc, color);
        FillRect(dc, rect, HBRUSH(GetStockObject(DC_BRUSH).0));
    }
}

pub fn inset(rect: RECT, x: i32, y: i32) -> RECT {
    RECT {
        left: rect.left + x,
        top: rect.top + y,
        right: rect.right - x,
        bottom: rect.bottom - y,
    }
}

// GDI cannot antialias curves, hence GDI+ for rounded shapes only.
fn round(dc: HDC, rect: &RECT, radius: i32, color: COLORREF) {
    let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
    if w <= 0 || h <= 0 {
        return;
    }
    let d = (radius * 2).min(w).min(h);
    let bgr = color.0;
    let argb = 0xff000000 | (bgr & 0xff) << 16 | bgr & 0xff00 | bgr >> 16;
    unsafe {
        let mut graphics = std::ptr::null_mut();
        let mut brush = std::ptr::null_mut();
        let mut path = std::ptr::null_mut();
        GdipCreateFromHDC(dc, &mut graphics);
        GdipCreateSolidFill(argb, &mut brush);
        GdipCreatePath(FillModeAlternate, &mut path);
        if !graphics.is_null() && !brush.is_null() && !path.is_null() {
            GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
            GdipSetPixelOffsetMode(graphics, PixelOffsetModeHalf);
            for (x, y, angle) in [
                (rect.left, rect.top, 180.),
                (rect.right - d, rect.top, 270.),
                (rect.right - d, rect.bottom - d, 0.),
                (rect.left, rect.bottom - d, 90.),
            ] {
                GdipAddPathArcI(path, x, y, d, d, angle, 90.);
            }
            GdipClosePathFigure(path);
            GdipFillPath(graphics, brush.cast(), path);
        }
        GdipDeletePath(path);
        GdipDeleteBrush(brush.cast());
        GdipDeleteGraphics(graphics);
    }
}

pub fn label(
    dc: HDC,
    text: &str,
    rect: &RECT,
    font: HFONT,
    color: COLORREF,
    align: DRAW_TEXT_FORMAT,
) {
    let width = rect.right - rect.left;
    // DrawTextW reads memory even for an empty text, and crashes.
    if text.is_empty() || width <= 0 {
        return;
    }
    let mut units: Vec<u16> = text.encode_utf16().collect();
    unsafe {
        let old = SelectObject(dc, font.into());
        SetTextColor(dc, color);
        SetBkMode(dc, TRANSPARENT);
        let mut size = SIZE::default();
        let measured = GetTextExtentPoint32W(dc, &units, &mut size).as_bool();
        if measured && size.cx <= width {
            // Several times faster than DrawTextW, and most texts do fit.
            let left = match align {
                DT_RIGHT => rect.right - size.cx,
                DT_CENTER => rect.left + (width - size.cx) / 2,
                _ => rect.left,
            };
            let top = rect.top + (rect.bottom - rect.top - size.cy) / 2;
            let count = units.len() as u32;
            let _ = ExtTextOutW(
                dc,
                left,
                top,
                ETO_OPTIONS(0),
                None,
                PCWSTR(units.as_ptr()),
                count,
                None,
            );
        } else {
            let mut rect = *rect;
            DrawTextW(
                dc,
                &mut units,
                &mut rect,
                align | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        }
        SelectObject(dc, old);
    }
}

// Radius, color, background and edge of ready corners.
type Corner = (i32, u32, u32, i32, HDC);
thread_local! {
    // Small ready pictures. Starting GDI+ for every row or button is slow.
    static FOLDERS: RefCell<Vec<(u32, u32, HDC)>> = const { RefCell::new(Vec::new()) };
    static CORNERS: RefCell<Vec<Corner>> = const { RefCell::new(Vec::new()) };
}

fn canvas(dc: HDC, w: i32, h: i32) -> HDC {
    unsafe {
        let picture = CreateCompatibleDC(Some(dc));
        SelectObject(picture, CreateCompatibleBitmap(dc, w, h).into());
        picture
    }
}

// A rounded rectangle on a plain background: four ready corners and plain fills.
pub fn shape(dc: HDC, rect: &RECT, radius: i32, color: COLORREF, back: COLORREF) {
    plate(dc, rect, radius, color, back, 0);
}
// The same with an accent edge of that many pixels.
pub fn framed(dc: HDC, rect: &RECT, radius: i32, color: COLORREF, back: COLORREF, edge: i32) {
    plate(dc, rect, radius, color, back, edge);
    let (r, all) = (radius, *rect);
    let across = inset(all, r, 0);
    let down = inset(all, 0, r);
    for side in [
        RECT {
            bottom: all.top + edge,
            ..across
        },
        RECT {
            top: all.bottom - edge,
            ..across
        },
        RECT {
            right: all.left + edge,
            ..down
        },
        RECT {
            left: all.right - edge,
            ..down
        },
    ] {
        fill(dc, &side, ACCENT);
    }
}
fn plate(dc: HDC, rect: &RECT, radius: i32, color: COLORREF, back: COLORREF, edge: i32) {
    let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
    let r = radius.min(w / 2).min(h / 2);
    if r <= 0 {
        fill(dc, rect, color);
        return;
    }
    let disc = CORNERS.with_borrow_mut(|all| {
        let known = all
            .iter()
            .find(|(n, c, b, e, _)| (*n, *c, *b, *e) == (r, color.0, back.0, edge));
        if let Some((.., picture)) = known {
            return *picture;
        }
        let picture = canvas(dc, 2 * r, 2 * r);
        let area = RECT {
            left: 0,
            top: 0,
            right: 2 * r,
            bottom: 2 * r,
        };
        fill(picture, &area, back);
        if edge > 0 {
            round(picture, &area, r, ACCENT);
        }
        round(picture, &inset(area, edge, edge), r - edge, color);
        all.push((r, color.0, back.0, edge, picture));
        picture
    });
    fill(dc, &inset(*rect, r, 0), color);
    for (left, x) in [(rect.left, 0), (rect.right - r, r)] {
        let side = RECT {
            left,
            top: rect.top + r,
            right: left + r,
            bottom: rect.bottom - r,
        };
        fill(dc, &side, color);
        for (top, y) in [(rect.top, 0), (rect.bottom - r, r)] {
            unsafe {
                let _ = BitBlt(dc, left, top, r, r, Some(disc), x, y, SRCCOPY);
            }
        }
    }
}

// The folder in Segoe MDL2 Assets reads as a sheet of paper at this size.
pub fn folder(dc: HDC, area: &RECT, dpi: i32, color: COLORREF, back: COLORREF) {
    let px = |n: i32| n * dpi / 96;
    let (w, h) = (px(16), px(13));
    let cached = FOLDERS.with_borrow_mut(|all| {
        if let Some((.., picture)) = all.iter().find(|(c, b, _)| (*c, *b) == (color.0, back.0)) {
            return *picture;
        }
        let rect = |top, right, bottom| RECT {
            left: 0,
            top,
            right,
            bottom,
        };
        let picture = canvas(dc, w, h);
        fill(picture, &rect(0, w, h), back);
        round(picture, &rect(0, px(8), px(7)), px(2), color);
        round(picture, &rect(px(2), w, h), px(2), color);
        all.push((color.0, back.0, picture));
        picture
    });
    let left = (area.left + area.right - w) / 2;
    let top = (area.top + area.bottom - h) / 2;
    unsafe {
        let _ = BitBlt(dc, left, top, w, h, Some(cached), 0, 0, SRCCOPY);
    }
}
