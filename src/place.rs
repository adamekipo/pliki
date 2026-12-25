// Where the window stood last time, and how wide the tree is.
use crate::{CLASS, client, places};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
};
use windows::Win32::{
    Foundation::*, Graphics::Gdi::*, UI::HiDpi::GetDpiForWindow, UI::WindowsAndMessaging::*,
};

pub const FILE: &str = "window.json";
pub const COLUMNS: &str = "columns.json";
const USUAL: i32 = 256;
const NARROWEST: i32 = 180;
// What the toolbar needs beside the tree.
const REST: i32 = 564;

// Left, top, right, bottom, whether maximized, and the width of the tree.
type Saved = ([i32; 4], bool, i32);

thread_local! {
    static SIDE: Cell<i32> = const { Cell::new(USUAL) };
    // Widths set by hand, at the usual scale, and whether they are new.
    static WIDTHS: RefCell<(HashMap<usize, i32>, bool)> = RefCell::default();
}

fn width(wanted: i32, room: i32) -> i32 {
    wanted.min(room - REST).max(NARROWEST)
}
pub fn side(hwnd: HWND, dpi: i32) -> i32 {
    let room = client(hwnd).right * 96 / dpi;
    width(SIDE.get(), room) * dpi / 96
}
pub fn usual_side() {
    SIDE.set(USUAL);
}
// Whether the tree has a new width.
pub fn set_side(hwnd: HWND, dpi: i32, at: i32) -> bool {
    let before = side(hwnd, dpi);
    let room = client(hwnd).right * 96 / dpi;
    SIDE.set(width(at * 96 / dpi, room));
    side(hwnd, dpi) != before
}

pub fn column(index: usize) -> Option<i32> {
    WIDTHS.with_borrow(|widths| widths.0.get(&index).copied())
}
pub fn set_column(index: usize, width: i32) {
    WIDTHS.with_borrow_mut(|widths| {
        widths.0.insert(index, width.clamp(20, 2000));
        widths.1 = true;
    });
}

pub fn save(hwnd: HWND) {
    WIDTHS.with_borrow_mut(|(widths, new)| {
        if std::mem::take(new)
            && let Ok(bytes) = serde_json::to_vec(widths)
        {
            let _ = places::save(COLUMNS, &bytes);
        }
    });
    let mut now = WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    if unsafe { GetWindowPlacement(hwnd, &mut now) }.is_err() {
        return;
    }
    let full = now.showCmd == SW_SHOWMAXIMIZED.0 as u32
        || now.showCmd == SW_SHOWMINIMIZED.0 as u32 && now.flags.contains(WPF_RESTORETOMAXIMIZED);
    let r = now.rcNormalPosition;
    let saved: Saved = ([r.left, r.top, r.right, r.bottom], full, SIDE.get());
    if let Ok(bytes) = serde_json::to_vec(&saved) {
        let _ = places::save(FILE, &bytes);
    }
}

// Another window that is already open must not be covered exactly.
fn beside_others(hwnd: HWND) -> bool {
    let mut other = HWND::default();
    unsafe {
        while let Ok(next) = FindWindowExW(None, Some(other), CLASS, None) {
            if next != hwnd && IsWindowVisible(next).as_bool() {
                return true;
            }
            other = next;
        }
    }
    false
}

// Puts the window, still hidden, where it was. Tells how to show it.
pub fn restore(hwnd: HWND) -> SHOW_WINDOW_CMD {
    let widths = serde_json::from_slice(&places::load(COLUMNS)).unwrap_or_default();
    WIDTHS.set((widths, false));
    let Ok((at, full, side)) = serde_json::from_slice::<Saved>(&places::load(FILE)) else {
        return SW_SHOWNORMAL;
    };
    SIDE.set(side.clamp(NARROWEST, 2000));
    let [left, top, right, bottom] = at;
    let mut place = RECT {
        left,
        top,
        right,
        bottom,
    };
    let others = beside_others(hwnd);
    unsafe {
        if others {
            let step = 32 * GetDpiForWindow(hwnd) as i32 / 96;
            let _ = OffsetRect(&mut place, step, step);
        }
        // The bar at the top has to be within reach, also after a screen is gone.
        let bar = RECT {
            left: place.left + 100,
            right: place.right - 100,
            bottom: place.top + 40,
            top: place.top + 10,
        };
        let there =
            bar.left < bar.right && !MonitorFromRect(&bar, MONITOR_DEFAULTTONULL).is_invalid();
        if there {
            let _ = SetWindowPlacement(
                hwnd,
                &WINDOWPLACEMENT {
                    length: size_of::<WINDOWPLACEMENT>() as u32,
                    showCmd: SW_HIDE.0 as u32,
                    rcNormalPosition: place,
                    ..Default::default()
                },
            );
        }
    }
    if full && !others {
        SW_SHOWMAXIMIZED
    } else {
        SW_SHOWNORMAL
    }
}

#[test]
fn tree_leaves_room_for_the_toolbar() {
    assert_eq!((width(256, 820), width(256, 1300)), (256, 256));
    assert_eq!((width(900, 1300), width(20, 1300)), (736, NARROWEST));
    assert_eq!(width(500, 820), 256);
}
