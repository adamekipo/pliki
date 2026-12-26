// The file list. Folders are read on background threads, rows are drawn here,
// and Windows Shell is asked only for some thumbnails and file operations.
use crate::{
    app, client,
    disk::{self, Entry, PC, RECENT, Sort},
    icons::{self, Shape},
    looks, menu,
    panes::Sorts,
    shell, sizes,
    theme::{self, Fonts},
    watch::{self, Watch},
    work::{Found, Key, Need, Picture, Pool},
};
mod board;
mod editor;
mod frame;
mod header;
mod paint;
use board::Spot;
#[cfg(test)]
pub use frame::{BEGIN, FRAME_TIMER};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    io,
    path::Path,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::Instant,
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        Storage::FileSystem::*,
        System::{DataExchange::GetClipboardSequenceNumber, Ole::*},
        UI::{Controls::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
    },
    core::{HSTRING, PCWSTR, PWSTR, w},
};

const LOADED: u32 = WM_APP + 1;
const FOUND: u32 = WM_APP + 2;
const CHANGED: u32 = WM_APP + 4;
const TOLD: u32 = WM_APP + 14;
pub const RENAMED: u32 = WM_APP + 5;
const TIMER: usize = 0x4c54;
const SUBCLASS: usize = 0x4552;
const ROW: i32 = 26;
// Folders kept in memory, limited by count and by the number of their files.
const FOLDERS: usize = 64;
const FILES: usize = 200_000;
const PICTURES: usize = 256 << 20;

type Files = Arc<Vec<Entry>>;

#[derive(Clone, Copy, PartialEq)]
pub enum How {
    New,
    Back,
    Next,
    Refresh,
    Ahead,
    // Another tab, which has its own history.
    Switch,
}

// What a tab remembers about its folder.
#[derive(Clone, Default)]
pub struct View {
    pub path: String,
    back: Vec<String>,
    next: Vec<String>,
    chosen: Vec<String>,
    top: i32,
}
impl View {
    pub fn new(path: &str) -> Self {
        Self {
            path: path.into(),
            ..Default::default()
        }
    }
}

enum Answer {
    Kinds,
    // The last one is the file to show, or the nearest folder left when this
    // one is gone.
    Files(u64, String, How, io::Result<Vec<Entry>>, Option<String>),
    Watching(u64, u32),
    Sorted(u64, (Sort, bool), Files, Files),
}

pub enum Event {
    Opened,
    Failed(String, io::Error),
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Column {
    Name,
    Time,
    Kind,
    Size,
    Length,
    Free,
    Place,
}
impl Column {
    fn caption(self, path: &str) -> &'static str {
        match self {
            Name => "Nazwa",
            Time => "Data modyfikacji",
            Kind => "Typ",
            Size if path == PC => "Pojemność",
            Size => "Rozmiar",
            Length => "Długość",
            Free => "Wolne miejsce",
            Place => "Lokalizacja",
        }
    }
}
use Column::*;

fn send(hwnd: HWND, msg: u32, w: usize, l: isize) -> isize {
    unsafe { SendMessageW(hwnd, msg, Some(WPARAM(w)), Some(LPARAM(l))).0 }
}
fn post(hwnd: usize, msg: u32) {
    unsafe {
        let _ = PostMessageW(Some(HWND(hwnd as *mut _)), msg, WPARAM(0), LPARAM(0));
    }
}
fn absolute(path: &str) -> bool {
    Path::new(path).is_absolute()
}

// What the first folder needs, read while the window is still being made.
pub type Ready = std::thread::JoinHandle<Option<Vec<Entry>>>;
pub fn prepare(path: &str) -> Ready {
    let path = path.to_string();
    std::thread::spawn(move || {
        let _com = shell::Com::new();
        let mut files = disk::read(&path).ok()?;
        if absolute(&path) {
            disk::sort(&mut files, Sort::Name, false);
        }
        Some(files)
    })
}

// Names of types that are not on our own list, by extension.
static KINDS: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());

fn kind(entry: &Entry) -> String {
    if entry.folder {
        return "Folder".into();
    }
    let end = entry.extension();
    if let Some((_, name)) = icons::known(&end) {
        return name.into();
    }
    let all = KINDS.lock().unwrap();
    let plain = || format!("Plik {}", end.to_uppercase()).trim().into();
    all.get(&end).cloned().unwrap_or_else(plain)
}
// Asks Windows on a background thread and tells whether any name was new.
fn learn<'a>(files: impl Iterator<Item = &'a Entry>) -> bool {
    let mut seen = HashSet::new();
    let mut any = false;
    for entry in files.filter(|entry| !entry.folder) {
        let end = entry.extension();
        if end.is_empty() || icons::known(&end).is_some() || !seen.insert(end.clone()) {
            continue;
        }
        if KINDS.lock().unwrap().contains_key(&end) {
            continue;
        }
        let mut info = SHFILEINFOW::default();
        unsafe {
            SHGetFileInfoW(
                &HSTRING::from(format!("a.{end}")),
                FILE_ATTRIBUTE_NORMAL,
                Some(&mut info),
                size_of::<SHFILEINFOW>() as u32,
                SHGFI_TYPENAME | SHGFI_USEFILEATTRIBUTES,
            );
        }
        let stop = info.szTypeName.iter().position(|c| *c == 0).unwrap_or(0);
        let name = String::from_utf16_lossy(&info.szTypeName[..stop]);
        KINDS.lock().unwrap().insert(end, name);
        any = true;
    }
    any
}

// Asks the Shell to report changes made by any program in this folder. Unlike
// an open directory handle, this does not block removing a USB drive.
fn watch(window: usize, path: &str) -> u32 {
    unsafe {
        let mut id = std::ptr::null_mut();
        if SHParseDisplayName(&HSTRING::from(path), None, &mut id, 0, None).is_err() {
            return 0;
        }
        let entry = SHChangeNotifyEntry {
            pidl: id,
            fRecursive: false.into(),
        };
        let sources = SHCNRF_SOURCE(
            // The old delivery needs a window of the registering thread.
            SHCNRF_InterruptLevel.0 | SHCNRF_ShellLevel.0 | SHCNRF_NewDelivery.0,
        );
        let events = SHCNE_DISKEVENTS.0 as i32;
        let window = HWND(window as *mut _);
        let handle = SHChangeNotifyRegister(window, sources, events, CHANGED, 1, &entry);
        ILFree(Some(id));
        handle
    }
}

fn drop_watch(handle: u32) {
    if handle != 0 {
        std::thread::spawn(move || unsafe {
            let _ = SHChangeNotifyDeregister(handle);
        });
    }
}

// List windows share a UI thread. A bitmap is selected into only one DC at a time.
#[derive(Default)]
struct VisualCache {
    known: RefCell<HashMap<Key, Found>>,
    pictures: RefCell<VecDeque<(Key, usize)>>,
    picture_bytes: Cell<usize>,
}
thread_local! {static VISUALS:Rc<VisualCache>=Rc::default();}
pub struct List {
    pub hwnd: HWND,
    parent: HWND,
    dpi: i32,
    path: RefCell<String>,
    files: RefCell<Files>,
    // Everything in the folder, and the parts of names that are looked for.
    whole: RefCell<Files>,
    filter: RefCell<Vec<String>>,
    cache: RefCell<Vec<(String, Files)>>,
    back: RefCell<Vec<String>>,
    next: RefCell<Vec<String>>,
    // The tab that waits for its folder.
    entered: RefCell<View>,
    // Where the user was in folders that were left.
    left: RefCell<HashMap<String, View>>,
    sorts: Sorts,
    // Beside other panes only the columns that fit are shown.
    compact: Cell<bool>,
    // How much wider the list is about to be.
    growth: Cell<i32>,
    // The newest navigation, and the one already shown from memory.
    travel: Cell<u64>,
    live: Arc<AtomicU64>,
    shown: Cell<u64>,
    sender: mpsc::Sender<Answer>,
    receiver: mpsc::Receiver<Answer>,
    ahead: mpsc::Sender<String>,
    columns: RefCell<Vec<Column>>,
    widths: RefCell<HashMap<Column, i32>>,
    zoom: Cell<i32>,
    label: Cell<i32>,
    spans: RefCell<Vec<i32>>,
    hover: Cell<i32>,
    pool: Pool,
    results: mpsc::Receiver<(Key, Found)>,
    asked: RefCell<HashSet<Key>>,
    visuals: Rc<VisualCache>,
    // Item to select once it appears, and whether to edit its name then.
    wanted: RefCell<Option<(Rc<HashSet<String>>, bool)>>,
    cut: RefCell<(u32, HashSet<String>)>,
    watching: Cell<u32>,
    // Built-in drives tell about changes sooner than the Shell does.
    told: Watch,
    waiting: Cell<bool>,
    // The navigation being refreshed and since when, then when the last
    // refreshing ended and how many milliseconds it took.
    reading: Cell<Option<(u64, Instant)>>,
    rested: Cell<Option<(Instant, u32)>>,
    edit: RefCell<Option<editor::Edit>>,
    pub dragged: RefCell<Vec<String>>,
    // The page of recent places, its folded groups, scrolling and pressed item.
    board: Cell<bool>,
    // More changes follow, so painting waits, and the part that was put off.
    quiet: Cell<bool>,
    owed: Cell<RECT>,
    closed: Cell<[bool; 2]>,
    offset: Cell<i32>,
    press: Cell<Option<(POINT, i32, bool)>>,
    frame: Cell<Option<frame::Frame>>,
    kept: RefCell<HashSet<i32>>,
    // Items under the frame, and where the mouse went down.
    inside: RefCell<HashSet<i32>>,
    pressed: Cell<POINT>,
}

