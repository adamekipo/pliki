use crate::{
    places,
    shell::{PC, take_string},
    theme::{self, Fonts},
};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    env, fs,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::mpsc,
};
pub const RECENT: &str = "Ostatnie";
pub const BRANCH_READY: u32 = WM_APP + 6;
pub const BRANCH_TIMER: usize = 2;
const BATCH: usize = 256;
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        Storage::FileSystem::*,
        UI::{Controls::*, Shell::*, WindowsAndMessaging::*},
    },
    core::{HSTRING, PCWSTR, PWSTR, w},
};

fn letters(mask: u32) -> impl Iterator<Item = String> {
    (b'A'..=b'Z')
        .filter(move |&letter| mask & (1 << (letter - b'A')) != 0)
        .map(|letter| format!("{}:\\", letter as char))
}

fn dropbox() -> Option<String> {
    for var in ["LOCALAPPDATA", "APPDATA"] {
        let Some(dir) = env::var_os(var) else {
            continue;
        };
        let Ok(raw) = fs::read(PathBuf::from(dir).join("Dropbox/info.json")) else {
            continue;
        };
        let Ok(data) = serde_json::from_slice::<serde_json::Value>(&raw) else {
            continue;
        };
        for account in ["personal", "business"] {
            if let Some(path) = data[account]["path"].as_str() {
                return Some(path.into());
            }
        }
    }
    let dir = PathBuf::from(env::var_os("USERPROFILE")?).join("Dropbox");
    dir.is_dir().then(|| dir.to_string_lossy().into_owned())
}

fn send(hwnd: HWND, msg: u32, w: usize, l: isize) -> isize {
    unsafe { SendMessageW(hwnd, msg, Some(WPARAM(w)), Some(LPARAM(l))).0 }
}

pub struct Sidebar {
    pub hwnd: HWND,
    paths: RefCell<Vec<(HTREEITEM, String)>>,
    fav: HTREEITEM,
    fixed: usize,
    drives: HTREEITEM,
    branches: RefCell<HashMap<String, HTREEITEM>>,
    locations: RefCell<HashMap<isize, String>>,
    requested: RefCell<HashSet<isize>>,
    sender: mpsc::Sender<Contents>,
    receiver: mpsc::Receiver<Contents>,
    folder_icon: i32,
}

struct Contents {
    id: isize,
    path: String,
    children: Vec<String>,
    batched: bool,
}

fn key(path: &str) -> String {
    path.trim_end_matches('\\').to_lowercase()
}

fn subfolders(path: &str) -> Vec<String> {
    let Ok(items) = fs::read_dir(path) else {
        return Vec::new();
    };
    items
        .flatten()
        .filter_map(|entry| {
            let flags = entry.metadata().ok()?.file_attributes();
            if flags & FILE_ATTRIBUTE_DIRECTORY.0 == 0
                || flags & (FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0) != 0
            {
                return None;
            }
            entry.path().into_os_string().into_string().ok()
        })
        .collect()
}

