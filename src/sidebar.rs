// The tree of folders on the left: our own window, drawn row by row.
use crate::{
    TREE_OPEN, app, client,
    disk::{self, PC, RECENT},
    places,
    theme::{self, Fonts},
    watch::{self, Watch, key},
};
mod tree;
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    env, fs,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::mpsc,
    time::Instant,
};
use tree::{FAV, LAST, Tree};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        Storage::FileSystem::*,
        System::{LibraryLoader::GetModuleHandleW, SystemServices::MK_LBUTTON},
        UI::{
            Controls::{SetScrollInfo, WM_MOUSELEAVE},
            Input::KeyboardAndMouse::*,
            Shell::*,
            WindowsAndMessaging::*,
        },
    },
    core::{PCWSTR, w},
};

const BRANCH_READY: u32 = WM_APP + 6;
const TOLD: u32 = WM_APP + 15;
const TIMER: usize = 1;
const CLASS: PCWSTR = w!("PlikiDrzewo");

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

pub struct Sidebar {
    pub hwnd: HWND,
    dpi: i32,
    tree: RefCell<Tree>,
    sender: mpsc::Sender<Contents>,
    receiver: mpsc::Receiver<Contents>,
    told: Watch,
    // The place under the pointer, counted from the top of the window.
    hover: Cell<Option<usize>>,
    // Stay with the open folder, until the user scrolls away from it.
    follow: Cell<bool>,
    turned: Cell<i32>,
    slid: Cell<Option<Instant>>,
    typed: RefCell<(String, Option<Instant>)>,
}

struct Contents {
    id: usize,
    folders: Vec<String>,
    // Shown so far, but no longer there.
    gone: HashSet<String>,
}

// What is at a point.
struct Spot {
    id: usize,
    pinned: bool,
    arrow: bool,
}

fn subfolders(path: &str) -> Vec<String> {
    let Ok(items) = fs::read_dir(disk::wide_path(path)) else {
        return Vec::new();
    };
    let path = path.trim_end_matches('\\');
    let mut all: Vec<_> = items
        .flatten()
        .filter_map(|entry| {
            let flags = entry.metadata().ok()?.file_attributes();
            if flags & FILE_ATTRIBUTE_DIRECTORY.0 == 0
                || flags & (FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0) != 0
            {
                return None;
            }
            let name = entry.file_name().into_string().ok()?;
            Some(format!(r"{path}\{name}"))
        })
        .collect();
    // The same order as in the list.
    all.sort_by_cached_key(|path| disk::sort_key(places::label(path)));
    all
}

// The window class. Registering it again does nothing.
pub fn class() -> PCWSTR {
    unsafe {
        let class = WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(tree_proc),
            hInstance: GetModuleHandleW(None).unwrap_or_default().into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassW(&class);
    }
    CLASS
}