impl List {
    pub fn new(hwnd: HWND, parent: HWND, dpi: i32, sorts: Sorts) -> Self {
        let (sender, receiver) = mpsc::channel();
        let (found, results) = mpsc::channel();
        let (ahead, hints) = mpsc::channel::<String>();
        let answers = sender.clone();
        let window = hwnd.0 as usize;
        std::thread::spawn(move || {
            let _com = shell::Com::new();
            while let Ok(mut path) = hints.recv() {
                // Only the last pointed folder matters after a quick sweep.
                while let Ok(newer) = hints.try_recv() {
                    path = newer;
                }
                let root = path.get(..3).unwrap_or_default();
                if unsafe { GetDriveTypeW(&HSTRING::from(root)) } != 3 {
                    continue;
                }
                let files = disk::read(&path);
                if answers
                    .send(Answer::Files(0, path, How::Ahead, files, None))
                    .is_err()
                {
                    break;
                }
                post(window, LOADED);
            }
        });
        unsafe {
            let _ = SetWindowTheme(hwnd, w!("Explorer"), PCWSTR::null());
            let _ = SetWindowSubclass(hwnd, Some(list_proc), SUBCLASS, 0);
            // Painting must leave out the header and the field with a name.
            let style = GetWindowLongW(hwnd, GWL_STYLE) | WS_CLIPCHILDREN.0 as i32;
            SetWindowLongW(hwnd, GWL_STYLE, style);
        }
        send(
            hwnd,
            LVM_SETEXTENDEDLISTVIEWSTYLE,
            0,
            (LVS_EX_DOUBLEBUFFER | LVS_EX_FULLROWSELECT | LVS_EX_LABELTIP) as isize,
        );
        let list = Self {
            hwnd,
            parent,
            dpi,
            path: RefCell::default(),
            files: RefCell::default(),
            whole: RefCell::default(),
            filter: RefCell::default(),
            cache: RefCell::default(),
            back: RefCell::default(),
            next: RefCell::default(),
            entered: RefCell::default(),
            left: RefCell::default(),
            sorts,
            compact: Cell::new(false),
            growth: Cell::new(0),
            travel: Cell::new(0),
            live: Arc::default(),
            shown: Cell::new(0),
            sender,
            receiver,
            ahead,
            columns: RefCell::default(),
            widths: RefCell::default(),
            zoom: Cell::new(0),
            label: Cell::new(0),
            spans: RefCell::default(),
            hover: Cell::new(-1),
            pool: Pool::new(hwnd, FOUND, found),
            results,
            asked: RefCell::default(),
            visuals: VISUALS.with(Clone::clone),
            wanted: RefCell::default(),
            cut: RefCell::default(),
            watching: Cell::new(0),
            told: Watch::new(hwnd, TOLD, false),
            waiting: Cell::new(false),
            reading: Cell::default(),
            rested: Cell::default(),
            edit: RefCell::default(),
            dragged: RefCell::default(),
            board: Cell::new(false),
            quiet: Cell::new(false),
            owed: Cell::default(),
            closed: Cell::default(),
            offset: Cell::new(0),
            press: Cell::new(None),
            frame: Cell::new(None),
            kept: RefCell::default(),
            inside: RefCell::default(),
            pressed: Cell::default(),
        };
        unsafe {
            let _ = SetWindowSubclass(list.header(), Some(header::header_proc), SUBCLASS, 0);
        }
        // An empty image list reserves the row height and the icon space.
        list.space(LVSIL_SMALL, list.px(24), list.px(ROW));
        list
    }
    fn px(&self, n: i32) -> i32 {
        n * self.dpi / 96
    }
    fn space(&self, kind: u32, width: i32, height: i32) {
        unsafe {
            let new = ImageList_Create(width, height, ILC_COLOR32, 1, 1);
            let old = send(self.hwnd, LVM_SETIMAGELIST, kind as usize, new.0);
            if old != 0 {
                let _ = ImageList_Destroy(Some(HIMAGELIST(old)));
            }
        }
    }