impl Sidebar {
    pub fn new(hwnd: HWND, scale: i32) -> Self {
        unsafe {
            let _ = SetWindowTheme(hwnd, w!("Explorer"), PCWSTR::null());
            send(hwnd, TVM_SETBKCOLOR, 0, theme::FROST.0 as isize);
            send(hwnd, TVM_SETTEXTCOLOR, 0, theme::INK.0 as isize);
            send(hwnd, TVM_SETITEMHEIGHT, (32 * scale / 96) as usize, 0);
            let mut info = SHFILEINFOW::default();
            let list = SHGetFileInfoW(
                w!("folder"),
                FILE_ATTRIBUTE_DIRECTORY,
                Some(&mut info),
                size_of::<SHFILEINFOW>() as u32,
                SHGFI_SYSICONINDEX | SHGFI_SMALLICON | SHGFI_USEFILEATTRIBUTES,
            );
            send(hwnd, TVM_SETIMAGELIST, 0, list as isize);
            send(
                hwnd,
                TVM_SETEXTENDEDSTYLE,
                (TVS_EX_DOUBLEBUFFER | TVS_EX_AUTOHSCROLL) as usize,
                (TVS_EX_DOUBLEBUFFER | TVS_EX_AUTOHSCROLL) as isize,
            );
            let (sender, receiver) = mpsc::channel();
            let mut bar = Self {
                hwnd,
                paths: RefCell::default(),
                fav: HTREEITEM(0),
                fixed: 0,
                drives: HTREEITEM(0),
                branches: RefCell::default(),
                locations: RefCell::default(),
                requested: RefCell::default(),
                sender,
                receiver,
                folder_icon: info.iIcon,
            };
            bar.fav = bar.add(TVI_ROOT, "Ulubione", String::new(), SIID_FOLDER);
            bar.add(TVI_ROOT, RECENT, RECENT.into(), SIID_DOCNOASSOC);
            let shortcuts = bar.add(TVI_ROOT, "Foldery", String::new(), SIID_FOLDER);
            for (name, id) in [
                ("Pulpit", FOLDERID_Desktop),
                ("Pobrane", FOLDERID_Downloads),
                ("Dokumenty", FOLDERID_Documents),
                ("Obrazy", FOLDERID_Pictures),
            ] {
                if let Ok(path) = SHGetKnownFolderPath(&id, KF_FLAG_DONT_VERIFY, None) {
                    bar.add(shortcuts, name, take_string(path), SIID_FOLDER);
                }
            }
            if let Some(path) = dropbox() {
                bar.add(shortcuts, "Dropbox", path, SIID_FOLDER);
            }
            send(hwnd, TVM_EXPAND, TVE_EXPAND.0 as usize, shortcuts.0);
            let pc = bar.add(TVI_ROOT, "Dyski", PC.into(), SIID_DESKTOPPC);
            bar.drives = pc;
            for root in letters(GetLogicalDrives()) {
                bar.branch(pc, &root);
            }
            send(hwnd, TVM_EXPAND, TVE_EXPAND.0 as usize, pc.0);
            bar.fixed = bar.paths.borrow().len();
            bar.update_favorites(places::favorites());
            bar
        }
    }

    fn add(&self, parent: HTREEITEM, name: &str, path: String, icon: SHSTOCKICONID) -> HTREEITEM {
        unsafe {
            let mut stock = SHSTOCKICONINFO {
                cbSize: size_of::<SHSTOCKICONINFO>() as u32,
                ..Default::default()
            };
            let _ = SHGetStockIconInfo(icon, SHGSI_SYSICONINDEX, &mut stock);
            let id = self.insert(parent, name, stock.iSysImageIndex, false);
            self.paths.borrow_mut().push((id, path));
            id
        }
    }

