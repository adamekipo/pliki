// The address as folders to click. The text field takes its place only for
// typing, after a click beside them or Ctrl+L.
use crate::{App, INSIDE, client, disk::PC, theme};
use std::{
    cell::{Cell, RefCell},
    path::Path,
};
use windows::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

const PAD: i32 = 6;
// Between two folders.
const GAP: i32 = 12;
// Always left beside the folders, for a click that starts typing.
const FREE: i32 = 48;

struct Crumb {
    name: String,
    path: String,
    area: RECT,
}
#[derive(Default)]
pub struct Bar {
    // What the crumbs were made for: the folder and the place.
    made: RefCell<(String, RECT)>,
    crumbs: RefCell<Vec<Crumb>>,
    hover: Cell<Option<usize>>,
    pressed: Cell<Option<usize>>,
}

// Names and paths from the top down to this folder.
fn split(path: &str) -> Vec<(String, String)> {
    if !Path::new(path).is_absolute() {
        return vec![(path.into(), path.into())];
    }
    let above = Path::new(path).ancestors().filter_map(Path::to_str);
    let mut all: Vec<(String, String)> = above
        .map(|path| {
            let name = Path::new(path).file_name().and_then(|name| name.to_str());
            let name = name.unwrap_or(path.trim_end_matches('\\'));
            (name.into(), path.into())
        })
        .collect();
    if path.as_bytes().get(1) == Some(&b':') {
        all.push((PC.into(), PC.into()));
    }
    all.reverse();
    all
}
// How many of the first names must go for the rest to fit. The last stays.
fn hidden(widths: &[i32], gap: i32, more: i32, room: i32) -> usize {
    let from = |first: usize| {
        let names = &widths[first..];
        names.iter().sum::<i32>() + gap * (names.len() as i32 - 1)
    };
    if from(0) <= room {
        return 0;
    }
    let last = widths.len() - 1;
    (1..last)
        .find(|first| more + gap + from(*first) <= room)
        .unwrap_or(last)
}

