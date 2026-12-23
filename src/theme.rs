// Palette, fonts and the few drawing primitives shared by all custom-drawn parts.
use std::cell::RefCell;
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Gdi::*, GdiPlus::*},
    },
    core::{PCWSTR, w},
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
pub const ACCENT: COLORREF = rgb(0x2f5bd0);
pub const FOLDER: COLORREF = rgb(0x5b7fdc);
pub const ACCENT_INK: COLORREF = rgb(0x1f47b0);
pub const CLOSE: COLORREF = rgb(0xc42b1c);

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
pub fn round(dc: HDC, rect: &RECT, radius: i32, color: COLORREF) {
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
    let mut rect = *rect;
    unsafe {
        let old = SelectObject(dc, font.into());
        SetTextColor(dc, color);
        SetBkMode(dc, TRANSPARENT);
        DrawTextW(
            dc,
            &mut text.encode_utf16().collect::<Vec<_>>(),
            &mut rect,
            align | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        SelectObject(dc, old);
    }
}

thread_local! {
    // One small picture per color pair. Starting GDI+ for every row is slow.
    static FOLDERS: RefCell<Vec<(u32, u32, HDC)>> = const { RefCell::new(Vec::new()) };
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
        let picture = unsafe {
            let picture = CreateCompatibleDC(Some(dc));
            SelectObject(picture, CreateCompatibleBitmap(dc, w, h).into());
            picture
        };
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