    // Draws whole rows. The control keeps geometry, hit testing and keyboard support.
    pub fn draw(&self, event: &NMTVCUSTOMDRAW, fonts: &Fonts, dpi: i32) -> u32 {
        let draw = &event.nmcd;
        if draw.dwDrawStage == CDDS_PREPAINT {
            return CDRF_NOTIFYITEMDRAW;
        }
        if draw.dwDrawStage != CDDS_ITEMPREPAINT || draw.rc.bottom <= draw.rc.top {
            return CDRF_DODEFAULT;
        }
        let px = |n: i32| n * dpi / 96;
        let id = draw.dwItemSpec as isize;
        let parent = send(self.hwnd, TVM_GETNEXTITEM, TVGN_PARENT as usize, id);
        let mut buffer = [0u16; 300];
        let mut item = TVITEMW {
            mask: TVIF_TEXT | TVIF_CHILDREN | TVIF_STATE,
            hItem: HTREEITEM(id),
            stateMask: TREE_VIEW_ITEM_STATE_FLAGS(TVIS_SELECTED.0 | TVIS_EXPANDED.0),
            pszText: PWSTR(buffer.as_mut_ptr()),
            cchTextMax: buffer.len() as i32,
            ..Default::default()
        };
        send(self.hwnd, TVM_GETITEMW, 0, &mut item as *mut _ as isize);
        // TVM_GETITEMRECT receives the item handle in the rectangle itself.
        let mut text = RECT::default();
        unsafe {
            (&mut text as *mut RECT).cast::<isize>().write_unaligned(id);
        }
        send(self.hwnd, TVM_GETITEMRECT, 1, &mut text as *mut _ as isize);
        let selected = item.state.0 & TVIS_SELECTED.0 != 0;
        let has = |flag: NMCUSTOMDRAW_DRAW_STATE_FLAGS| draw.uItemState.0 & flag.0 != 0;
        let dc = draw.hdc;
        theme::fill(dc, &draw.rc, theme::FROST);
        let row = theme::inset(draw.rc, px(8), px(1));
        if selected {
            theme::round(dc, &row, px(7), theme::PAPER);
            if has(CDIS_FOCUS) {
                let ring = theme::inset(row, px(2), px(2));
                theme::round(dc, &ring, px(5), theme::ACCENT);
                let inner = theme::inset(ring, px(1), px(1));
                theme::round(dc, &inner, px(4), theme::PAPER);
            }
        } else if has(CDIS_HOT) {
            theme::round(dc, &row, px(7), theme::HOVER);
        }
        let quiet = if selected {
            theme::ACCENT_INK
        } else {
            theme::MUTED
        };
        let icon_left = text.left - px(23);
        let column = |left: i32, width: i32| RECT {
            left,
            right: left + width,
            ..draw.rc
        };
        if item.cChildren.0 > 0 {
            let open = item.state.0 & TVIS_EXPANDED.0 != 0;
            let arrow = if open { "\u{e70d}" } else { "\u{e76c}" };
            let area = column(icon_left - px(19), px(18));
            theme::label(dc, arrow, &area, fonts.small_icon, quiet, DT_CENTER);
        }
        let root = parent == 0;
        let icon = if root && id == self.fav.0 {
            "\u{e735}"
        } else if root && id == self.drives.0 {
            "\u{e7f4}"
        } else if root && self.paths.borrow().get(1).is_some_and(|(h, _)| h.0 == id) {
            "\u{e81c}"
        } else if parent == self.drives.0 {
            "\u{eda2}"
        } else {
            ""
        };
        let icon_color = if selected {
            theme::ACCENT_INK
        } else if root || parent == self.drives.0 {
            theme::MUTED
        } else {
            theme::FOLDER
        };
        let area = column(icon_left, px(18));
        if icon.is_empty() {
            let back = if selected {
                theme::PAPER
            } else if has(CDIS_HOT) {
                theme::HOVER
            } else {
                theme::FROST
            };
            theme::folder(dc, &area, dpi, icon_color, back);
        } else {
            theme::label(dc, icon, &area, fonts.icon, icon_color, DT_CENTER);
        }
        let end = buffer.iter().position(|c| *c == 0).unwrap_or(0);
        theme::label(
            dc,
            &String::from_utf16_lossy(&buffer[..end]),
            &RECT {
                left: text.left + px(4),
                right: row.right - px(6),
                ..draw.rc
            },
            if root { fonts.group } else { fonts.tree },
            if selected {
                theme::ACCENT_INK
            } else {
                theme::INK
            },
            DT_LEFT,
        );
        CDRF_SKIPDEFAULT
    }

    fn insert(&self, parent: HTREEITEM, name: &str, icon: i32, expandable: bool) -> HTREEITEM {
        let text = HSTRING::from(name);
        let mut item = TVITEMW {
            mask: TVIF_TEXT | TVIF_IMAGE | TVIF_SELECTEDIMAGE,
            pszText: PWSTR(text.as_ptr().cast_mut()),
            iImage: icon,
            iSelectedImage: icon,
            ..Default::default()
        };
        if expandable {
            item.mask |= TVIF_CHILDREN;
            item.cChildren = TVITEMEXW_CHILDREN(1);
        }
        if parent == TVI_ROOT {
            item.mask |= TVIF_STATE;
            item.state = TVIS_BOLD;
            item.stateMask = TVIS_BOLD;
        }
        let insert = TVINSERTSTRUCTW {
            hParent: parent,
            // TVI_LAST walks all existing siblings for each insertion.
            hInsertAfter: if expandable && parent != self.drives {
                TVI_FIRST
            } else {
                TVI_LAST
            },
            Anonymous: TVINSERTSTRUCTW_0 { item },
        };
        HTREEITEM(send(
            self.hwnd,
            TVM_INSERTITEMW,
            0,
            &insert as *const _ as isize,
        ))
    }