impl App {
    fn crumb_room(&self) -> RECT {
        let address = self.areas().address;
        let tools = self.px(34 * INSIDE.len() as i32 + 12);
        RECT {
            left: address.left + self.px(12 - PAD),
            top: address.top + self.px(4),
            right: address.right - tools,
            bottom: address.bottom - self.px(4),
        }
    }
    fn make_crumbs(&self, dc: HDC) {
        let (path, room) = (self.list().path(), self.crumb_room());
        if path.is_empty() || *self.crumbs.made.borrow() == (path.clone(), room) {
            return;
        }
        let mut parts = split(&path);
        let width = |name: &str| unsafe {
            let units: Vec<u16> = name.encode_utf16().collect();
            let mut size = SIZE::default();
            let _ = GetTextExtentPoint32W(dc, &units, &mut size);
            size.cx + 2 * self.px(PAD)
        };
        let old = unsafe { SelectObject(dc, self.fonts.ui.into()) };
        let mut widths: Vec<i32> = parts.iter().map(|(name, _)| width(name)).collect();
        let more = width("…");
        unsafe { SelectObject(dc, old) };
        let gap = self.px(GAP);
        let end = room.right - self.px(FREE);
        let gone = hidden(&widths, gap, more, end - room.left);
        if gone > 0 {
            // Stands for the nearest folder that did not fit.
            parts.drain(..gone - 1);
            widths.drain(..gone - 1);
            (parts[0].0, widths[0]) = ("…".into(), more);
        }
        let mut left = room.left;
        let crumbs = parts.into_iter().zip(widths).map(|((name, path), width)| {
            let right = (left + width).min(end);
            let area = RECT {
                left,
                right,
                ..room
            };
            left = right + gap;
            Crumb { name, path, area }
        });
        *self.crumbs.crumbs.borrow_mut() = crumbs.collect();
        self.crumbs.hover.set(None);
        self.crumbs.pressed.set(None);
        *self.crumbs.made.borrow_mut() = (path, room);
    }
    pub fn typing(&self) -> bool {
        // Its own state, so that a window not shown yet counts too.
        unsafe { GetWindowLongPtrW(self.edit, GWL_STYLE) as u32 & WS_VISIBLE.0 != 0 }
    }
    pub fn paint_crumbs(&self, dc: HDC) {
        if self.typing() {
            return;
        }
        self.make_crumbs(dc);
        let crumbs = self.crumbs.crumbs.borrow();
        for (i, crumb) in crumbs.iter().enumerate() {
            let area = &crumb.area;
            if self.crumbs.hover.get() == Some(i) {
                theme::shape(dc, area, self.px(5), theme::HOVER, theme::PAPER);
            }
            let last = i + 1 == crumbs.len();
            let ink = if last || self.crumbs.hover.get() == Some(i) {
                theme::INK
            } else {
                theme::MUTED
            };
            let text = theme::inset(*area, self.px(PAD), 0);
            theme::label(dc, &crumb.name, &text, self.fonts.ui, ink, DT_LEFT);
            if !last {
                let gap = RECT {
                    left: area.right,
                    right: area.right + self.px(GAP),
                    ..*area
                };
                theme::label(dc, "›", &gap, self.fonts.ui, theme::MUTED, DT_CENTER);
            }
        }
    }
    pub fn repaint_address(&self) {
        unsafe {
            let area = self.areas().address;
            let _ = InvalidateRect(Some(self.hwnd), Some(&area), false);
        }
    }
    fn crumb_at(&self, point: POINT) -> Option<usize> {
        if self.typing() {
            return None;
        }
        let crumbs = self.crumbs.crumbs.borrow();
        let over = |crumb: &Crumb| unsafe { PtInRect(&crumb.area, point) }.as_bool();
        crumbs.iter().position(over)
    }
    pub fn point_crumb(&self, point: Option<POINT>) {
        let now = point.and_then(|point| self.crumb_at(point));
        if self.crumbs.hover.replace(now) != now {
            if now.is_some() {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: self.hwnd,
                    dwHoverTime: 0,
                };
                unsafe {
                    let _ = TrackMouseEvent(&mut track);
                }
            }
            self.repaint_address();
        }
    }
    // A press on the address: on a folder, or beside, where typing starts.
    pub fn press_address(&self, point: POINT) {
        let crumb = self.crumb_at(point);
        self.crumbs.pressed.set(crumb);
        if crumb.is_none() {
            self.type_address();
        }
    }
    pub fn release_address(&self, point: POINT) {
        let pressed = self.crumbs.pressed.take();
        if pressed.is_some() && pressed == self.crumb_at(point) {
            self.open_crumb(point, false);
        }
    }
    pub fn open_crumb(&self, point: POINT, behind: bool) {
        let Some(index) = self.crumb_at(point) else {
            return;
        };
        let path = self.crumbs.crumbs.borrow()[index].path.clone();
        if behind {
            self.open_tab(&path, false);
        } else if path == self.list().path() {
            self.focus_list();
        } else {
            self.list().open(&path);
        }
    }
    // Shows the field with the whole path chosen.
    pub fn type_address(&self) {
        if !self.typing() {
            self.address();
        }
        unsafe {
            let _ = ShowWindow(self.edit, SW_SHOWNA);
        }
        crate::focus(self.edit);
        crate::select_all(self.edit);
        self.repaint_address();
    }
    // The keyboard left the field. When it went to another program or to
    // a message, what was typed waits for it.
    pub fn left_address(&self) {
        unsafe {
            let now = GetFocus();
            if now != self.edit && IsChild(self.hwnd, now).as_bool() {
                let _ = ShowWindow(self.edit, SW_HIDE);
                self.repaint_address();
            }
        }
    }
    // Whether the mouse is where a click starts typing.
    pub fn over_free_address(&self) -> bool {
        let mut point = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut point);
            let _ = ScreenToClient(self.hwnd, &mut point);
            let inside = PtInRect(&client(self.hwnd), point).as_bool();
            inside
                && PtInRect(&self.crumb_room(), point).as_bool()
                && self.crumb_at(point).is_none()
        }
    }
    #[cfg(test)]
    pub fn crumb_points(&self) -> Vec<(String, POINT)> {
        let crumbs = self.crumbs.crumbs.borrow();
        let middle = |crumb: &Crumb| POINT {
            x: (crumb.area.left + crumb.area.right) / 2,
            y: (crumb.area.top + crumb.area.bottom) / 2,
        };
        let all = crumbs.iter();
        all.map(|crumb| (crumb.name.clone(), middle(crumb)))
            .collect()
    }
}

#[test]
fn paths_split_into_folders() {
    use crate::disk::RECENT;
    let names = |path: &str| {
        let parts = split(path).into_iter();
        parts.map(|(name, _)| name).collect::<Vec<_>>()
    };
    assert_eq!(names(r"C:\Zdjęcia\2026"), [PC, "C:", "Zdjęcia", "2026"]);
    assert_eq!(names(r"D:\"), [PC, "D:"]);
    assert_eq!(names(r"\\nas\filmy\a"), [r"\\nas\filmy", "a"]);
    assert_eq!(
        (names(PC), names(RECENT)),
        (vec![PC.into()], vec![RECENT.into()])
    );
    let paths: Vec<_> = split(r"C:\a\b").into_iter().map(|(_, path)| path).collect();
    assert_eq!(paths, [PC, r"C:\", r"C:\a", r"C:\a\b"]);
}
#[test]
fn long_paths_lose_the_first_folders() {
    let widths = [50, 50, 50, 50];
    assert_eq!(hidden(&widths, 10, 20, 230), 0);
    assert_eq!(hidden(&widths, 10, 20, 229), 1);
    assert_eq!(hidden(&widths, 10, 20, 199), 2);
    assert_eq!(hidden(&widths, 10, 20, 30), 3);
    assert_eq!(hidden(&[500], 10, 20, 30), 0);
}