    pub fn path(&self) -> String {
        self.path.borrow().clone()
    }
    pub fn zoom(&self) -> i32 {
        self.zoom.get()
    }
    // Sets the width of the second column like the mouse does.
    #[cfg(test)]
    pub fn column_test(&self, width: i32) -> i32 {
        if width > 0 {
            send(self.hwnd, LVM_SETCOLUMNWIDTH, 1, width as isize);
            self.resized(1);
        } else {
            self.widths.borrow_mut().clear();
            self.set_columns();
        }
        send(self.hwnd, LVM_GETCOLUMNWIDTH, 1, 0) as i32
    }
    #[cfg(test)]
    pub fn stand_on(&self, name: &str) {
        let files = self.files.borrow().clone();
        self.select_only(files.iter().position(|f| f.name == name).unwrap() as i32);
    }
    #[cfg(test)]
    pub fn focused_name(&self) -> Option<String> {
        self.at(self.next_item(-1, LVNI_FOCUSED)).map(|f| f.name)
    }
    #[cfg(test)]
    pub fn scroll_test(&self, index: usize) {
        send(self.hwnd, LVM_ENSUREVISIBLE, index, 0);
    }
    // Whether the first item is out of sight.
    #[cfg(test)]
    pub fn far_test(&self) -> bool {
        send(self.hwnd, LVM_ISITEMVISIBLE, 0, 0) == 0
    }
    #[cfg(test)]
    pub fn count(&self) -> usize {
        self.files.borrow().len()
    }
    #[cfg(test)]
    pub fn targets(&self) -> Vec<String> {
        self.files.borrow().iter().map(|f| self.full(f)).collect()
    }
    #[cfg(test)]
    pub fn pick(&self, names: &[&str]) {
        self.state(-1, LVIS_SELECTED.0, 0);
        for (i, name) in self.names().iter().enumerate() {
            if names.contains(&name.as_str()) {
                self.state(i as i32, LVIS_SELECTED.0, LVIS_SELECTED.0);
            }
        }
    }
    #[cfg(test)]
    pub fn has_length_column(&self) -> bool {
        self.columns.borrow().contains(&Length)
    }
    #[cfg(test)]
    pub fn idle(&self) -> bool {
        let known = self.visuals.known.borrow();
        self.asked
            .borrow()
            .iter()
            .all(|key| known.contains_key(key))
    }
    #[cfg(test)]
    pub fn missing(&self) -> usize {
        let known = self.visuals.known.borrow();
        known
            .values()
            .filter(|f| matches!(f, Found::Nothing))
            .count()
    }
    #[cfg(test)]
    pub fn names(&self) -> Vec<String> {
        self.files.borrow().iter().map(|f| f.name.clone()).collect()
    }
    fn full(&self, entry: &Entry) -> String {
        join(&self.path.borrow(), entry)
    }
    fn at(&self, index: i32) -> Option<Entry> {
        self.files.borrow().get(index as usize).cloned()
    }
    fn next_item(&self, from: i32, flags: u32) -> i32 {
        send(
            self.hwnd,
            LVM_GETNEXTITEM,
            from as isize as usize,
            flags as isize,
        ) as i32
    }
    pub fn selected(&self) -> Vec<(String, bool)> {
        let files = self.files.borrow().clone();
        let mut all = Vec::new();
        let mut i = self.next_item(-1, LVNI_SELECTED);
        while let Some(entry) = files.get(i as usize) {
            all.push((self.full(entry), entry.folder));
            i = self.next_item(i, LVNI_SELECTED);
        }
        all
    }
    // Paths of the chosen files, and which rows they are in.
    fn chosen_rows(&self) -> (HashSet<String>, Vec<bool>) {
        let files = self.files.borrow().clone();
        let (mut paths, mut rows) = (HashSet::new(), vec![false; files.len()]);
        let mut i = self.next_item(-1, LVNI_SELECTED);
        while let Some(entry) = files.get(i as usize) {
            paths.insert(self.full(entry));
            rows[i as usize] = true;
            i = self.next_item(i, LVNI_SELECTED);
        }
        (paths, rows)
    }
    fn state(&self, index: i32, mask: u32, state: u32) {
        let item = LVITEMW {
            stateMask: LIST_VIEW_ITEM_STATE_FLAGS(mask),
            state: LIST_VIEW_ITEM_STATE_FLAGS(state),
            ..Default::default()
        };
        send(
            self.hwnd,
            LVM_SETITEMSTATE,
            index as isize as usize,
            &item as *const _ as isize,
        );
    }
    fn select_only(&self, index: i32) {
        let both = LVIS_SELECTED.0 | LVIS_FOCUSED.0;
        self.state(-1, both, 0);
        self.state(index, both, both);
        send(self.hwnd, LVM_SETSELECTIONMARK, 0, index as isize);
        send(self.hwnd, LVM_ENSUREVISIBLE, index as usize, 0);
    }
    // What a preview shows: the last touched item, if it is still chosen.
    pub fn focused_file(&self) -> Option<(String, Entry)> {
        let both = LVNI_SELECTED | LVNI_FOCUSED;
        let mut index = self.next_item(-1, both);
        if index < 0 {
            index = self.next_item(-1, LVNI_SELECTED);
        }
        let entry = self.at(index)?;
        Some((self.full(&entry), entry))
    }
    // The nearest wanted file before or after the current one.
    pub fn beside(&self, next: bool, wanted: fn(&Entry) -> bool) -> Option<(i32, String, Entry)> {
        let mut index = self.next_item(-1, LVNI_FOCUSED);
        loop {
            index += if next { 1 } else { -1 };
            let entry = self.at(index)?;
            if wanted(&entry) {
                return Some((index, self.full(&entry), entry));
            }
        }
    }
    pub fn step(&self, next: bool, wanted: fn(&Entry) -> bool) {
        if let Some((index, ..)) = self.beside(next, wanted) {
            self.select_only(index);
        }
    }
    pub fn on_board(&self) -> bool {
        self.board.get()
    }
    pub fn select_all(&self) {
        if self.board.get() {
            return self.select_shown();
        }
        self.state(-1, LVIS_SELECTED.0, LVIS_SELECTED.0);
    }
    pub fn mark_cut(&self, paths: Vec<String>) {
        let number = unsafe { GetClipboardSequenceNumber() };
        *self.cut.borrow_mut() = (number, paths.into_iter().collect());
        self.repaint();
    }
    pub fn repaint(&self) {
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    // Opening. A folder seen before appears at once, then gets compared with
    // the disk. Every other folder appears as soon as its thread is done.
    pub fn open(&self, path: &str) {
        self.go(path, How::New);
    }
    pub fn travel(&self, how: How) {
        let path = match how {
            How::Back => self.back.borrow().last().cloned(),
            _ => self.next.borrow().last().cloned(),
        };
        if let Some(path) = path {
            self.go(&path, how);
        }
    }
    pub fn view(&self) -> View {
        let files = self.files.borrow();
        let mut chosen = Vec::new();
        let mut i = self.next_item(-1, LVNI_SELECTED);
        while let Some(entry) = files.get(i as usize) {
            chosen.push(entry.name.clone());
            i = self.next_item(i, LVNI_SELECTED);
        }
        View {
            path: self.path(),
            back: self.back.borrow().clone(),
            next: self.next.borrow().clone(),
            chosen,
            top: self.scrolled(),
        }
    }
    pub fn switch(&self, view: View) {
        *self.back.borrow_mut() = view.back.clone();
        *self.next.borrow_mut() = view.next.clone();
        let path = view.path.clone();
        *self.entered.borrow_mut() = view;
        self.go(&path, How::Switch);
    }
    // Pixels above the visible part.
    fn scrolled(&self) -> i32 {
        if self.board.get() {
            return self.board_top();
        }
        if self.zoom.get() > 0 {
            let mut origin = POINT::default();
            send(self.hwnd, LVM_GETORIGIN, 0, &mut origin as *mut _ as isize);
            return origin.y;
        }
        let row = send(self.hwnd, LVM_APPROXIMATEVIEWRECT, 1, -1) >> 16;
        let none = send(self.hwnd, LVM_APPROXIMATEVIEWRECT, 0, -1) >> 16;
        send(self.hwnd, LVM_GETTOPINDEX, 0, 0) as i32 * (row - none) as i32
    }
    fn return_to(&self, view: View) {
        let names: HashSet<_> = view.chosen.iter().collect();
        if !self.board.get() && !names.is_empty() {
            let files = self.files.borrow().clone();
            let chosen = files
                .iter()
                .enumerate()
                .filter(|(_, f)| names.contains(&f.name));
            for (n, (i, _)) in chosen.enumerate() {
                let focused = if n == 0 { LVIS_FOCUSED.0 } else { 0 };
                let state = LVIS_SELECTED.0 | focused;
                self.state(i as i32, state, state);
            }
        }
        let step = view.top - self.scrolled();
        send(self.hwnd, LVM_SCROLL, 0, step as isize);
    }
    pub fn up(&self) {
        let path = self.path();
        if path == PC || path == RECENT {
            return;
        }
        let parent = Path::new(&path).parent().and_then(Path::to_str);
        self.open(parent.filter(|p| !p.is_empty()).unwrap_or(PC));
    }
    fn go(&self, path: &str, how: How) {
        let id = self.travel.get() + 1;
        self.travel.set(id);
        self.live.store(id, Ordering::Relaxed);
        let cached = {
            let cache = self.cache.borrow();
            cache
                .iter()
                .find(|(p, _)| p == path)
                .map(|(_, f)| f.clone())
        };
        self.read(id, path, how, None);
        if let Some(files) = cached {
            self.shown.set(id);
            self.arrive(path, files, how);
            if let Some(app) = app() {
                app.navigated(self);
            }
        }
    }
    pub fn refresh(&self) {
        if self.editing() {
            self.changed();
            return;
        }
        let path = self.path();
        self.reading.set(Some((self.travel.get(), Instant::now())));
        self.read(self.travel.get(), &path, How::Refresh, None);
    }
    // Only the fact of a change matters, but its description must be released.
    pub fn notified(&self, wp: WPARAM, lp: LPARAM) {
        unsafe {
            let lock = SHChangeNotification_Lock(HANDLE(wp.0 as *mut _), lp.0 as u32, None, None);
            if !lock.is_invalid() {
                let _ = SHChangeNotification_Unlock(lock);
            }
        }
        self.changed();
    }
    // The first change shows at once. When more keep coming, most of the time
    // stays free for everything else, however large the folder is.
    pub fn changed(&self) {
        let pause = self.rested.get().map_or(0, |(end, cost)| {
            (cost * 4).saturating_sub(end.elapsed().as_millis() as u32)
        });
        self.wait(pause.clamp(10, 500));
    }
    fn wait(&self, pause: u32) {
        if !self.waiting.replace(true) {
            unsafe {
                SetTimer(Some(self.hwnd), TIMER, pause, None);
            }
        }
    }
    pub fn timer(&self) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER);
        }
        self.waiting.set(false);
        // One reading at a time, also when the drive is slow to answer.
        if (self.reading.get()).is_some_and(|(id, _)| id == self.travel.get()) {
            self.wait(100);
            return;
        }
        self.refresh();
    }
    fn sort_of(&self, path: &str) -> (Sort, bool) {
        let sorts = self.sorts.borrow();
        sorts.get(path).copied().unwrap_or((Sort::Name, false))
    }
    fn read(&self, id: u64, path: &str, how: How, ready: Option<Ready>) {
        let live = self.live.clone();
        let sender = self.sender.clone();
        let window = self.hwnd.0 as usize;
        let (by, down) = self.sort_of(path);
        let path = path.to_string();
        std::thread::spawn(move || {
            let _com = shell::Com::new();
            let mut path = path;
            let current = || live.load(Ordering::Relaxed) == id;
            if !current() {
                return;
            }
            let prepared = ready.and_then(|worker| worker.join().ok().flatten());
            let presorted = prepared.is_some();
            let mut files = if let Some(list) = prepared {
                Ok(list)
            } else if let Some(real) = disk::resolve(&path) {
                path = real;
                disk::read_if(&path, current)
            } else {
                Err(io::ErrorKind::NotFound.into())
            };
            if !current() {
                return;
            }
            // The path of a file opens its folder and shows the file there.
            let mut file = None;
            if files.is_err()
                && how == How::New
                && let Some((folder, name)) = path.rsplit_once('\\')
                && Path::new(&path).is_file()
                && let Some(folder) = disk::resolve(folder)
            {
                file = Some(name.to_string());
                files = disk::read(&folder);
                path = folder;
            }
            if let Ok(files) = &mut files
                && (!presorted || (by, down) != (Sort::Name, false))
                && absolute(&path)
            {
                disk::sort(files, by, down);
            }
            if !current() {
                return;
            }
            // One file of each type that is not known yet.
            let mut seen = HashSet::new();
            let strange: Vec<Entry> = (files.iter().flatten())
                .filter(|entry| !entry.folder)
                .filter(|entry| {
                    let end = entry.extension();
                    icons::known(&end).is_none() && seen.insert(end)
                })
                .cloned()
                .collect();
            let lost = matches!(&files, Err(e) if e.kind() == io::ErrorKind::NotFound);
            let near = (lost && absolute(&path)).then(|| {
                let mut above = Path::new(&path).ancestors().skip(1);
                let near = above.find_map(|dir| dir.to_str().filter(|dir| !watch::gone(dir)));
                near.unwrap_or(PC).to_string()
            });
            let near = file.or(near);
            let watched = files.is_ok() && how != How::Refresh && absolute(&path);
            if sender
                .send(Answer::Files(id, path.clone(), how, files, near))
                .is_err()
            {
                return;
            }
            post(window, LOADED);
            if learn(strange.iter()) && sender.send(Answer::Kinds).is_ok() {
                post(window, LOADED);
            }
            if watched {
                // The Shell keeps the folder open, and then nobody can rename
                // the folders above it.
                let handle = if watch::covers(&path) {
                    0
                } else {
                    watch(window, &path)
                };
                if sender.send(Answer::Watching(id, handle)).is_ok() {
                    post(window, LOADED);
                } else if handle != 0 {
                    unsafe {
                        let _ = SHChangeNotifyDeregister(handle);
                    }
                }
            }
        });
    }
    // Takes the next finished answer. The caller asks until there is none.
    pub fn loaded(&self) -> Option<Option<Event>> {
        let answer = self.receiver.try_recv().ok()?;
        Some(match answer {
            Answer::Sorted(id, order, original, sorted) => {
                if self.travel.get() == id && self.sort_of(&self.path()) == order {
                    if Arc::ptr_eq(&original, &self.whole.borrow()) {
                        self.update(sorted);
                        self.set_columns();
                        send(self.hwnd, LVM_ENSUREVISIBLE, 0, 0);
                    } else {
                        self.refresh();
                    }
                }
                None
            }
            Answer::Kinds => {
                self.repaint();
                None
            }
            Answer::Watching(id, handle) => {
                if id == self.travel.get() {
                    drop_watch(self.watching.replace(handle));
                    // Catches a change made between reading and watching.
                    self.refresh();
                } else {
                    drop_watch(handle);
                }
                None
            }
            Answer::Files(_, path, How::Ahead, files, _) => {
                if let Ok(mut files) = files
                    && path != *self.path.borrow()
                {
                    let (by, down) = self.sort_of(&path);
                    disk::sort(&mut files, by, down);
                    self.remember(&path, files.into());
                }
                None
            }
            Answer::Files(id, path, how, files, near) => {
                let began = self.reading.get().filter(|(own, _)| *own == id);
                if how == How::Refresh && began.is_some() {
                    self.reading.set(None);
                }
                let files = files.map(|files| self.weigh(&path, files));
                let update = how == How::Refresh || self.shown.get() == id;
                if id != self.travel.get() || update && path != *self.path.borrow() {
                    return Some(None);
                }
                match files {
                    Ok(files) if update => {
                        self.update(files.into());
                        if let Some((_, start)) = began {
                            let cost = start.elapsed().as_millis() as u32;
                            self.rested.set(Some((Instant::now(), cost.min(1000))));
                        }
                        None
                    }
                    Ok(mut files) => {
                        if near.is_some() {
                            let (by, down) = self.sort_of(&path);
                            disk::sort(&mut files, by, down);
                        }
                        self.arrive(&path, files.into(), how);
                        if let Some(name) = near
                            && let files = self.files.borrow().clone()
                            && let Some(i) = files.iter().position(|f| f.name == name)
                        {
                            self.select_only(i as i32);
                        }
                        Some(Event::Opened)
                    }
                    // The displayed folder is gone, so show the nearest one left.
                    Err(_) if update => {
                        self.cache.borrow_mut().retain(|(p, _)| *p != path);
                        if let Some(near) = near {
                            self.open(&near);
                        }
                        None
                    }
                    Err(e) => Some(Event::Failed(path, e)),
                }
            }
        })
    }
    // Opens the first folder with what has been read in the meantime.
    pub fn open_ready(&self, path: &str, ready: Ready) {
        let id = self.travel.get() + 1;
        self.travel.set(id);
        self.live.store(id, Ordering::Relaxed);
        if !ready.is_finished() || self.sort_of(path) != (Sort::Name, false) {
            self.read(id, path, How::New, Some(ready));
            return;
        }
        let Ok(Some(files)) = ready.join() else {
            self.read(id, path, How::New, None);
            return;
        };
        let files: Files = self.weigh(path, files).into();
        self.arrive(path, files.clone(), How::New);
        if let Some(app) = app() {
            app.navigated(self);
        }
        let sender = self.sender.clone();
        let window = self.hwnd.0 as usize;
        let path = path.to_string();
        std::thread::spawn(move || {
            let _com = shell::Com::new();
            if learn(files.iter()) && sender.send(Answer::Kinds).is_ok() {
                post(window, LOADED);
            }
            if absolute(&path) {
                let handle = if watch::covers(&path) {
                    0
                } else {
                    watch(window, &path)
                };
                if sender.send(Answer::Watching(id, handle)).is_ok() {
                    post(window, LOADED);
                } else {
                    drop_watch(handle);
                }
            }
        });
    }
    fn remember(&self, path: &str, files: Files) {
        let mut cache = self.cache.borrow_mut();
        cache.retain(|(p, _)| p != path);
        cache.push((path.into(), files));
        while cache.len() > FOLDERS
            || cache.len() > 1 && cache.iter().map(|(_, f)| f.len()).sum::<usize>() > FILES
        {
            cache.remove(0);
        }
    }
    fn arrive(&self, path: &str, files: Files, how: How) {
        self.leave();
        let old = self.path.replace(path.into());
        match how {
            How::Back => {
                self.back.borrow_mut().pop();
                self.next.borrow_mut().push(old.clone());
            }
            How::Next => {
                self.next.borrow_mut().pop();
                self.back.borrow_mut().push(old.clone());
            }
            How::Switch => {}
            _ if old != path && !old.is_empty() => {
                self.back.borrow_mut().push(old.clone());
                self.next.borrow_mut().clear();
            }
            _ => {}
        }
        self.end_edit(false);
        drop_watch(self.watching.replace(0));
        self.told.set([path].into_iter());
        self.pool.forget();
        self.asked.borrow_mut().clear();
        self.wanted.take();
        self.end_frame();
        self.hover.set(-1);
        self.remember(path, files.clone());
        self.filter.borrow_mut().clear();
        let files = self.sift(files);
        let child = files.iter().position(|f| f.folder && self.full(f) == old);
        self.state(-1, LVIS_SELECTED.0 | LVIS_FOCUSED.0, 0);
        // Otherwise the control scrolls the old picture for every change below,
        // which took longer than reading 5000 files.
        send(self.hwnd, WM_SETREDRAW, 0, 0);
        send(self.hwnd, LVM_SETITEMCOUNT, 0, 0);
        let size = looks::zoom(path);
        let resized = self.zoom.replace(size) != size;
        self.set_board(path == RECENT);
        if resized {
            self.apply_zoom();
        }
        *self.files.borrow_mut() = files;
        self.set_columns();
        self.make_room(self.files.borrow().len());
        send(self.hwnd, LVM_SETITEMCOUNT, self.files.borrow().len(), 0);
        send(self.hwnd, WM_SETREDRAW, 1, 0);
        // Scrolling works only from here, but one picture at the end is enough.
        self.quiet.set(true);
        self.fit();
        if how == How::Switch {
            self.return_to(self.entered.take());
        } else {
            let known = self.left.borrow().get(path).cloned();
            if let Some(mut place) = known
                && (matches!(how, How::Back | How::Next) || child.is_some())
            {
                if child.is_some() {
                    place.chosen.clear();
                }
                self.return_to(place);
            }
            if let Some(child) = child {
                self.select_only(child as i32);
            }
        }
        self.quiet.set(false);
        self.show_now();
    }
    // Notes the place in the open folder, for coming back to it.
    fn leave(&self) {
        let path = self.path();
        if path.is_empty() {
            return;
        }
        let mut chosen = Vec::new();
        let files = self.files.borrow();
        let mut i = self.next_item(-1, LVNI_SELECTED);
        while let Some(entry) = files.get(i as usize).filter(|_| chosen.len() < 200) {
            chosen.push(entry.name.clone());
            i = self.next_item(i, LVNI_SELECTED);
        }
        let view = View {
            chosen,
            top: self.scrolled(),
            ..View::new(&path)
        };
        let mut left = self.left.borrow_mut();
        if left.len() > 200 {
            left.clear();
        }
        left.insert(path, view);
    }
    // Files first: the rest of the window follows in the same message.
    fn show_now(&self) {
        self.repaint();
        unsafe {
            let _ = UpdateWindow(self.hwnd);
        }
    }
    // The folder on screen changed. Keeps the selection and the position.
    fn update(&self, files: Files) {
        if self.editing() {
            self.changed();
            return;
        }
        let files = self.sift(files);
        if **self.files.borrow() != *files {
            self.end_frame();
            let (chosen, before) = self.chosen_rows();
            let row = self.next_item(-1, LVNI_FOCUSED);
            let focused = self.at(row).map(|f| self.full(&f));
            let old = self.files.borrow().clone();
            self.remember(&self.path(), self.whole.borrow().clone());
            let is_chosen = |f: &Entry| !chosen.is_empty() && chosen.contains(&self.full(f));
            let after: Vec<bool> = files.iter().map(is_chosen).collect();
            // Each change of one row takes Windows about 30 microseconds, so
            // start with what needs the fewest: these rows, none or all.
            let differ = |i: &usize| {
                before.get(*i) == Some(&true) && after.get(*i) != Some(&true)
                    || before.get(*i) != Some(&true) && after.get(*i) == Some(&true)
            };
            let same = (0..before.len().max(after.len())).filter(differ).count();
            let on = after.iter().filter(|on| **on).count();
            let few = on.min(after.len() - on);
            let mut now = before;
            if same <= few {
                for (i, _) in now.iter().enumerate().skip(after.len()).filter(|n| *n.1) {
                    self.state(i as i32, LVIS_SELECTED.0, 0);
                }
                self.state(-1, LVIS_FOCUSED.0, 0);
                now.resize(after.len(), false);
            } else {
                self.state(-1, LVIS_SELECTED.0 | LVIS_FOCUSED.0, 0);
                now = vec![on > few; after.len()];
            }
            *self.files.borrow_mut() = files.clone();
            self.set_columns();
            send(
                self.hwnd,
                LVM_SETITEMCOUNT,
                files.len(),
                LVSICF_NOSCROLL as isize,
            );
            self.fit();
            if same > few && on > few {
                self.state(-1, LVIS_SELECTED.0, LVIS_SELECTED.0);
            }
            for (i, (now, after)) in now.iter().zip(&after).enumerate() {
                if now != after {
                    let state = if *after { LVIS_SELECTED.0 } else { 0 };
                    self.state(i as i32, LVIS_SELECTED.0, state);
                }
            }
            if let Some(path) = focused {
                let same = files.iter().position(|f| self.full(f) == path);
                // A deleted file leaves the keyboard at the one after it.
                let near = || {
                    let rows = files.iter().enumerate();
                    let rows: HashMap<_, _> = rows.map(|(i, f)| (&f.name, i)).collect();
                    let mut after = old.iter().skip(row as usize + 1);
                    let next = after.find_map(|f| rows.get(&f.name).copied());
                    next.or(files.len().checked_sub(1))
                };
                if let Some(i) = same.or_else(near) {
                    self.state(i as i32, LVIS_FOCUSED.0, LVIS_FOCUSED.0);
                    if same.is_none() {
                        send(self.hwnd, LVM_SETSELECTIONMARK, 0, i as isize);
                    }
                }
            }
            self.show_now();
        }
        let wanted = self.wanted.borrow().clone();
        if let Some((names, _)) = &wanted
            && !files.iter().any(|f| names.contains(&f.name))
            && self.whole.borrow().iter().any(|f| names.contains(&f.name))
            && let Some(app) = app()
        {
            // A new or renamed item does not match, so show everything.
            return app.show_filter(false);
        }
        if let Some((names, edit)) = wanted
            && let mut rows = (0..files.len()).filter(|i| names.contains(&files[*i].name))
            && let Some(first) = rows.next()
        {
            self.wanted.take();
            self.select_only(first as i32);
            for i in rows {
                self.state(i as i32, LVIS_SELECTED.0, LVIS_SELECTED.0);
            }
            if edit {
                self.rename();
            }
        }
    }
    // Keeps all the files and gives those that match the filter.
    fn sift(&self, files: Files) -> Files {
        *self.whole.borrow_mut() = files.clone();
        let parts = self.filter.borrow();
        if parts.is_empty() {
            return files;
        }
        let matches = |f: &&Entry| {
            let name = f.folded();
            parts.iter().all(|part| name.contains(part))
        };
        Arc::new(files.iter().filter(matches).cloned().collect())
    }
    pub fn set_filter(&self, text: &str) {
        let parts = disk::fold(&text.replace('*', " "));
        let parts = parts.split_whitespace().map(String::from).collect();
        if self.filter.replace(parts) != *self.filter.borrow() {
            let files = self.whole.borrow().clone();
            self.update(files);
        }
    }
    pub fn filtered(&self) -> (usize, usize) {
        (self.files.borrow().len(), self.whole.borrow().len())
    }
    pub fn choose_first(&self) {
        if self.next_item(-1, LVNI_SELECTED) < 0 {
            self.select_only(0);
        }
    }
    pub fn want(&self, names: Vec<String>, edit: bool) {
        *self.wanted.borrow_mut() = Some((Rc::new(names.into_iter().collect()), edit));
        self.refresh();
    }

    // Columns
    fn set_columns(&self) {
        if self.board.get() {
            return;
        }
        let path = self.path();
        let mut columns = match path.as_str() {
            PC => vec![Name, Free, Size],
            _ => vec![Name, Time, Kind, Size],
        };
        if absolute(&path) && self.files.borrow().iter().any(Entry::has_length) {
            columns.push(Length);
        }
        let width = |column: Column| {
            let saved = self.widths.borrow().get(&column).copied();
            let saved = saved.or_else(|| Some(self.px(crate::place::column(column as usize)?)));
            saved.unwrap_or(self.px(match column {
                Name => 260,
                Time => 140,
                Kind => 170,
                Size if path == PC => 120,
                Size => 100,
                Length => 80,
                Free => 120,
                Place => 440,
            }))
        };
        if self.compact.get() {
            // The least needed go first. The bar for scrolling takes some place.
            let room = self.room() - self.px(180 + 17);
            for column in [Kind, Length, Free, Time, Size] {
                let rest = columns.iter().filter(|column| **column != Name);
                if rest.map(|column| width(*column)).sum::<i32>() <= room {
                    break;
                }
                columns.retain(|other| *other != column);
            }
        }
        let header = HWND(send(self.hwnd, LVM_GETHEADER, 0, 0) as *mut _);
        if *self.columns.borrow() != columns {
            // Otherwise the header repaints itself after every single column.
            send(header, WM_SETREDRAW, 0, 0);
            for _ in 0..self.columns.borrow().len() {
                send(self.hwnd, LVM_DELETECOLUMN, 0, 0);
            }
            for (i, column) in columns.iter().enumerate() {
                let text = HSTRING::from(column.caption(&path));
                let info = LVCOLUMNW {
                    mask: LVCF_WIDTH | LVCF_TEXT | LVCF_FMT,
                    fmt: if matches!(column, Size | Length | Free) {
                        LVCFMT_RIGHT
                    } else {
                        LVCFMT_LEFT
                    },
                    cx: width(*column),
                    pszText: PWSTR(text.as_ptr().cast_mut()),
                    ..Default::default()
                };
                send(self.hwnd, LVM_INSERTCOLUMNW, i, &info as *const _ as isize);
            }
            *self.columns.borrow_mut() = columns;
            send(header, WM_SETREDRAW, 1, 0);
        }
        let (by, down) = self.sort_of(&path);
        for (i, column) in self.columns.borrow().iter().enumerate() {
            let mut item = HDITEMW {
                mask: HDI_FORMAT,
                ..Default::default()
            };
            send(header, HDM_GETITEMW, i, &mut item as *mut _ as isize);
            let old = item.fmt;
            item.fmt.0 &= !(HDF_SORTUP.0 | HDF_SORTDOWN.0);
            if absolute(&path) && sort_by(*column) == Some(by) {
                item.fmt.0 |= if down { HDF_SORTDOWN.0 } else { HDF_SORTUP.0 };
            }
            if item.fmt != old {
                send(header, HDM_SETITEMW, i, &item as *const _ as isize);
            }
        }
    }
    // A new place in the window. The control would paint itself after the move
    // and after every column, so all of that is one picture.
    pub fn stand(&self, area: &RECT, compact: bool) {
        let mut old = RECT::default();
        unsafe {
            let _ = GetWindowRect(self.hwnd, &mut old);
            let points = std::slice::from_raw_parts_mut((&raw mut old).cast::<POINT>(), 2);
            MapWindowPoints(None, Some(self.parent), points);
        }
        let shown = unsafe { GetWindowLongW(self.hwnd, GWL_STYLE) } as u32 & WS_VISIBLE.0 != 0;
        if shown && old == *area && self.compact.get() == compact {
            return self.fit();
        }
        // Asked directly, Windows leaves the control and its header out of all
        // painting, and the control does not learn about it. A hidden one must
        // first be shown, or it keeps its scroll bars and loses the header.
        let paint = |on: usize| unsafe {
            DefWindowProcW(self.hwnd, WM_SETREDRAW, WPARAM(on), LPARAM(0));
        };
        if shown {
            paint(0);
        }
        // Narrower columns come first. Otherwise a bar for scrolling to the side
        // shows up for a moment, and the control measures everything again.
        let less = (area.right - area.left) - (old.right - old.left);
        if shown && less < 0 {
            self.growth.set(less);
            self.set_compact(compact);
            self.fit();
            self.growth.set(0);
        }
        unsafe {
            let mut flags = SWP_NOREDRAW | SWP_NOCOPYBITS | SWP_NOZORDER | SWP_NOACTIVATE;
            if !shown {
                flags |= SWP_SHOWWINDOW;
            }
            let (w, h) = (area.right - area.left, area.bottom - area.top);
            let _ = SetWindowPos(self.hwnd, None, area.left, area.top, w, h, flags);
        }
        self.set_compact(compact);
        self.fit();
        if shown {
            paint(1);
        }
        unsafe {
            let how = RDW_INVALIDATE | RDW_FRAME | RDW_ALLCHILDREN;
            let _ = RedrawWindow(Some(self.hwnd), None, None, how);
        }
    }
    fn set_compact(&self, on: bool) {
        if self.compact.replace(on) != on && !on && !self.path.borrow().is_empty() {
            self.set_columns();
        }
    }
    // One column takes the space left by the others, until the user resizes it.
    pub fn fit(&self) {
        if self.compact.get() && !self.path.borrow().is_empty() {
            self.set_columns();
        }
        self.fit_in(self.room());
    }
    fn room(&self) -> i32 {
        client(self.hwnd).right + self.growth.get()
    }
    // Sets the columns for this many rows before the scroll bar appears.
    fn make_room(&self, rows: usize) {
        let mut all = RECT::default();
        let bar = unsafe {
            let _ = GetWindowRect(self.hwnd, &mut all);
            GetSystemMetrics(SM_CXVSCROLL)
        };
        let page = send(self.hwnd, LVM_GETCOUNTPERPAGE, 0, 0) as usize;
        let bar = if rows > page { bar } else { 0 };
        self.fit_in(all.right - all.left - bar);
    }
    fn fit_in(&self, room: i32) {
        if self.board.get() {
            return self.scroll_to(self.offset.get());
        }
        let wide = Name;
        if self.zoom.get() > 0 || self.widths.borrow().contains_key(&wide) {
            return;
        }
        let columns = self.columns.borrow();
        let Some(index) = columns.iter().position(|c| *c == wide) else {
            return;
        };
        let used: isize = (0..columns.len())
            .filter(|i| *i != index)
            .map(|i| send(self.hwnd, LVM_GETCOLUMNWIDTH, i, 0))
            .sum();
        let rest = (room - used as i32).max(self.px(180));
        if send(self.hwnd, LVM_GETCOLUMNWIDTH, index, 0) as i32 != rest {
            send(self.hwnd, LVM_SETCOLUMNWIDTH, index, rest as isize);
        }
    }
    fn resized(&self, index: i32) {
        if let Some(column) = self.columns.borrow().get(index as usize) {
            let width = send(self.hwnd, LVM_GETCOLUMNWIDTH, index as usize, 0);
            self.widths.borrow_mut().insert(*column, width as i32);
            // Names take the rest of the window, whatever its size next time.
            if *column != Name {
                crate::place::set_column(*column as usize, width as i32 * 96 / self.px(96));
            }
        }
        self.fit();
    }
    fn weigh(&self, path: &str, mut files: Vec<Entry>) -> Vec<Entry> {
        let (by, down) = self.sort_of(path);
        if absolute(path) && sizes::weigh(path, &mut files) && by == Sort::Size {
            disk::sort(&mut files, by, down);
        }
        files
    }
    pub fn largest_first(&self, path: &str) {
        let order = (Sort::Size, true);
        self.sorts.borrow_mut().insert(path.into(), order);
        self.set_columns();
    }
    pub fn folders(&self) -> Vec<String> {
        let files = self.files.borrow();
        let folders = files.iter().filter(|file| file.folder);
        folders.map(|file| self.full(file)).collect()
    }
    fn sort(&self, index: i32) {
        let path = self.path();
        let column = self.columns.borrow().get(index as usize).copied();
        let Some(by) = column.and_then(sort_by).filter(|_| absolute(&path)) else {
            return;
        };
        let (old, down) = self.sort_of(&path);
        // Newest and largest first is what the first click is usually for.
        let down = if old == by {
            !down
        } else {
            matches!(by, Sort::Time | Sort::Size)
        };
        looks::set_sort(&path, by, down);
        self.sorts.borrow_mut().insert(path, (by, down));
        let mut files = self.whole.borrow().clone();
        if files.len() >= 1500 {
            let id = self.travel.get();
            let sender = self.sender.clone();
            let window = self.hwnd.0 as usize;
            std::thread::spawn(move || {
                let mut out = files.as_ref().clone();
                disk::sort(&mut out, by, down);
                if sender
                    .send(Answer::Sorted(id, (by, down), files, out.into()))
                    .is_ok()
                {
                    post(window, LOADED);
                }
            });
            return;
        }
        disk::sort(Arc::<Vec<Entry>>::make_mut(&mut files), by, down);
        self.update(files);
        self.set_columns();
        send(self.hwnd, LVM_ENSUREVISIBLE, 0, 0);
    }
    // What stays in sight when the size of icons changes.
    fn kept(&self) -> i32 {
        let focused = self.next_item(-1, LVNI_FOCUSED);
        if focused >= 0 && send(self.hwnd, LVM_ISITEMVISIBLE, focused as usize, 0) != 0 {
            return focused;
        }
        let bottom = client(self.hwnd).bottom;
        let x = self.px(60);
        let mut rows = (self.px(30)..bottom).step_by(self.px(12) as usize);
        rows.find_map(|y| Some(self.hit(POINT { x, y })).filter(|index| *index >= 0))
            .unwrap_or(focused)
    }
    pub fn set_zoom(&self, size: i32) {
        let anchor = self.kept();
        self.zoom.set(size);
        if self.board.get() {
            return;
        }
        self.apply_zoom();
        if size == 0 {
            self.fit();
        }
        if anchor >= 0 {
            send(self.hwnd, LVM_ENSUREVISIBLE, anchor as usize, 0);
        }
        self.show_now();
    }
    fn apply_zoom(&self) {
        if self.board.get() {
            return;
        }
        let size = self.zoom.get();
        if size > 0 {
            let size = self.px(size).min(256);
            self.space(LVSIL_NORMAL, size, size);
            let spacing = (size + self.px(62)) << 16 | (size + self.px(24)).max(self.px(104));
            send(self.hwnd, LVM_SETICONSPACING, 0, spacing as isize);
            send(self.hwnd, LVM_SETVIEW, LV_VIEW_ICON as usize, 0);
        } else {
            send(self.hwnd, LVM_SETVIEW, LV_VIEW_DETAILS as usize, 0);
        }
    }

    // Slow facts about files
    fn fact(&self, entry: &Entry, path: String, need: Need) -> Key {
        let key = (path, entry.time, need);
        if !entry.remote()
            && !self.visuals.known.borrow().contains_key(&key)
            && self.asked.borrow_mut().insert(key.clone())
        {
            self.pool.ask(key.clone());
        }
        key
    }
    pub fn found(&self) {
        let mut any = false;
        while let Ok((key, found)) = self.results.try_recv() {
            self.asked.borrow_mut().remove(&key);
            any = true;
            if self.visuals.known.borrow().contains_key(&key) {
                continue;
            }
            if let Found::Picture(picture) = &found {
                let bytes = (picture.width * picture.height * 4) as usize;
                self.visuals
                    .picture_bytes
                    .set(self.visuals.picture_bytes.get() + bytes);
                let mut pictures = self.visuals.pictures.borrow_mut();
                pictures.push_back((key.clone(), bytes));
                while self.visuals.picture_bytes.get() > PICTURES {
                    let Some((old, bytes)) = pictures.pop_front() else {
                        break;
                    };
                    self.visuals
                        .picture_bytes
                        .set(self.visuals.picture_bytes.get() - bytes);
                    self.visuals.known.borrow_mut().remove(&old);
                }
            }
            let mut cache = self.visuals.known.borrow_mut();
            if cache.len() > 50_000 {
                cache.retain(|_, v| matches!(v, Found::Picture(_)));
            }
            cache.insert(key, found);
        }
        if any {
            self.repaint();
        }
    }
    fn draw_icon(
        &self,
        dc: HDC,
        entry: &Entry,
        path: &str,
        at: (i32, i32),
        size: i32,
        faint: bool,
    ) {
        // Programs have pictures of their own, inside their files.
        const OWN: [&str; 6] = ["exe", "lnk", "ico", "scr", "cur", "msi"];
        let end = entry.extension();
        let link = !entry.folder && end == "lnk";
        let mut shape = icons::shape(entry);
        if entry.folder && *self.path.borrow() == PC {
            shape = Shape::Drive;
        }
        if !entry.folder && OWN.contains(&end.as_str()) {
            let key = self.fact(entry, path.into(), Need::Icon(size));
            match self.visuals.known.borrow().get(&key) {
                Some(Found::Picture(picture)) => {
                    blit(dc, picture, at.0, at.1, faint);
                    if link {
                        icons::draw(dc, Shape::Link, at, size, faint);
                    }
                    return;
                }
                Some(Found::Shape(found)) => shape = *found,
                _ => {}
            }
        }
        icons::draw(dc, shape, at, size, faint);
        if link {
            icons::draw(dc, Shape::Link, at, size, faint);
        }
    }
    fn text(&self, entry: &Entry, column: Column) -> String {
        match column {
            Name => entry.name.clone(),
            Time => disk::date(entry.time),
            Kind => kind(entry),
            Size if *self.path.borrow() == PC && entry.size > 0 => disk::gigabytes(entry.size),
            Size if !entry.folder => disk::kilobytes(entry.size),
            Size if entry.folder => sizes::text(&self.full(entry)).unwrap_or_default(),
            Free if entry.size > 0 => disk::gigabytes(entry.free),
            Place => {
                let path = entry.target.as_deref().unwrap_or_default();
                let parent = Path::new(path).parent().and_then(Path::to_str);
                parent.unwrap_or_default().into()
            }
            Length if entry.has_length() => {
                let key = self.fact(entry, self.full(entry), Need::Length);
                match self.visuals.known.borrow().get(&key) {
                    Some(Found::Length(ticks)) => disk::length(*ticks),
                    _ => String::new(),
                }
            }
            _ => String::new(),
        }
    }

    // Drawing
    fn rect(&self, index: i32, part: u32) -> RECT {
        if self.board.get() {
            return self.board_rect(index);
        }
        // The control reads the requested part from the rectangle itself.
        let mut rect = RECT {
            left: part as i32,
            ..Default::default()
        };
        send(
            self.hwnd,
            LVM_GETITEMRECT,
            index as usize,
            &mut rect as *mut _ as isize,
        );
        rect
    }
    pub fn draw(&self, event: &NMLVCUSTOMDRAW, fonts: &Fonts) -> u32 {
        let draw = &event.nmcd;
        // The control also draws on its own, between frames. Those would flicker.
        // What stays is the picture carried while dragging files.
        let memory = unsafe { GetObjectType(HGDIOBJ(draw.hdc.0)) } == OBJ_MEMDC.0 as u32;
        if !memory {
            return CDRF_SKIPDEFAULT;
        }
        if draw.dwDrawStage == CDDS_PREPAINT {
            self.measure();
            return CDRF_NOTIFYITEMDRAW;
        }
        let index = draw.dwItemSpec as i32;
        let Some(entry) = self
            .at(index)
            .filter(|_| draw.dwDrawStage == CDDS_ITEMPREPAINT)
        else {
            return CDRF_DODEFAULT;
        };
        let path = self.full(&entry);
        let look = self.look(index, &entry, &path);
        if self.zoom.get() > 0 {
            let icon = self.rect(index, LVIR_ICON);
            self.draw_tile(draw.hdc, &icon, &entry, path, look, fonts);
        } else {
            let row = self.rect(index, LVIR_BOUNDS);
            self.draw_row(draw.hdc, &row, &entry, &path, look, fonts);
        }
        CDRF_SKIPDEFAULT
    }
    // Asking the control for these costs more than drawing the text, because it
    // measures the names. Once per frame is enough.
    fn measure(&self) {
        if self.zoom.get() == 0 && !self.files.borrow().is_empty() {
            let row = self.rect(0, LVIR_BOUNDS);
            self.label.set(self.rect(0, LVIR_LABEL).left - row.left);
            let widths = (0..self.columns.borrow().len())
                .map(|i| send(self.hwnd, LVM_GETCOLUMNWIDTH, i, 0) as i32);
            *self.spans.borrow_mut() = widths.collect();
        }
    }
    // Background, whether to dim the item, and whether to outline it.
    fn look(&self, index: i32, entry: &Entry, path: &str) -> (COLORREF, bool, bool) {
        let mask = (LVIS_SELECTED.0 | LVIS_FOCUSED.0) as isize;
        let state = send(self.hwnd, LVM_GETITEMSTATE, index as usize, mask) as u32;
        let active = unsafe { GetFocus() } == self.hwnd;
        let back = if state & LVIS_SELECTED.0 != 0 {
            if active { theme::CHOSEN } else { theme::HOVER }
        } else if self.hover.get() == index {
            theme::FROST
        } else {
            theme::PAPER
        };
        let cut = {
            let cut = self.cut.borrow();
            cut.1.contains(path) && cut.0 == unsafe { GetClipboardSequenceNumber() }
        };
        let faint = entry.hidden() || cut;
        (back, faint, active && state == LVIS_FOCUSED.0)
    }
    fn plate(&self, dc: HDC, area: &RECT, back: COLORREF, ring: bool) {
        let radius = self.px(5);
        if ring {
            theme::shape(dc, area, radius, theme::ACCENT, theme::PAPER);
            let inner = theme::inset(*area, self.px(1), self.px(1));
            theme::shape(dc, &inner, radius - self.px(1), back, theme::ACCENT);
        } else if back != theme::PAPER {
            theme::shape(dc, area, radius, back, theme::PAPER);
        }
    }
    fn draw_row(
        &self,
        dc: HDC,
        row: &RECT,
        entry: &Entry,
        path: &str,
        (back, faint, ring): (COLORREF, bool, bool),
        fonts: &Fonts,
    ) {
        self.plate(dc, row, back, ring);
        let small = self.px(16);
        let at = (row.left + self.px(6), (row.top + row.bottom - small) / 2);
        self.draw_icon(dc, entry, path, at, small, faint);
        let mut left = row.left;
        for (column, width) in self.columns.borrow().iter().zip(&*self.spans.borrow()) {
            let first = *column == Name;
            let area = RECT {
                left: if first {
                    left + self.label.get() + self.px(2)
                } else {
                    left + self.px(6)
                },
                right: left + width - self.px(6),
                ..*row
            };
            let color = if first && !faint {
                theme::INK
            } else {
                theme::MUTED
            };
            let align = if matches!(column, Size | Length | Free) {
                DT_RIGHT
            } else {
                DT_LEFT
            };
            let text = self.text(entry, *column);
            theme::label(dc, &text, &area, fonts.tree, color, align);
            left += width;
        }
    }
    // The picture and the name, from the place of the icon.
    fn whole_tile(&self, icon: &RECT) -> RECT {
        let size = self.px(self.zoom.get()).min(256);
        let middle = (icon.left + icon.right) / 2;
        let half = (size / 2 + self.px(8)).max(self.px(48));
        let top = icon.top + ((icon.bottom - icon.top - size) / 2).max(0);
        RECT {
            left: middle - half,
            top: icon.top,
            right: middle + half,
            bottom: top + size + self.px(42),
        }
    }
    fn draw_tile(
        &self,
        dc: HDC,
        icon: &RECT,
        entry: &Entry,
        path: String,
        (back, faint, ring): (COLORREF, bool, bool),
        fonts: &Fonts,
    ) {
        let size = self.px(self.zoom.get()).min(256);
        let middle = (icon.left + icon.right) / 2;
        let top = icon.top + ((icon.bottom - icon.top - size) / 2).max(0);
        let plate = self.whole_tile(icon);
        self.plate(dc, &plate, back, ring);
        let end = entry.extension();
        let key = (icons::shape(entry).has_thumbnail() && !end.is_empty() && end != "lnk")
            .then(|| self.fact(entry, path.clone(), Need::Thumbnail(size)));
        let known = self.visuals.known.borrow();
        let mut info = String::new();
        if let Some(Found::Picture(picture)) = key.and_then(|key| known.get(&key)) {
            // Deliver the thumbnail first. Only request details for visible large tiles or hover.
            let large = size >= self.px(96);
            if large || back == theme::FROST {
                info.clone_from(&picture.info);
                if info.is_empty() {
                    let details = self.fact(entry, path.clone(), Need::Metadata);
                    if let Some(Found::Metadata(label)) = known.get(&details) {
                        info.clone_from(label);
                    }
                }
                if size >= self.px(160) && !info.is_empty() {
                    if entry.size < 1048576 {
                        info.push_str(&format!(" · {} KB", entry.size.div_ceil(1024)));
                    } else {
                        info.push_str(&format!(" · {:.1} MB", entry.size as f64 / 1048576.0));
                    }
                }
            }
            blit(
                dc,
                picture,
                middle - picture.width / 2,
                top + (size - picture.height) / 2,
                false,
            );
        } else {
            drop(known);
            let large = if size > self.px(48) {
                size * 5 / 8
            } else {
                size * 5 / 6
            };
            let at = (middle - large / 2, top + (size - large) / 2);
            self.draw_icon(dc, entry, &path, at, large, faint);
        }
        let mut text: Vec<u16> = entry.name.encode_utf16().collect();
        let mut area = RECT {
            left: plate.left + self.px(4),
            top: top + size + self.px(4),
            right: plate.right - self.px(4),
            bottom: plate.bottom - self.px(2),
        };
        unsafe {
            let old = SelectObject(dc, fonts.tree.into());
            SetBkMode(dc, TRANSPARENT);
            if !info.is_empty() {
                let mut row = area;
                row.top += self.px(18);
                area.bottom = row.top;
                SetTextColor(dc, theme::MUTED);
                DrawTextW(
                    dc,
                    &mut info.encode_utf16().collect::<Vec<_>>(),
                    &mut row,
                    DT_CENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                );
            }
            SetTextColor(dc, if faint { theme::MUTED } else { theme::INK });
            DrawTextW(
                dc,
                &mut text,
                &mut area,
                DT_CENTER | DT_WORDBREAK | DT_EDITCONTROL | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
            SelectObject(dc, old);
        }
    }

    // Notifications of the control
    pub fn notify(&self, lp: LPARAM, fonts: &Fonts) -> isize {
        unsafe {
            let header = &*(lp.0 as *const NMHDR);
            match header.code {
                NM_CUSTOMDRAW => {
                    return self.draw(&*(lp.0 as *const NMLVCUSTOMDRAW), fonts) as isize;
                }
                LVN_GETDISPINFOW => {
                    let item = &mut (*(lp.0 as *mut NMLVDISPINFOW)).item;
                    if item.mask.contains(LVIF_TEXT)
                        && item.cchTextMax > 0
                        && let Some(entry) = self.at(item.iItem)
                        && let Some(column) =
                            self.columns.borrow().get(item.iSubItem as usize).copied()
                    {
                        let room = item.cchTextMax as usize;
                        let output = std::slice::from_raw_parts_mut(item.pszText.0, room);
                        let text = self.text(&entry, column);
                        let mut n = 0;
                        for unit in text.encode_utf16().take(room - 1) {
                            output[n] = unit;
                            n += 1;
                        }
                        output[n] = 0;
                    }
                }
                LVN_ODFINDITEMW => {
                    let find = &*(lp.0 as *const NMLVFINDITEMW);
                    if find.lvfi.flags.0 & (LVFI_STRING.0 | LVFI_PARTIAL.0) == 0 {
                        return -1;
                    }
                    let Ok(typed) = find.lvfi.psz.to_string() else {
                        return -1;
                    };
                    let typed = disk::fold(&typed);
                    let files = self.files.borrow();
                    let n = files.len();
                    let start = find.iStart.max(0) as usize;
                    return (0..n)
                        .map(|i| (start + i) % n)
                        .find(|i| disk::fold(&files[*i].name).starts_with(&typed))
                        .map_or(-1, |i| i as isize);
                }
                LVN_COLUMNCLICK => self.sort((*(lp.0 as *const NMLISTVIEW)).iSubItem),
                LVN_ITEMCHANGED => {
                    let change = &*(lp.0 as *const NMLISTVIEW);
                    if self.board.get() {
                        self.repaint();
                    }
                    if change.uNewState & LVIS_FOCUSED.0 != 0 {
                        self.look_ahead(change.iItem);
                    }
                    if let Some(app) = app() {
                        app.preview_moved();
                    }
                }
                LVN_GETEMPTYMARKUP => {
                    let markup = &mut *(lp.0 as *mut NMLVEMPTYMARKUP);
                    // Nothing has been read yet, so the folder may not be empty.
                    if self.path.borrow().is_empty() {
                        return 0;
                    }
                    let text = self.nothing();
                    markup.dwFlags = EMF_CENTERED;
                    for (i, unit) in text.encode_utf16().chain([0]).enumerate() {
                        markup.szMarkup[i] = unit;
                    }
                    return 1;
                }
                // A second click on a chosen name. The field is ours.
                LVN_BEGINLABELEDITW => {
                    let _ = PostMessageW(Some(self.hwnd), editor::NAME, WPARAM(0), LPARAM(0));
                    return 1;
                }
                // The frame is ours too, once the control finishes with the mouse.
                LVN_MARQUEEBEGIN => {
                    let from = self.pressed.get();
                    let from = LPARAM((from.y << 16 | from.x & 0xffff) as isize);
                    let _ = PostMessageW(Some(self.hwnd), frame::BEGIN, WPARAM(0), from);
                    return 1;
                }
                LVN_BEGINDRAG | LVN_BEGINRDRAG => self.drag(),
                _ => {}
            }
        }
        0
    }
    // Reads a pointed or focused folder before it gets opened.
    fn look_ahead(&self, index: i32) {
        if let Some(entry) = self.at(index)
            && entry.folder
            && !entry.remote()
        {
            let path = self.full(&entry);
            if !self.cache.borrow().iter().any(|(p, _)| *p == path) {
                let _ = self.ahead.send(path);
            }
        }
    }
    pub fn hit(&self, point: POINT) -> i32 {
        if self.board.get() {
            return match self.spot(point) {
                Spot::Item(index) => index,
                _ => -1,
            };
        }
        let mut hit = LVHITTESTINFO {
            pt: point,
            ..Default::default()
        };
        send(self.hwnd, LVM_HITTEST, 0, &mut hit as *mut _ as isize) as i32
    }
    pub fn point_at(&self, index: i32) {
        let old = self.hover.replace(index);
        if old != index {
            if self.board.get() {
                self.repaint();
            }
            for i in [old, index] {
                if i >= 0 {
                    send(self.hwnd, LVM_REDRAWITEMS, i as usize, i as isize);
                }
            }
            self.look_ahead(index);
        }
    }
    pub fn folder_at(&self, index: i32) -> Option<String> {
        self.at(index)
            .filter(|entry| entry.folder)
            .map(|entry| self.full(&entry))
    }
    // Where to show a menu opened with the keyboard.
    pub fn anchor(&self) -> POINT {
        let index = self.next_item(-1, LVNI_SELECTED);
        let mut point = POINT {
            x: self.px(40),
            y: self.px(40),
        };
        if index >= 0 {
            let rect = self.rect(index, LVIR_LABEL);
            let bottom = client(self.hwnd).bottom;
            point = POINT {
                x: rect.left + self.px(12),
                y: rect.bottom.clamp(self.px(26), bottom.max(self.px(26))),
            };
        }
        unsafe {
            let _ = ClientToScreen(self.hwnd, &mut point);
        }
        point
    }
    fn drag(&self) {
        let paths: Vec<_> = self.selected().into_iter().map(|(p, _)| p).collect();
        if paths.is_empty() {
            return;
        }
        let Ok(data) = shell::dragged(&paths) else {
            return;
        };
        crate::drop::mark(&data);
        *self.dragged.borrow_mut() = paths;
        unsafe {
            let effects = DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK;
            let _ = SHDoDragDrop(Some(self.hwnd), &data, None, effects);
        }
        self.dragged.borrow_mut().clear();
        self.changed();
    }
}
impl Drop for List {
    fn drop(&mut self) {
        let handle = self.watching.get();
        if handle != 0 {
            unsafe {
                let _ = SHChangeNotifyDeregister(handle);
            }
        }
    }
}