    fn branch(&self, parent: HTREEITEM, path: &str) -> HTREEITEM {
        let normalized = key(path);
        if let Some(id) = self.branches.borrow().get(&normalized) {
            return *id;
        }
        let id = if parent == self.drives {
            let mut stock = SHSTOCKICONINFO {
                cbSize: size_of::<SHSTOCKICONINFO>() as u32,
                ..Default::default()
            };
            unsafe {
                let _ = SHGetStockIconInfo(SIID_DRIVEFIXED, SHGSI_SYSICONINDEX, &mut stock);
            }
            self.insert(
                parent,
                &format!("Dysk {}", path.trim_end_matches('\\')),
                stock.iSysImageIndex,
                true,
            )
        } else {
            self.insert(parent, places::label(path), self.folder_icon, true)
        };
        self.branches.borrow_mut().insert(normalized, id);
        self.locations.borrow_mut().insert(id.0, path.into());
        id
    }

    pub fn expand(&self, item: HTREEITEM) {
        let Some(path) = self.locations.borrow().get(&item.0).cloned() else {
            return;
        };
        if !self.requested.borrow_mut().insert(item.0) {
            return;
        }
        let sender = self.sender.clone();
        let parent = unsafe { GetParent(self.hwnd) }.unwrap_or_default().0 as usize;
        std::thread::spawn(move || {
            let mut children = subfolders(&path);
            let batched = children.len() > BATCH;
            if batched {
                children.sort_by_cached_key(|path| places::label(path).to_lowercase());
            }
            if sender
                .send(Contents {
                    id: item.0,
                    path,
                    children,
                    batched,
                })
                .is_ok()
            {
                unsafe {
                    let _ = PostMessageW(
                        Some(HWND(parent as *mut _)),
                        BRANCH_READY,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            }
        });
    }

    pub fn ready(&self, window: HWND) {
        while let Ok(Contents {
            id,
            path,
            mut children,
            batched,
        }) = self.receiver.try_recv()
        {
            if self.locations.borrow().get(&id) != Some(&path) {
                continue;
            }
            let parent = HTREEITEM(id);
            send(self.hwnd, WM_SETREDRAW, 0, 0);
            // Insert a bounded number per turn so input and paints can run
            // between batches, even for thousands of sibling directories.
            let start = children.len().saturating_sub(BATCH);
            for child in children.drain(start..).rev() {
                self.branch(parent, &child);
            }
            if !batched {
                send(self.hwnd, TVM_SORTCHILDREN, 0, id);
            }
            let has_children = send(self.hwnd, TVM_GETNEXTITEM, TVGN_CHILD as usize, id) != 0;
            let item = TVITEMW {
                mask: TVIF_CHILDREN,
                hItem: parent,
                cChildren: TVITEMEXW_CHILDREN(has_children as i32),
                ..Default::default()
            };
            send(self.hwnd, TVM_SETITEMW, 0, &item as *const _ as isize);
            let current = send(self.hwnd, TVM_GETNEXTITEM, TVGN_CARET as usize, 0);
            if has_children && current == id {
                send(self.hwnd, TVM_EXPAND, TVE_EXPAND.0 as usize, id);
            }
            send(self.hwnd, WM_SETREDRAW, 1, 0);
            if current != 0 {
                send(self.hwnd, TVM_ENSUREVISIBLE, 0, current);
            }
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, true);
            }
            if !children.is_empty() {
                let _ = self.sender.send(Contents {
                    id,
                    path,
                    children,
                    batched,
                });
                unsafe {
                    SetTimer(Some(window), BRANCH_TIMER, 10, None);
                }
                break;
            }
        }
    }
    pub fn refresh(&self, path: &str) {
        send(self.hwnd, WM_SETREDRAW, 0, 0);
        loop {
            let child = send(
                self.hwnd,
                TVM_GETNEXTITEM,
                TVGN_CHILD as usize,
                self.drives.0,
            );
            if child == 0 {
                break;
            }
            send(self.hwnd, TVM_DELETEITEM, 0, child);
        }
        self.locations.borrow_mut().clear();
        self.branches.borrow_mut().clear();
        self.requested.borrow_mut().clear();
        for root in letters(unsafe { GetLogicalDrives() }) {
            self.branch(self.drives, &root);
        }
        send(self.hwnd, TVM_EXPAND, TVE_EXPAND.0 as usize, self.drives.0);
        send(self.hwnd, WM_SETREDRAW, 1, 0);
        self.mark(path);
    }
    pub fn update_favorites(&self, paths: Vec<String>) {
        let old = self.paths.borrow_mut().split_off(self.fixed);
        for (h, _) in old {
            send(self.hwnd, TVM_DELETEITEM, 0, h.0);
        }
        for path in paths {
            let label = places::label(&path).to_owned();
            self.add(self.fav, &label, path, SIID_FOLDER);
        }
        send(self.hwnd, TVM_EXPAND, TVE_EXPAND.0 as usize, self.fav.0);
    }
    pub fn pinned(&self, path: &str) -> bool {
        self.paths.borrow()[self.fixed..]
            .iter()
            .any(|(_, p)| places::same(p, path))
    }
    pub fn selected(&self) -> Option<String> {
        let id = send(self.hwnd, TVM_GETNEXTITEM, TVGN_CARET as usize, 0);
        if let Some(path) = self.locations.borrow().get(&id) {
            return Some(path.clone());
        }
        self.paths
            .borrow()
            .iter()
            .find(|(h, p)| h.0 == id && !p.is_empty())
            .map(|(_, p)| p.clone())
    }
    #[cfg(test)]
    pub fn expanded(&self, path: &str) -> bool {
        let Some(id) = self.branches.borrow().get(&key(path)).copied() else {
            return false;
        };
        send(
            self.hwnd,
            TVM_GETITEMSTATE,
            id.0 as usize,
            TVIS_EXPANDED.0 as isize,
        ) & TVIS_EXPANDED.0 as isize
            != 0
    }
    pub fn mark(&self, path: &str) {
        let location = Path::new(path);
        if location.is_absolute() {
            let mut chain = location.ancestors().collect::<Vec<_>>();
            chain.reverse();
            let mut parent = self.drives;
            for part in chain {
                let id = self.branch(parent, &part.to_string_lossy());
                send(self.hwnd, TVM_EXPAND, TVE_EXPAND.0 as usize, parent.0);
                parent = id;
            }
            self.expand(parent);
            send(self.hwnd, TVM_EXPAND, TVE_EXPAND.0 as usize, parent.0);
            send(self.hwnd, TVM_SELECTITEM, TVGN_CARET as usize, parent.0);
            send(self.hwnd, TVM_ENSUREVISIBLE, 0, parent.0);
            return;
        }
        let item = self
            .paths
            .borrow()
            .iter()
            .rev()
            .find(|(_, p)| !p.is_empty() && places::same(p, path))
            .map_or(0, |(h, _)| h.0);
        send(self.hwnd, TVM_SELECTITEM, TVGN_CARET as usize, item);
    }
}

#[test]
fn drive_mask_uses_only_present_letters() {
    assert_eq!(letters(0).count(), 0);
    assert_eq!(
        letters(0b10100 | (1 << 25)).collect::<Vec<_>>(),
        [r"C:\", r"E:\", r"Z:\"]
    );
}
