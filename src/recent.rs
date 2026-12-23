use crate::{
    client, focus,
    places::{self, Row},
    theme,
};
use std::{
    cell::{Cell, RefCell},
    path::Path,
    sync::mpsc,
};
use windows::{
    Win32::{
        Foundation::*,
        Storage::FileSystem::*,
        System::{Com::*, Time::FileTimeToSystemTime},
        UI::{Controls::*, Shell::*, WindowsAndMessaging::*},
    },
    core::{HSTRING, PCWSTR, PWSTR, w},
};

pub const LOADED: u32 = WM_APP + 4;

fn date(ms: u64) -> String {
    let ticks = ms.saturating_mul(10000).saturating_add(116444736000000000);
    let stamp = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut local = FILETIME::default();
    let mut date = SYSTEMTIME::default();
    unsafe {
        if FileTimeToLocalFileTime(&stamp, &mut local).is_err()
            || FileTimeToSystemTime(&local, &mut date).is_err()
        {
            return String::new();
        }
    }
    format!(
        "{:02}.{:02}.{}  {:02}:{:02}",
        date.wDay, date.wMonth, date.wYear, date.wHour, date.wMinute
    )
}

fn send(hwnd: HWND, msg: u32, w: usize, l: isize) -> isize {
    unsafe { SendMessageW(hwnd, msg, Some(WPARAM(w)), Some(LPARAM(l))).0 }
}

// Resolve icons by extension, so that offline drives never delay the list.
fn icon(path: &str, folder: bool) -> (isize, i32) {
    let mut info = SHFILEINFOW::default();
    let icons = unsafe {
        SHGetFileInfoW(
            &HSTRING::from(path),
            if folder {
                FILE_ATTRIBUTE_DIRECTORY
            } else {
                FILE_ATTRIBUTE_NORMAL
            },
            Some(&mut info),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_SYSICONINDEX | SHGFI_SMALLICON | SHGFI_USEFILEATTRIBUTES,
        )
    };
    (icons as isize, info.iIcon)
}

#[derive(Default)]
pub struct Recent {
    pub hwnd: HWND,
    pub active: Cell<bool>,
    rows: RefCell<Vec<Row>>,
    pending: RefCell<Option<mpsc::Receiver<Vec<Row>>>>,
}

impl Recent {
    pub fn new(hwnd: HWND, dpi: i32) -> Self {
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
            let _ = SetWindowTheme(hwnd, w!("Explorer"), PCWSTR::null());
        }
        send(
            hwnd,
            LVM_SETEXTENDEDLISTVIEWSTYLE,
            0,
            (LVS_EX_DOUBLEBUFFER | LVS_EX_FULLROWSELECT) as isize,
        );
        send(hwnd, LVM_SETTEXTCOLOR, 0, theme::INK.0 as isize);
        for (i, (caption, width)) in [
            ("Nazwa", 260),
            ("Ostatnio używane", 175),
            ("Lokalizacja", 440),
        ]
        .iter()
        .enumerate()
        {
            let text = HSTRING::from(*caption);
            let col = LVCOLUMNW {
                mask: LVCF_WIDTH | LVCF_TEXT,
                cx: width * dpi / 96,
                pszText: PWSTR(text.as_ptr().cast_mut()),
                ..Default::default()
            };
            send(hwnd, LVM_INSERTCOLUMNW, i, &col as *const _ as isize);
        }
        Self {
            hwnd,
            ..Default::default()
        }
    }
    // The path column takes the space left by the other two.
    pub fn fit(&self, dpi: i32) {
        let used =
            send(self.hwnd, LVM_GETCOLUMNWIDTH, 0, 0) + send(self.hwnd, LVM_GETCOLUMNWIDTH, 1, 0);
        let bar = unsafe { GetSystemMetrics(SM_CXVSCROLL) };
        let rest = (client(self.hwnd).right - used as i32 - bar).max(160 * dpi / 96);
        send(self.hwnd, LVM_SETCOLUMNWIDTH, 2, rest as isize);
    }
    pub fn show(&self, parent: HWND) {
        self.active.set(true);
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOP),
                0,
                0,
                0,
                0,
                SWP_SHOWWINDOW | SWP_NOMOVE | SWP_NOSIZE,
            );
        }
        focus(self.hwnd);
        self.refresh(parent);
    }
    pub fn refresh(&self, parent: HWND) {
        if self.pending.borrow().is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        *self.pending.borrow_mut() = Some(rx);
        let id = parent.0 as usize;
        std::thread::spawn(move || unsafe {
            let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
            let rows = places::recent();
            if init {
                CoUninitialize();
            }
            if tx.send(rows).is_ok() {
                let _ = PostMessageW(Some(HWND(id as *mut _)), LOADED, WPARAM(0), LPARAM(0));
            }
        });
    }
    pub fn hide(&self) {
        if self.active.replace(false) {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
    }
    pub fn selected(&self) -> Option<(String, bool)> {
        let i = send(
            self.hwnd,
            LVM_GETNEXTITEM,
            usize::MAX,
            LVNI_SELECTED as isize,
        ) as usize;
        self.rows
            .borrow()
            .get(i)
            .map(|row| (row.path.clone(), row.folder))
    }
    pub fn loaded(&self) {
        let Some(rx) = self.pending.take() else {
            return;
        };
        let Ok(rows) = rx.try_recv() else { return };
        let selected = self.selected();
        let index = rows
            .iter()
            .position(|row| {
                selected
                    .as_ref()
                    .is_some_and(|(path, _)| places::same(path, &row.path))
            })
            .unwrap_or(0);
        send(self.hwnd, WM_SETREDRAW, 0, 0);
        send(self.hwnd, LVM_DELETEALLITEMS, 0, 0);
        for (i, row) in rows.iter().enumerate() {
            let parent = Path::new(&row.path)
                .parent()
                .and_then(Path::to_str)
                .unwrap_or_default();
            let name = places::label(&row.path);
            let (icons, icon) = icon(&row.path, row.folder);
            send(self.hwnd, LVM_SETIMAGELIST, LVSIL_SMALL as usize, icons);
            for (j, s) in [name.to_owned(), date(row.time), parent.to_owned()]
                .into_iter()
                .enumerate()
            {
                let text = HSTRING::from(s.as_str());
                let item = LVITEMW {
                    mask: if j == 0 {
                        LVIF_TEXT | LVIF_IMAGE
                    } else {
                        LVIF_TEXT
                    },
                    iImage: icon,
                    iItem: i as i32,
                    iSubItem: j as i32,
                    pszText: PWSTR(text.as_ptr().cast_mut()),
                    ..Default::default()
                };
                send(
                    self.hwnd,
                    if j == 0 {
                        LVM_INSERTITEMW
                    } else {
                        LVM_SETITEMW
                    },
                    0,
                    &item as *const _ as isize,
                );
            }
        }
        *self.rows.borrow_mut() = rows;
        let flags = LIST_VIEW_ITEM_STATE_FLAGS(LVIS_SELECTED.0 | LVIS_FOCUSED.0);
        let state = LVITEMW {
            stateMask: flags,
            state: flags,
            ..Default::default()
        };
        send(
            self.hwnd,
            LVM_SETITEMSTATE,
            index,
            &state as *const _ as isize,
        );
        send(self.hwnd, WM_SETREDRAW, 1, 0);
        if !self.active.get() {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(self.hwnd), None, true);
        }
    }
}