pub fn join(folder: &str, entry: &Entry) -> String {
    if let Some(path) = &entry.target {
        return path.clone();
    }
    format!(r"{}\{}", folder.trim_end_matches('\\'), entry.name)
}

fn sort_by(column: Column) -> Option<Sort> {
    Some(match column {
        Name => Sort::Name,
        Time => Sort::Time,
        Kind => Sort::Kind,
        Size => Sort::Size,
        _ => return None,
    })
}

pub fn blit(dc: HDC, picture: &Picture, x: i32, y: i32, faint: bool) {
    let (w, h) = (picture.width, picture.height);
    unsafe {
        let source = CreateCompatibleDC(Some(dc));
        let old = SelectObject(source, picture.bitmap.into());
        if picture.alpha {
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                SourceConstantAlpha: if faint { 128 } else { 255 },
                AlphaFormat: AC_SRC_ALPHA as u8,
                ..Default::default()
            };
            let _ = AlphaBlend(dc, x, y, w, h, source, 0, 0, w, h, blend);
        } else {
            let _ = BitBlt(dc, x, y, w, h, Some(source), 0, 0, SRCCOPY);
        }
        SelectObject(source, old);
        let _ = DeleteDC(source);
    }
}

extern "system" fn list_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    unsafe {
        if msg == WM_NCDESTROY {
            let _ = RemoveWindowSubclass(hwnd, Some(list_proc), id);
        }
        let Some(app) = app() else {
            return DefSubclassProc(hwnd, msg, wp, lp);
        };
        let Some(list) = app.list_of(hwnd) else {
            return DefSubclassProc(hwnd, msg, wp, lp);
        };
        match msg {
            WM_SETFOCUS | WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => app.activate(hwnd),
            LOADED => {
                app.loaded(&list);
                return LRESULT(0);
            }
            FOUND => {
                list.found();
                return LRESULT(0);
            }
            CHANGED => {
                list.notified(wp, lp);
                return LRESULT(0);
            }
            TOLD => {
                list.told.take();
                list.changed();
                return LRESULT(0);
            }
            WM_TIMER if wp.0 == TIMER => {
                list.timer();
                return LRESULT(0);
            }
            _ => {}
        }
        if msg == editor::NAME {
            list.rename();
            return LRESULT(0);
        }
        if list.editing()
            && let Some(answer) = list.edit_message(msg, wp, lp)
        {
            return LRESULT(answer);
        }
        let point = POINT {
            x: lp.0 as i16 as i32,
            y: (lp.0 >> 16) as i16 as i32,
        };
        if let Some(answer) = list.frame_message(msg, wp, lp) {
            return LRESULT(answer);
        }
        let board = list.board.get();
        if board && let Some(answer) = list.board_message(&app.fonts, msg, wp, lp) {
            return LRESULT(answer);
        }
        match msg {
            WM_MOUSEMOVE => {
                if list.hover.get() < 0 {
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut track);
                }
                if board {
                    list.point_at(match list.spot(point) {
                        Spot::Item(index) => index,
                        Spot::Heading(group) => -2 - group as i32,
                        Spot::Nothing => -1,
                    });
                    return LRESULT(0);
                }
                list.point_at(list.hit(point));
            }
            WM_MOUSELEAVE => list.point_at(-1),
            WM_PAINT if list.quiet.get() => {
                let (mut part, mut all) = (RECT::default(), RECT::default());
                let _ = GetUpdateRect(hwnd, Some(&mut part), false);
                let _ = UnionRect(&mut all, &list.owed.get(), &part);
                list.owed.set(all);
                let _ = ValidateRect(Some(hwnd), None);
                return LRESULT(0);
            }
            // The control slides there in steps of 9 pixels and paints each of
            // them, 33 pictures for one turn of the wheel. Here it is one.
            WM_VSCROLL | WM_HSCROLL | WM_MOUSEWHEEL | WM_KEYDOWN | LVM_SCROLL
            | LVM_ENSUREVISIBLE
                if !list.quiet.replace(true) =>
            {
                list.owed.take();
                let place = || GetScrollPos(hwnd, SB_VERT);
                let old = place();
                let result = DefSubclassProc(hwnd, msg, wp, lp);
                list.quiet.set(false);
                let part = list.owed.take();
                if part != RECT::default() {
                    let _ = InvalidateRect(
                        Some(hwnd),
                        (place() == old).then_some(&raw const part),
                        false,
                    );
                    let _ = UpdateWindow(hwnd);
                }
                return result;
            }
            WM_PAINT => {
                list.paint(&app.fonts);
                return LRESULT(0);
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_LBUTTONDOWN => list.pressed.set(point),
            frame::BEGIN => {
                if GetKeyState(VK_LBUTTON.0 as i32) < 0 || cfg!(test) {
                    let more = crate::key_down(VK_CONTROL) || crate::key_down(VK_SHIFT);
                    list.start_frame(point, more);
                }
                return LRESULT(0);
            }
            WM_CONTEXTMENU if wp.0 == hwnd.0 as usize => {
                menu::open(&app, lp);
                return LRESULT(0);
            }
            WM_NOTIFY if (*(lp.0 as *const NMHDR)).code == HDN_ENDTRACKW => {
                let index = (*(lp.0 as *const NMHEADERW)).iItem;
                let result = DefSubclassProc(hwnd, msg, wp, lp);
                list.resized(index);
                return result;
            }
            _ => {}
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }
}