impl Sidebar {
    pub fn new(hwnd: HWND, dpi: i32) -> Self {
        let (sender, receiver) = mpsc::channel();
        let mut tree = Tree::default();
        tree.add(None, "Ulubione", String::new());
        tree.add(None, RECENT, RECENT.into());
        tree.add(None, "Półka", crate::toolbox::SHELF.into());
        tree.add(None, "Największe pliki", crate::toolbox::BIG.into());
        let shortcuts = tree.add(None, "Foldery", String::new());
        for (name, id) in [
            ("Pulpit", FOLDERID_Desktop),
            ("Pobrane", FOLDERID_Downloads),
            ("Dokumenty", FOLDERID_Documents),
            ("Obrazy", FOLDERID_Pictures),
        ] {
            if let Some(path) = places::known(&id) {
                tree.add(Some(shortcuts), name, path);
            }
        }
        if let Some(path) = dropbox() {
            tree.add(Some(shortcuts), "Dropbox", path);
        }
        tree.nodes[shortcuts].open = true;
        // Headings come before everything that can go away later.
        tree.drives = tree.add(None, "Dyski", PC.into());
        let bar = Self {
            hwnd,
            dpi,
            tree: RefCell::new(tree),
            sender,
            receiver,
            told: Watch::new(hwnd, TOLD, true),
            hover: Cell::new(None),
            follow: Cell::new(true),
            turned: Cell::new(0),
            slid: Cell::new(None),
            typed: RefCell::default(),
        };
        bar.update_drives();
        bar.update_favorites(places::favorites());
        bar
    }
    fn px(&self, n: i32) -> i32 {
        n * self.dpi / 96
    }
    fn height(&self) -> i32 {
        self.px(32)
    }
    // Drives come and go. Those that stay keep their open folders.
    pub fn update_drives(&self) {
        let roots: Vec<_> = places::drives().collect();
        {
            let mut tree = self.tree.borrow_mut();
            let drives = tree.drives;
            if tree.same(drives, &roots) {
                return;
            }
            for id in tree.nodes[drives].kids.clone() {
                if !roots.contains(&tree.nodes[id].path) {
                    tree.cut(id);
                }
            }
            let kids = roots.iter().map(|root| tree.branch(drives, root)).collect();
            tree.nodes[drives].kids = kids;
            tree.nodes[drives].open = true;
            tree.unroll();
        }
        self.changed();
    }
    pub fn update_favorites(&self, paths: Vec<String>) {
        let mut tree = self.tree.borrow_mut();
        tree.nodes[FAV].kids.clear();
        tree.nodes[FAV].more = false;
        for path in paths {
            tree.add(Some(FAV), "", path);
        }
        tree.nodes[FAV].open = true;
        tree.unroll();
        drop(tree);
        self.changed();
    }
    pub fn pinned(&self, path: &str) -> bool {
        let tree = self.tree.borrow();
        let same = |id: &usize| places::same(&tree.nodes[*id].path, path);
        tree.nodes[FAV].kids.iter().any(same)
    }
    // Brings the scroll bar and the picture up to date.
    fn changed(&self) {
        let info = {
            let tree = self.tree.borrow();
            SCROLLINFO {
                cbSize: size_of::<SCROLLINFO>() as u32,
                fMask: SIF_RANGE | SIF_PAGE | SIF_POS,
                nMax: tree.rows.len() as i32 - 1,
                nPage: tree.page as u32,
                nPos: tree.top as i32,
                ..Default::default()
            }
        };
        unsafe {
            // It may resize this window at once, so nothing is borrowed here.
            SetScrollInfo(self.hwnd, SB_VERT, &info, true);
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }
    fn resized(&self) {
        let page = (client(self.hwnd).bottom / self.height()).max(1) as usize;
        {
            let mut tree = self.tree.borrow_mut();
            if tree.page == page {
                return;
            }
            tree.page = page;
            tree.top = tree.top.min(tree.last_top());
            if self.follow.get()
                && let Some(caret) = tree.caret
            {
                tree.show(caret);
            }
        }
        self.changed();
    }
    fn scroll(&self, top: i64) {
        self.follow.set(false);
        {
            let mut tree = self.tree.borrow_mut();
            let top = top.clamp(0, tree.last_top() as i64) as usize;
            if tree.top == top {
                return;
            }
            tree.top = top;
        }
        self.changed();
    }
    fn read(&self, id: usize) {
        {
            let node = &mut self.tree.borrow_mut().nodes[id];
            if node.asked || !Path::new(&node.path).is_absolute() || !node.more {
                return;
            }
            node.asked = true;
        }
        self.fetch(id);
        // The folders are listened to from before the reading on.
        let tree = self.tree.borrow();
        let all = tree.read();
        self.told
            .set(all.iter().map(|id| tree.nodes[*id].path.as_str()));
    }
    // One reading of a folder at a time. A change during it asks for another.
    fn fetch(&self, id: usize) {
        let (path, kids) = {
            let mut tree = self.tree.borrow_mut();
            let node = &mut tree.nodes[id];
            node.stale = node.reading;
            if std::mem::replace(&mut node.reading, true) {
                return;
            }
            let (path, kids) = (node.path.clone(), node.kids.clone());
            let kids: Vec<_> = kids.iter().map(|id| tree.nodes[*id].path.clone()).collect();
            (path, kids)
        };
        let sender = self.sender.clone();
        let window = self.hwnd.0 as usize;
        std::thread::spawn(move || {
            let folders = subfolders(&path);
            let left: HashSet<_> = folders.iter().map(|path| key(path)).collect();
            // A hidden folder is not among them either, but it is still there.
            let gone = |path: &String| !left.contains(&key(path)) && watch::gone(path);
            let gone = kids.into_iter().filter(gone).collect();
            let contents = Contents { id, folders, gone };
            if sender.send(contents).is_ok() {
                unsafe {
                    let window = Some(HWND(window as *mut _));
                    let _ = PostMessageW(window, BRANCH_READY, WPARAM(0), LPARAM(0));
                }
            }
        });
    }
    fn ready(&self) {
        let mut any = false;
        while let Ok(contents) = self.receiver.try_recv() {
            let Contents { id, folders, .. } = contents;
            let stale = {
                let mut tree = self.tree.borrow_mut();
                if !contents.gone.is_empty() || !tree.same(id, &folders) {
                    for kid in tree.nodes[id].kids.clone() {
                        if contents.gone.contains(&tree.nodes[kid].path) {
                            tree.cut(kid);
                        }
                    }
                    tree.fill(id, folders);
                    any = true;
                }
                let node = &mut tree.nodes[id];
                node.reading = false;
                node.stale
            };
            if stale {
                self.fetch(id);
            }
        }
        if !any {
            return;
        }
        {
            let mut tree = self.tree.borrow_mut();
            tree.unroll();
            if self.follow.get()
                && let Some(caret) = tree.caret
            {
                tree.show(caret);
            }
        }
        self.changed();
    }
    fn fold(&self, id: usize, open: bool) {
        if open {
            self.read(id);
        }
        self.tree.borrow_mut().fold(id, open);
        self.changed();
    }
    // Compares the tree with the disk, keeping the open branches.
    pub fn renew(&self) {
        self.update_drives();
        let all = self.tree.borrow().read();
        for id in all {
            self.fetch(id);
        }
    }
    pub fn refresh(&self, path: &str) {
        self.renew();
        self.mark(path);
    }
    // Several changes usually come in a row, so look once after them.
    fn told(&self) {
        unsafe {
            SetTimer(Some(self.hwnd), TIMER, 100, None);
        }
    }
    fn timer(&self) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER);
        }
        let changed = self.told.take();
        let all = {
            let tree = self.tree.borrow();
            let mut all = tree.read();
            all.retain(|id| changed.contains(&key(&tree.nodes[*id].path)));
            all
        };
        for id in all {
            self.fetch(id);
        }
    }
    // Shows and chooses the open folder.
    pub fn mark(&self, path: &str) {
        self.follow.set(true);
        let location = Path::new(path);
        if location.is_absolute() {
            let mut chain = location.ancestors().collect::<Vec<_>>();
            chain.reverse();
            let mut id = self.tree.borrow().drives;
            for part in chain {
                let mut tree = self.tree.borrow_mut();
                id = tree.branch(id, &part.to_string_lossy());
                tree.nodes[id].open = true;
                drop(tree);
                self.read(id);
            }
            let mut tree = self.tree.borrow_mut();
            tree.unroll();
            tree.caret = Some(id);
            tree.show(id);
        } else {
            let mut tree = self.tree.borrow_mut();
            let heads = 0..tree.drives + 1;
            let same = |id: &usize| places::same(&tree.nodes[*id].path, path);
            tree.caret = heads.rev().find(same);
            if let Some(id) = tree.caret {
                tree.show(id);
            }
        }
        self.changed();
    }
    pub fn selected(&self) -> Option<String> {
        let tree = self.tree.borrow();
        let path = &tree.nodes[tree.caret?].path;
        (!path.is_empty()).then(|| path.clone())
    }
    pub fn take_focus(&self) {
        self.tree.borrow_mut().caret.get_or_insert(FAV);
        unsafe {
            let _ = SetFocus(Some(self.hwnd));
        }
    }
    fn spot(&self, point: POINT) -> Option<Spot> {
        let tree = self.tree.borrow();
        if point.y < 0 {
            return None;
        }
        let place = (point.y / self.height()) as usize;
        let (rows, skip) = tree.sticky();
        let pinned = rows.get(place).copied();
        let id = pinned.or_else(|| tree.rows.get(tree.top + place).copied())?;
        let end = self.text_left(&tree, id, skip) - self.px(23);
        let arrow =
            pinned.is_none() && tree.nodes[id].more && (end - self.px(19)..end).contains(&point.x);
        Some(Spot {
            id,
            pinned: pinned.is_some(),
            arrow,
        })
    }
    fn path_at(&self, point: POINT) -> Option<String> {
        let spot = self.spot(point)?;
        let path = self.tree.borrow().nodes[spot.id].path.clone();
        (!path.is_empty() && !path.starts_with("::")).then_some(path)
    }
    // The chosen row, for a menu asked for with the keyboard.
    fn caret_point(&self) -> POINT {
        if let Some(id) = self.tree.borrow().caret {
            self.choose(id);
        }
        let tree = self.tree.borrow();
        let row = tree.caret.and_then(|id| tree.row_of(id)).unwrap_or(0);
        let place = row.saturating_sub(tree.top) as i32;
        POINT {
            x: self.px(40),
            y: place * self.height() + self.height() / 2,
        }
    }
    // The folder under dragged files. Without a point the mark goes away.
    pub fn drag_over(&self, point: Option<POINT>) -> Option<String> {
        let Some(point) = point else {
            self.point(None);
            return None;
        };
        // Near an edge the tree moves, a row at a time.
        let (row, bottom) = (self.height(), client(self.hwnd).bottom);
        let step = (point.y > bottom - row) as i64 - (point.y < row) as i64;
        let ready = |time: Instant| time.elapsed().as_millis() > 80;
        if step != 0 && self.slid.get().is_none_or(ready) {
            self.slid.set(Some(Instant::now()));
            let top = self.tree.borrow().top as i64;
            self.scroll(top + step);
        }
        let folder = self.folder_at(point);
        let place = folder.is_some().then_some((point.y / row) as usize);
        self.point(place);
        folder
    }
    pub fn folder_at(&self, point: POINT) -> Option<String> {
        let spot = self.spot(point)?;
        let path = self.tree.borrow().nodes[spot.id].path.clone();
        (!path.is_empty()).then_some(path)
    }
    fn choose(&self, id: usize) {
        {
            let mut tree = self.tree.borrow_mut();
            tree.caret = Some(id);
            tree.show(id);
        }
        self.changed();
    }
    fn press(&self, point: POINT, twice: bool) {
        let Some(spot) = self.spot(point) else {
            return;
        };
        let (open, more, heading) = {
            let node = &self.tree.borrow().nodes[spot.id];
            (node.open, node.more, node.path.is_empty())
        };
        self.follow.set(false);
        if spot.arrow || twice && more && !spot.pinned {
            self.fold(spot.id, !open);
            return;
        }
        if twice {
            return;
        }
        self.choose(spot.id);
        if !heading {
            unsafe {
                let parent = GetParent(self.hwnd).ok();
                let _ = PostMessageW(parent, TREE_OPEN, WPARAM(0), LPARAM(0));
            }
        }
    }
    fn press_key(&self, key: VIRTUAL_KEY) -> bool {
        let (row, last, page, caret) = {
            let tree = self.tree.borrow();
            let caret = tree.caret.unwrap_or(FAV);
            let row = tree.row_of(caret).unwrap_or(0);
            let page = tree.page.saturating_sub(1 + tree.sticky().0.len());
            (row, tree.rows.len().saturating_sub(1), page.max(1), caret)
        };
        let (open, more, parent, kid) = {
            let node = &self.tree.borrow().nodes[caret];
            (
                node.open,
                node.more,
                node.parent,
                node.kids.first().copied(),
            )
        };
        let to = match key {
            VK_UP => row.saturating_sub(1),
            VK_DOWN => row + 1,
            VK_PRIOR => row.saturating_sub(page),
            VK_NEXT => row + page,
            VK_HOME => 0,
            VK_END => last,
            VK_LEFT | VK_SUBTRACT if open && more => {
                self.fold(caret, false);
                self.choose(caret);
                return true;
            }
            VK_RIGHT | VK_ADD if !open && more => {
                self.fold(caret, true);
                self.choose(caret);
                return true;
            }
            VK_LEFT => {
                parent.inspect(|id| self.choose(*id));
                return true;
            }
            VK_RIGHT => {
                kid.inspect(|id| self.choose(*id));
                return true;
            }
            _ => return false,
        };
        let id = self.tree.borrow().rows[to.min(last)];
        self.choose(id);
        true
    }
    // Typing a name goes to the next folder that begins with it.
    fn type_in(&self, unit: u32) {
        let Some(letter) = char::from_u32(unit).filter(|c| !c.is_control()) else {
            return;
        };
        let mut typed = self.typed.borrow_mut();
        if typed.1.is_none_or(|time| time.elapsed().as_millis() > 900) {
            typed.0.clear();
        }
        typed.0 += &disk::fold(&letter.to_string());
        typed.1 = Some(Instant::now());
        let found = {
            let tree = self.tree.borrow();
            let from = tree.caret.and_then(|id| tree.row_of(id)).unwrap_or(0);
            let from = from + (typed.0.chars().count() == 1) as usize;
            let count = tree.rows.len();
            (0..count)
                .map(|i| tree.rows[(from + i) % count])
                .find(|id| disk::fold(tree.nodes[*id].label()).starts_with(&typed.0))
        };
        if let Some(id) = found {
            self.choose(id);
        }
    }
    fn point(&self, place: Option<usize>) {
        if self.hover.replace(place) != place {
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
        }
    }

    // Deep folders would leave the panel on the right side. The whole tree is
    // drawn further to the left by the levels that are not shown.
    fn text_left(&self, tree: &Tree, id: usize, skip: i32) -> i32 {
        (tree.nodes[id].depth - skip) * self.px(14) + self.px(28)
    }
    fn paint(&self, fonts: &Fonts) {
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let screen = BeginPaint(self.hwnd, &mut ps);
            let area = client(self.hwnd);
            let dc = CreateCompatibleDC(Some(screen));
            let bitmap = CreateCompatibleBitmap(screen, area.right.max(1), area.bottom.max(1));
            let old = SelectObject(dc, bitmap.into());
            theme::fill(dc, &area, theme::FROST);
            let tree = self.tree.borrow();
            let (pinned, skip) = tree.sticky();
            let height = self.height();
            for place in 0..(area.bottom + height - 1) / height {
                let top = pinned.get(place as usize).copied();
                let row = tree.rows.get(tree.top + place as usize).copied();
                let Some(id) = top.or(row) else {
                    break;
                };
                let rc = RECT {
                    top: place * height,
                    bottom: (place + 1) * height,
                    ..area
                };
                let hot = self.hover.get() == Some(place as usize);
                self.row(dc, rc, &tree, id, (skip, hot, top.is_none()), fonts);
            }
            if !pinned.is_empty() {
                let bottom = pinned.len() as i32 * height;
                let line = RECT {
                    top: bottom - self.px(1).max(1),
                    bottom,
                    ..area
                };
                theme::fill(dc, &line, theme::PRESSED);
            }
            let (w, h) = (area.right, area.bottom);
            let _ = BitBlt(screen, 0, 0, w, h, Some(dc), 0, 0, SRCCOPY);
            SelectObject(dc, old);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(dc);
            let _ = EndPaint(self.hwnd, &ps);
        }
    }
    fn row(
        &self,
        dc: HDC,
        rc: RECT,
        tree: &Tree,
        id: usize,
        (skip, hot, arrow): (i32, bool, bool),
        fonts: &Fonts,
    ) {
        let dpi = self.dpi;
        let px = |n: i32| self.px(n);
        let node = &tree.nodes[id];
        let left = self.text_left(tree, id, skip);
        let selected = tree.caret == Some(id);
        let focus = selected && arrow && unsafe { GetFocus() } == self.hwnd;
        let root = node.parent.is_none();
        theme::fill(dc, &rc, theme::FROST);
        let row = theme::inset(rc, px(8), px(1));
        if selected {
            theme::shape(dc, &row, px(7), theme::PAPER, theme::FROST);
            if focus {
                let ring = theme::inset(row, px(2), px(2));
                theme::shape(dc, &ring, px(5), theme::ACCENT, theme::PAPER);
                let inner = theme::inset(ring, px(1), px(1));
                theme::shape(dc, &inner, px(4), theme::PAPER, theme::ACCENT);
            }
        } else if hot {
            theme::shape(dc, &row, px(7), theme::HOVER, theme::FROST);
        }
        let quiet = if selected {
            theme::ACCENT_INK
        } else {
            theme::MUTED
        };
        let icon_left = left - px(23);
        let column = |left: i32, width: i32| RECT {
            left,
            right: left + width,
            ..rc
        };
        if arrow && node.more {
            let open = node.open;
            let arrow = if open { "\u{e70d}" } else { "\u{e76c}" };
            let area = column(icon_left - px(19), px(18));
            theme::label(dc, arrow, &area, fonts.small_icon, quiet, DT_CENTER);
        }
        let icon = if root && id == FAV {
            "\u{e735}"
        } else if root && id == tree.drives {
            "\u{e7f4}"
        } else if node.path == crate::toolbox::SHELF {
            "\u{e8fd}"
        } else if node.path == crate::toolbox::BIG {
            "\u{e9d9}"
        } else if id == LAST {
            "\u{e81c}"
        } else if node.parent == Some(tree.drives) {
            "\u{eda2}"
        } else {
            ""
        };
        let icon_color = if selected {
            theme::ACCENT_INK
        } else if root || node.parent == Some(tree.drives) {
            theme::MUTED
        } else {
            theme::FOLDER
        };
        let area = column(icon_left, px(18));
        if icon.is_empty() {
            let back = if selected {
                theme::PAPER
            } else if hot {
                theme::HOVER
            } else {
                theme::FROST
            };
            theme::folder(dc, &area, dpi, icon_color, back);
        } else {
            theme::label(dc, icon, &area, fonts.icon, icon_color, DT_CENTER);
        }
        theme::label(
            dc,
            node.label(),
            &RECT {
                left: left + px(4),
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
}
#[cfg(test)]
impl Sidebar {
    pub fn expanded(&self, path: &str) -> bool {
        let tree = self.tree.borrow();
        let mut nodes = tree.nodes.iter().skip(tree.drives + 1);
        nodes.any(|node| {
            let read = node.asked && (!node.kids.is_empty() || !node.more);
            node.parent != Some(FAV) && places::same(&node.path, path) && node.open && {
                read || !node.kids.is_empty()
            }
        })
    }
    pub fn has(&self, path: &str) -> bool {
        let tree = self.tree.borrow();
        tree.rows.iter().any(|id| tree.nodes[*id].path == path)
    }
    pub fn sticky_paths(&self) -> Vec<Option<String>> {
        let tree = self.tree.borrow();
        let path = |id: &usize| Some(tree.nodes[*id].path.clone()).filter(|p| !p.is_empty());
        tree.sticky().0.iter().map(path).collect()
    }
    pub fn caret_row(&self) -> Option<i32> {
        let tree = self.tree.borrow();
        Some(tree.row_of(tree.caret?)? as i32 - tree.top as i32)
    }
}

extern "system" fn tree_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let app = app().filter(|app| app.sidebar.hwnd == hwnd);
    let Some(app) = app else {
        return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
    };
    let bar = &app.sidebar;
    let point = POINT {
        x: lp.0 as i16 as i32,
        y: (lp.0 >> 16) as i16 as i32,
    };
    match msg {
        WM_PAINT => bar.paint(&app.fonts),
        WM_ERASEBKGND => return LRESULT(1),
        WM_SIZE => bar.resized(),
        BRANCH_READY => bar.ready(),
        TOLD => bar.told(),
        WM_TIMER if wp.0 == TIMER => bar.timer(),
        WM_SETFOCUS | WM_KILLFOCUS => unsafe {
            let _ = InvalidateRect(Some(hwnd), None, false);
        },
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            unsafe {
                let _ = SetFocus(Some(hwnd));
            }
            bar.press(point, msg == WM_LBUTTONDBLCLK);
        }
        WM_MOUSEMOVE => {
            if bar.hover.get().is_none() {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                unsafe {
                    let _ = TrackMouseEvent(&mut track);
                }
            }
            if wp.0 as u32 & MK_LBUTTON.0 == 0 {
                bar.point(Some((point.y / bar.height()).max(0) as usize));
            }
        }
        // Opens the folder in a tab behind, like on the list.
        WM_MBUTTONUP => {
            if let Some(path) = bar.path_at(point) {
                app.open_tab(&path, false);
            }
        }
        WM_MOUSELEAVE => bar.point(None),
        WM_MOUSEWHEEL => {
            let turned = bar.turned.get() + (wp.0 >> 16) as i16 as i32;
            // A touchpad sends small parts of a step.
            let rows = turned * 3 / WHEEL_DELTA as i32;
            bar.turned.set(turned - rows * WHEEL_DELTA as i32 / 3);
            let top = bar.tree.borrow().top as i64;
            bar.scroll(top - rows as i64);
        }
        WM_VSCROLL => {
            let (top, page) = {
                let tree = bar.tree.borrow();
                (tree.top as i64, tree.page as i64)
            };
            let to = match SCROLLBAR_COMMAND(wp.0 as i32 & 0xffff) {
                SB_LINEUP => top - 1,
                SB_LINEDOWN => top + 1,
                SB_PAGEUP => top - page + 1,
                SB_PAGEDOWN => top + page - 1,
                SB_TOP => 0,
                SB_BOTTOM => i64::MAX,
                SB_THUMBTRACK | SB_THUMBPOSITION => {
                    let mut info = SCROLLINFO {
                        cbSize: size_of::<SCROLLINFO>() as u32,
                        fMask: SIF_TRACKPOS,
                        ..Default::default()
                    };
                    unsafe {
                        let _ = GetScrollInfo(hwnd, SB_VERT, &mut info);
                    }
                    info.nTrackPos as i64
                }
                _ => top,
            };
            bar.scroll(to);
        }
        WM_CONTEXTMENU => {
            let mut at = POINT {
                x: lp.0 as i16 as i32,
                y: (lp.0 >> 16) as i16 as i32,
            };
            unsafe {
                if lp.0 == -1 {
                    at = bar.caret_point();
                } else {
                    let _ = ScreenToClient(hwnd, &mut at);
                }
            }
            if let Some(path) = bar.path_at(at) {
                unsafe {
                    let _ = ClientToScreen(hwnd, &mut at);
                }
                crate::menu::branch(&app, &path, at);
            }
        }
        WM_KEYDOWN if bar.press_key(VIRTUAL_KEY(wp.0 as u16)) => {}
        WM_CHAR => bar.type_in(wp.0 as u32),
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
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
