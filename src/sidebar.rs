use crate::{
    disk::{PC, RECENT},
    places,
    theme::{self, Fonts},
};
mod sticky;
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    env, fs,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::mpsc,
};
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
    strip: sticky::Strip,
    icon_space: i32,
    // Stay with the open folder, until the user scrolls away from it.
    follow: Cell<bool>,
}

// What drawing a row needs besides the item itself.
struct Look {
    left: i32,
    hot: bool,
    focus: bool,
    arrow: bool,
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
            // Icons are drawn by hand. The empty list only reserves their space.
            let space = ImageList_Create(16 * scale / 96, 16 * scale / 96, ILC_COLOR32, 1, 1);
            send(hwnd, TVM_SETIMAGELIST, 0, space.0);
            send(hwnd, TVM_SETINDENT, (14 * scale / 96) as usize, 0);
            send(
                hwnd,
                TVM_SETEXTENDEDSTYLE,
                (TVS_EX_DOUBLEBUFFER | TVS_EX_AUTOHSCROLL) as usize,
                (TVS_EX_DOUBLEBUFFER | TVS_EX_AUTOHSCROLL) as isize,
            );
            // The tree would otherwise animate its scrolling and hold the window.
            send(hwnd, TVM_SETSCROLLTIME, 0, 0);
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
                strip: sticky::Strip::new(hwnd),
                icon_space: 0,
                follow: Cell::new(true),
            };
            bar.fav = bar.add(TVI_ROOT, "Ulubione", String::new());
            bar.add(TVI_ROOT, RECENT, RECENT.into());
            // Where the control puts the text of an item at the first level.
            // TVM_GETITEMRECT receives the item in the rectangle itself.
            let mut text = RECT::default();
            (&raw mut text).cast::<isize>().write_unaligned(bar.fav.0);
            send(hwnd, TVM_GETITEMRECT, 1, &raw mut text as isize);
            bar.icon_space = text.left - send(hwnd, TVM_GETINDENT, 0, 0) as i32 + 4 * scale / 96;
            let shortcuts = bar.add(TVI_ROOT, "Foldery", String::new());
            for (name, id) in [
                ("Pulpit", FOLDERID_Desktop),
                ("Pobrane", FOLDERID_Downloads),
                ("Dokumenty", FOLDERID_Documents),
                ("Obrazy", FOLDERID_Pictures),
            ] {
                if let Some(path) = places::known(&id) {
                    bar.add(shortcuts, name, path);
                }
            }
            if let Some(path) = dropbox() {
                bar.add(shortcuts, "Dropbox", path);
            }
            send(hwnd, TVM_EXPAND, TVE_EXPAND.0 as usize, shortcuts.0);
            let pc = bar.add(TVI_ROOT, "Dyski", PC.into());
            bar.drives = pc;
            for root in places::drives() {
                bar.branch(pc, &root);
            }
            send(hwnd, TVM_EXPAND, TVE_EXPAND.0 as usize, pc.0);
            bar.fixed = bar.paths.borrow().len();
            bar.update_favorites(places::favorites());
            bar
        }
    }

    fn add(&self, parent: HTREEITEM, name: &str, path: String) -> HTREEITEM {
        let id = self.insert(parent, name, false);
        self.paths.borrow_mut().push((id, path));
        id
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
        let id = draw.dwItemSpec as isize;
        let has = |flag: NMCUSTOMDRAW_DRAW_STATE_FLAGS| draw.uItemState.0 & flag.0 != 0;
        let look = Look {
            left: self.text_left(id) - self.shift(),
            hot: has(CDIS_HOT),
            focus: has(CDIS_FOCUS),
            arrow: true,
        };
        self.row(draw.hdc, draw.rc, id, look, fonts, dpi);
        CDRF_SKIPDEFAULT
    }
    fn text_left(&self, id: isize) -> i32 {
        let level = std::iter::successors(Some(id), |id| {
            let parent = send(self.hwnd, TVM_GETNEXTITEM, TVGN_PARENT as usize, *id);
            (parent != 0).then_some(parent)
        });
        let indent = send(self.hwnd, TVM_GETINDENT, 0, 0) as i32;
        // The arrow takes one level, the icon with its margin the rest.
        level.count() as i32 * indent + self.icon_space
    }
    fn row(&self, dc: HDC, rc: RECT, id: isize, look: Look, fonts: &Fonts, dpi: i32) {
        let px = |n: i32| n * dpi / 96;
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
        let selected = item.state.0 & TVIS_SELECTED.0 != 0;
        theme::fill(dc, &rc, theme::FROST);
        let row = theme::inset(rc, px(8), px(1));
        if selected {
            theme::shape(dc, &row, px(7), theme::PAPER, theme::FROST);
            if look.focus {
                let ring = theme::inset(row, px(2), px(2));
                theme::shape(dc, &ring, px(5), theme::ACCENT, theme::PAPER);
                let inner = theme::inset(ring, px(1), px(1));
                theme::shape(dc, &inner, px(4), theme::PAPER, theme::ACCENT);
            }
        } else if look.hot {
            theme::shape(dc, &row, px(7), theme::HOVER, theme::FROST);
        }
        let quiet = if selected {
            theme::ACCENT_INK
        } else {
            theme::MUTED
        };
        let icon_left = look.left - px(23);
        let column = |left: i32, width: i32| RECT {
            left,
            right: left + width,
            ..rc
        };
        if look.arrow && item.cChildren.0 > 0 {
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
            } else if look.hot {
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
                left: look.left + px(4),
                right: row.right - px(6),
                ..rc
            },
            if root { fonts.group } else { fonts.tree },
            if selected {
                theme::ACCENT_INK
            } else {
                theme::INK
            },
            DT_LEFT,
        );
    }

    fn insert(&self, parent: HTREEITEM, name: &str, expandable: bool) -> HTREEITEM {
        let text = HSTRING::from(name);
        let mut item = TVITEMW {
            mask: TVIF_TEXT,
            pszText: PWSTR(text.as_ptr().cast_mut()),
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
            let name = format!("Dysk {}", path.trim_end_matches('\\'));
            self.insert(parent, &name, true)
        } else {
            self.insert(parent, places::label(path), true)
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
            let current = send(self.hwnd, TVM_GETNEXTITEM, TVGN_CARET as usize, 0);
            let first = send(self.hwnd, TVM_GETNEXTITEM, TVGN_FIRSTVISIBLE as usize, 0);
            let follow = current != 0 && self.follow.get();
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
            if has_children && current == id {
                send(self.hwnd, TVM_EXPAND, TVE_EXPAND.0 as usize, id);
            }
            send(self.hwnd, WM_SETREDRAW, 1, 0);
            if follow {
                send(self.hwnd, TVM_ENSUREVISIBLE, 0, current);
                self.uncover(current);
            } else if first != 0 {
                // The user has scrolled elsewhere, so nothing may move.
                send(self.hwnd, TVM_SELECTITEM, TVGN_FIRSTVISIBLE as usize, first);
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
        for root in places::drives() {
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
            self.add(self.fav, &label, path);
        }
        send(self.hwnd, TVM_EXPAND, TVE_EXPAND.0 as usize, self.fav.0);
    }
    pub fn pinned(&self, path: &str) -> bool {
        self.paths.borrow()[self.fixed..]
            .iter()
            .any(|(_, p)| places::same(p, path))
    }
    // The point as the user sees it, before the picture gets shifted.
    pub fn folder_at(&self, point: POINT) -> Option<String> {
        let mut hit = TVHITTESTINFO {
            pt: POINT {
                x: point.x + self.shift(),
                y: point.y,
            },
            ..Default::default()
        };
        let row = send(self.hwnd, TVM_HITTEST, 0, &mut hit as *mut _ as isize);
        self.path_of(row).filter(|path| !path.is_empty())
    }
    pub fn selected(&self) -> Option<String> {
        self.path_of(send(self.hwnd, TVM_GETNEXTITEM, TVGN_CARET as usize, 0))
    }
    fn path_of(&self, id: isize) -> Option<String> {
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
    fn unfold(&self, id: HTREEITEM) {
        let mask = TVIS_EXPANDED.0 as isize;
        if send(self.hwnd, TVM_GETITEMSTATE, id.0 as usize, mask) & mask == 0 {
            send(self.hwnd, TVM_EXPAND, TVE_EXPAND.0 as usize, id.0);
        }
    }
    pub fn mark(&self, path: &str) {
        self.follow.set(true);
        let location = Path::new(path);
        if location.is_absolute() {
            let mut chain = location.ancestors().collect::<Vec<_>>();
            chain.reverse();
            let mut parent = self.drives;
            // Selecting would otherwise scroll smoothly and hold the window.
            send(self.hwnd, WM_SETREDRAW, 0, 0);
            for part in chain {
                let id = self.branch(parent, &part.to_string_lossy());
                self.unfold(parent);
                parent = id;
            }
            self.expand(parent);
            self.unfold(parent);
            send(self.hwnd, TVM_SELECTITEM, TVGN_CARET as usize, parent.0);
            send(self.hwnd, TVM_ENSUREVISIBLE, 0, parent.0);
            send(self.hwnd, WM_SETREDRAW, 1, 0);
            self.uncover(parent.0);
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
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
    use places::letters;
    assert_eq!(letters(0).count(), 0);
    assert_eq!(
        letters(0b10100 | (1 << 25)).collect::<Vec<_>>(),
        [r"C:\", r"E:\", r"Z:\"]
    );
}
