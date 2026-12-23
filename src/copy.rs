// Fast copying and moving on local disks. Only plain files that collide with
// nothing are handled here. Whatever needs a question or special care is
// returned, so that Windows can handle it with its own messages.
use crate::{disk, places};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    ffi::c_void,
    fs, io,
    os::windows::fs::{FileTimesExt, MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed},
        mpsc::{RecvTimeoutError, channel},
    },
    time::{Duration, Instant, SystemTime},
};
use windows::{
    Win32::{
        Foundation::{HANDLE, HWND},
        Storage::FileSystem::*,
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
        UI::Shell::*,
    },
    core::{GUID, HSTRING, w},
};

// CLSID_ProgressDialog, missing in the windows crate.
const PROGRESS_DIALOG: GUID = GUID::from_u128(0xf8383852_fcd3_11d1_a6b9_006097df5bd4);
const WORKERS: usize = 4;
// Larger files go one at a time, because a disk reads one of them fastest.
const LARGE: u64 = 16 << 20;
const DIALOG_AFTER: Duration = Duration::from_millis(600);
// Links and files kept in the cloud.
pub const SPECIAL: u32 = FILE_ATTRIBUTE_REPARSE_POINT.0
    | FILE_ATTRIBUTE_OFFLINE.0
    | FILE_ATTRIBUTE_RECALL_ON_OPEN.0
    | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0;
const FOLDER_LOOKS: u32 =
    FILE_ATTRIBUTE_READONLY.0 | FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0;

#[derive(Default)]
pub struct Outcome {
    // New files and folders directly in the target folder.
    pub created: Vec<String>,
    // Old and new places. Whole items, or single files of an unfinished one.
    pub moved: Vec<(String, String)>,
    // Source folders to remove once Windows has moved the rest out of them.
    pub husks: Vec<PathBuf>,
    // Chosen items that were not touched.
    pub left: Vec<String>,
    // Single files that failed and the folders they belong to.
    pub failed: Vec<(String, String)>,
    pub cancelled: bool,
    // Something was deleted for good.
    pub erased: bool,
}

pub struct Folder {
    pub from: PathBuf,
    to: PathBuf,
    data: fs::Metadata,
    item: usize,
}
pub struct File {
    pub from: PathBuf,
    to: PathBuf,
    pub data: fs::Metadata,
    pub item: usize,
    top: bool,
}

pub fn special() -> io::Error {
    io::ErrorKind::Unsupported.into()
}
pub fn wide(path: &str) -> PathBuf {
    disk::wide_path(path).into()
}
// The form people and the Shell use, without the long path prefix.
pub fn plain(path: &Path) -> String {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\UNC\") {
        Some(rest) => format!(r"\\{rest}"),
        None => text.strip_prefix(r"\\?\").unwrap_or(&text).into(),
    }
}

// Lists everything before the first write, so a copy never copies itself.
// Inner folders come before the ones that hold them.
pub fn walk(
    from: PathBuf,
    to: PathBuf,
    data: fs::Metadata,
    item: usize,
    folders: &mut Vec<Folder>,
    files: &mut Vec<File>,
) -> io::Result<()> {
    for entry in fs::read_dir(&from)? {
        let entry = entry?;
        let data = entry.metadata()?;
        if data.file_attributes() & SPECIAL != 0 {
            return Err(special());
        }
        let (from, to) = (entry.path(), to.join(entry.file_name()));
        if data.is_dir() {
            walk(from, to, data, item, folders, files)?;
        } else {
            files.push(File {
                from,
                to,
                data,
                item,
                top: false,
            });
        }
    }
    folders.push(Folder {
        from,
        to,
        data,
        item,
    });
    Ok(())
}

// Remembers the kind of each drive, so that Windows is asked once.
#[derive(Default)]
struct Drives(RefCell<HashMap<String, bool>>);
impl Drives {
    fn local(&self, path: &str) -> bool {
        let root = root(path);
        let ask = |root: &String| {
            root.ends_with(r":\") && unsafe { GetDriveTypeW(&HSTRING::from(root)) } == 3
        };
        let mut known = self.0.borrow_mut();
        *known.entry(root).or_insert_with_key(ask)
    }
}

pub struct Shared {
    next: AtomicUsize,
    bytes: AtomicU64,
    count: AtomicUsize,
    stop: AtomicBool,
    large: Mutex<()>,
    failed: Mutex<Vec<usize>>,
}
pub struct Finished {
    reached: usize,
    failed: Vec<usize>,
    pub cancelled: bool,
}
impl Finished {
    pub fn ok(&self, index: usize) -> bool {
        index < self.reached && self.failed.binary_search(&index).is_err()
    }
}

// Runs one task per item on a few threads. Long work shows a progress window.
pub fn pool<T: Sync>(
    hwnd: HWND,
    title: &str,
    place: &str,
    items: &[T],
    bytes: u64,
    task: impl Fn(&T, &Shared) -> bool + Sync,
) -> Finished {
    crew(WORKERS, hwnd, title, place, items, bytes, task)
}
fn crew<T: Sync>(
    workers: usize,
    hwnd: HWND,
    title: &str,
    place: &str,
    items: &[T],
    bytes: u64,
    task: impl Fn(&T, &Shared) -> bool + Sync,
) -> Finished {
    let start = Instant::now();
    let shared = Shared {
        next: AtomicUsize::new(0),
        bytes: AtomicU64::new(0),
        count: AtomicUsize::new(0),
        stop: AtomicBool::new(false),
        large: Mutex::new(()),
        failed: Mutex::default(),
    };
    std::thread::scope(|scope| {
        let (sender, ended) = channel::<()>();
        for _ in 0..workers.min(items.len()) {
            let sender = sender.clone();
            let (shared, task) = (&shared, &task);
            scope.spawn(move || {
                let _sender = sender;
                while !shared.stop.load(Relaxed) {
                    let index = shared.next.fetch_add(1, Relaxed);
                    let Some(item) = items.get(index) else {
                        return;
                    };
                    if !task(item, shared) {
                        shared.failed.lock().unwrap().push(index);
                    }
                    shared.count.fetch_add(1, Relaxed);
                }
            });
        }
        drop(sender);
        let mut window = None;
        // The channel closes together with the last worker.
        while ended.recv_timeout(Duration::from_millis(50)) == Err(RecvTimeoutError::Timeout) {
            if window.is_none() && start.elapsed() > DIALOG_AFTER {
                window = Some(dialog(hwnd, title, place));
            }
            if let Some(Some(window)) = &window {
                let count = shared.count.load(Relaxed);
                let text = HSTRING::from(format!("Pliki: {count} z {}", items.len()));
                unsafe {
                    let _ = window.SetLine(2, &text, false, None);
                    // Empty files count too.
                    let now = shared.bytes.load(Relaxed) + count as u64;
                    let _ = window.SetProgress64(now, bytes + items.len() as u64);
                    if window.HasUserCancelled().as_bool() {
                        shared.stop.store(true, Relaxed);
                    }
                }
            }
        }
        if let Some(Some(window)) = window {
            unsafe {
                let _ = window.StopProgressDialog();
            }
        }
    });
    let mut failed = shared.failed.into_inner().unwrap();
    failed.sort_unstable();
    Finished {
        reached: shared.next.into_inner().min(items.len()),
        failed,
        cancelled: shared.stop.into_inner(),
    }
}

struct Progress<'a> {
    shared: &'a Shared,
    seen: Cell<u64>,
}
unsafe extern "system" fn progress(
    _: i64,
    done: i64,
    _: i64,
    _: i64,
    _: u32,
    _: LPPROGRESS_ROUTINE_CALLBACK_REASON,
    _: HANDLE,
    _: HANDLE,
    data: *const c_void,
) -> COPYPROGRESSROUTINE_PROGRESS {
    let progress = unsafe { &*data.cast::<Progress>() };
    let before = progress.seen.replace(done as u64);
    let more = (done as u64).saturating_sub(before);
    progress.shared.bytes.fetch_add(more, Relaxed);
    if progress.shared.stop.load(Relaxed) {
        // Removes the unfinished copy.
        PROGRESS_CANCEL
    } else {
        PROGRESS_CONTINUE
    }
}

// Copying gives a file a new creation date. Moving should not.
fn keep_created(path: &Path, data: &fs::Metadata) {
    let access = FILE_WRITE_ATTRIBUTES.0;
    let folder = FILE_FLAG_BACKUP_SEMANTICS.0;
    let mut options = fs::OpenOptions::new();
    options.access_mode(access).custom_flags(folder);
    if let (Ok(file), Ok(created)) = (options.open(path), data.created()) {
        let mut times = fs::FileTimes::new().set_created(created);
        if data.is_dir()
            && let Ok(modified) = data.modified()
        {
            times = times.set_modified(modified);
        }
        let _ = file.set_times(times);
    }
}

fn copy(file: &File, shared: &Shared, moving: bool) -> bool {
    let _alone = (file.data.len() >= LARGE).then(|| shared.large.lock().unwrap());
    let progress_data = Progress {
        shared,
        seen: Cell::new(0),
    };
    let result = unsafe {
        CopyFileExW(
            &HSTRING::from(file.from.as_os_str()),
            &HSTRING::from(file.to.as_os_str()),
            Some(progress),
            Some((&raw const progress_data).cast()),
            None,
            // Never overwrites, even if the file has just appeared.
            COPY_FILE_FAIL_IF_EXISTS,
        )
    };
    if result.is_ok() && moving {
        keep_created(&file.to, &file.data);
    }
    result.is_ok()
}

pub fn erase(path: &Path) -> bool {
    fs::remove_file(path).is_ok() || {
        let name = HSTRING::from(path.as_os_str());
        // Read-only files refuse at first.
        let attributes = unsafe { GetFileAttributesW(&name) };
        attributes != u32::MAX
            && attributes & FILE_ATTRIBUTE_READONLY.0 != 0
            && unsafe { SetFileAttributesW(&name, FILE_ATTRIBUTE_NORMAL) }.is_ok()
            && (fs::remove_file(path).is_ok() || {
                let old = FILE_FLAGS_AND_ATTRIBUTES(attributes);
                let _ = unsafe { SetFileAttributesW(&name, old) };
                false
            })
    }
}
pub fn erase_folder(path: &Path) -> bool {
    // Fails for a folder that is not empty, so nothing new is ever lost.
    fs::remove_dir(path).is_ok() || {
        let name = HSTRING::from(path.as_os_str());
        let empty = fs::read_dir(path).is_ok_and(|mut inside| inside.next().is_none());
        empty
            && unsafe { SetFileAttributesW(&name, FILE_ATTRIBUTE_NORMAL) }.is_ok()
            && fs::remove_dir(path).is_ok()
    }
}
fn stamp(data: &fs::Metadata) -> (u64, Option<SystemTime>) {
    (data.len(), data.modified().ok())
}
// Removes the original after copying. If that fails or the original has
// changed meanwhile, the copy goes away and Windows starts over.
fn hand_over(file: &File) -> bool {
    let same = fs::symlink_metadata(&file.from).is_ok_and(|now| stamp(&now) == stamp(&file.data));
    if same && erase(&file.from) {
        return true;
    }
    if fs::symlink_metadata(&file.from).is_ok() {
        erase(&file.to);
    }
    false
}

pub fn notify(dirs: impl IntoIterator<Item = String>) {
    let mut told = HashSet::new();
    for dir in dirs {
        if told.insert(dir.to_lowercase()) {
            let text = HSTRING::from(dir);
            let text = Some(text.as_ptr().cast());
            unsafe { SHChangeNotify(SHCNE_UPDATEDIR, SHCNF_PATHW, text, None) }
        }
    }
}
pub fn parents(paths: &[String]) -> impl Iterator<Item = String> {
    let parent = |path: &String| Path::new(path).parent()?.to_str().map(String::from);
    paths.iter().filter_map(parent)
}

// A plain rename, which also refuses to replace anything.
pub fn rename(old: &str, new: &str) -> bool {
    let (from, to) = (wide(old), wide(new));
    let (from, to) = (
        HSTRING::from(from.as_os_str()),
        HSTRING::from(to.as_os_str()),
    );
    unsafe { MoveFileExW(&from, &to, MOVE_FILE_FLAGS(0)) }.is_ok()
}

fn dialog(hwnd: HWND, title: &str, place: &str) -> Option<IProgressDialog> {
    unsafe {
        let dialog: IProgressDialog =
            CoCreateInstance(&PROGRESS_DIALOG, None, CLSCTX_INPROC_SERVER).ok()?;
        dialog.SetTitle(&HSTRING::from(title)).ok()?;
        let text = HSTRING::from(place);
        let _ = dialog.SetLine(1, &text, true, None);
        let _ = dialog.SetCancelMsg(w!("Przerywanie…"), None);
        let flags = PROGDLG_AUTOTIME | PROGDLG_NOMINIMIZE;
        dialog
            .StartProgressDialog(Some(hwnd), None, flags, None)
            .ok()?;
        Some(dialog)
    }
}

fn root(path: &str) -> String {
    path.chars().take(3).collect::<String>().to_uppercase()
}
// Other file systems would lose a part of the properties of a file.
fn ntfs(path: &str) -> bool {
    let mut name = [0u16; 16];
    let root = HSTRING::from(root(path));
    let read = unsafe { GetVolumeInformationW(&root, None, None, None, None, Some(&mut name)) };
    read.is_ok() && String::from_utf16_lossy(&name).trim_end_matches('\0') == "NTFS"
}

pub fn relocate(hwnd: HWND, paths: &[String], dir: &str) -> Outcome {
    let (near, far): (Vec<_>, Vec<_>) = paths.iter().cloned().partition(|p| root(p) == root(dir));
    let target = |path: &str| plain(&wide(dir).join(places::label(path)));
    let here = Drives::default().local(dir);
    let move_one = |path: &String, _: &Shared| {
        let looks = FILE_ATTRIBUTE_READONLY.0 | FILE_ATTRIBUTE_SYSTEM.0;
        // Such folders may be Documents or Pictures, which Windows keeps track of.
        fs::symlink_metadata(wide(path)).is_ok_and(|data| {
            let attributes = data.file_attributes();
            attributes & SPECIAL == 0 && !(data.is_dir() && attributes & looks != 0)
        }) && here
            && places::label(path) != path
            && rename(path, &target(path))
    };
    let place = format!("Do: {dir}");
    // Renames in one folder wait for each other, so more threads only get in
    // the way: 1000 files took over 5 s on four of them.
    let done = crew(1, hwnd, "Przenoszenie", &place, &near, 0, move_one);
    let mut outcome = Outcome::default();
    if !done.cancelled && !far.is_empty() {
        if ntfs(dir)
            && far
                .iter()
                .map(|p| root(p))
                .collect::<HashSet<_>>()
                .iter()
                .all(|p| ntfs(p))
        {
            outcome = transfer(hwnd, &far, dir, true);
        } else {
            outcome.left = far;
        }
    }
    outcome.cancelled |= done.cancelled;
    for (index, path) in near.iter().enumerate() {
        if done.ok(index) {
            outcome.moved.push((path.clone(), target(path)));
        } else {
            outcome.left.push(path.clone());
        }
    }
    if !outcome.moved.is_empty() {
        notify(parents(paths).chain([dir.to_string()]));
    }
    outcome
}

pub fn run(hwnd: HWND, paths: &[String], dir: &str) -> Outcome {
    let outcome = transfer(hwnd, paths, dir, false);
    if !outcome.created.is_empty() {
        notify([dir.to_string()]);
    }
    outcome
}

fn transfer(hwnd: HWND, paths: &[String], dir: &str, moving: bool) -> Outcome {
    let mut outcome = Outcome::default();
    let drives = Drives::default();
    let (mut folders, mut files) = (Vec::<Folder>::new(), Vec::<File>::new());
    let mut names = HashSet::new();
    let base = wide(dir);
    for (item, path) in paths.iter().enumerate() {
        let name = places::label(path);
        let (from, to) = (wide(path), base.join(name));
        let plan = || -> io::Result<(Vec<Folder>, Vec<File>)> {
            let below = format!(r"{}\", dir.trim_end_matches('\\')).to_lowercase();
            let source = format!(r"{}\", path.trim_end_matches('\\')).to_lowercase();
            let data = fs::symlink_metadata(&from)?;
            if !drives.local(path)
                || !drives.local(dir)
                || name == path
                || below.starts_with(&source)
                || data.file_attributes() & SPECIAL != 0
                || moving
                    && data.is_dir()
                    && data.file_attributes() & FOLDER_LOOKS & !FILE_ATTRIBUTE_HIDDEN.0 != 0
                || fs::symlink_metadata(&to).is_ok()
            {
                return Err(special());
            }
            let (mut folders, mut files) = (Vec::new(), Vec::new());
            if data.is_dir() {
                walk(from, to.clone(), data, item, &mut folders, &mut files)?;
                // Outer folders first.
                folders.reverse();
            } else {
                files.push(File {
                    from,
                    to: to.clone(),
                    data,
                    item,
                    top: true,
                });
            }
            Ok((folders, files))
        };
        match plan() {
            Ok(_) if !names.insert(name.to_lowercase()) => outcome.left.push(path.clone()),
            Ok((mut inner, mut content)) => {
                folders.append(&mut inner);
                files.append(&mut content);
            }
            Err(_) => outcome.left.push(path.clone()),
        }
    }

    let total: u64 = files.iter().map(|file| file.data.len()).sum();
    let mut free = 0;
    let room = unsafe { GetDiskFreeSpaceExW(&HSTRING::from(dir), Some(&mut free), None, None) };
    if room.is_ok() && free < total {
        // Windows explains it and lets the user make room.
        outcome.left = paths.to_vec();
        return outcome;
    }

    // Items that got moved completely.
    let mut whole = vec![true; paths.len()];
    let mut refused: Option<PathBuf> = None;
    let mut made = Vec::new();
    for folder in folders {
        if refused.as_ref().is_some_and(|r| folder.to.starts_with(r)) {
            continue;
        }
        let top = folder.to.parent() == Some(&base);
        if fs::create_dir(&folder.to).is_ok() {
            if top && !moving {
                outcome.created.push(plain(&folder.to));
            }
            made.push(folder);
            continue;
        }
        let from = plain(&folder.from);
        whole[folder.item] = false;
        if top {
            outcome.left.push(from);
        } else {
            let parent = folder.to.parent().map(plain).unwrap_or_default();
            outcome.failed.push((from, parent));
        }
        files.retain(|file| !file.to.starts_with(&folder.to));
        refused = Some(folder.to);
    }

    // Many small files first, so that a large one does not hold them up.
    files.sort_by_key(|file| file.data.len() >= LARGE);
    let title = if moving { "Przenoszenie" } else { "Kopiowanie" };
    let place = format!("Do: {dir}");
    let task = |file: &File, shared: &Shared| copy(file, shared, moving);
    let copied = pool(hwnd, title, &place, &files, total, task);
    outcome.cancelled = copied.cancelled;

    // Originals go away only after everything else has been copied.
    let ready: Vec<_> = (0..files.len()).filter(|i| copied.ok(*i)).collect();
    let mut gone = vec![false; files.len()];
    if moving {
        let handed = pool(hwnd, title, &place, &ready, 0, |i, _| hand_over(&files[*i]));
        outcome.cancelled |= handed.cancelled;
        for (n, index) in ready.iter().enumerate() {
            gone[*index] = handed.ok(n);
        }
    }
    for (index, file) in files.iter().enumerate() {
        let good = if moving {
            gone[index]
        } else {
            copied.ok(index)
        };
        whole[file.item] &= good;
        if good {
            if file.top && !moving {
                outcome.created.push(plain(&file.to));
            }
        } else if !outcome.cancelled {
            let parent = file.to.parent().map(plain).unwrap_or_default();
            outcome.failed.push((plain(&file.from), parent));
        } else if moving && copied.ok(index) && fs::symlink_metadata(&file.from).is_ok() {
            // Interrupted before the original went away. Keep only that one.
            erase(&file.to);
        }
    }
    for folder in made.iter().rev() {
        let looks = folder.data.file_attributes() & FOLDER_LOOKS;
        if looks != 0 {
            let path = HSTRING::from(folder.to.as_os_str());
            unsafe {
                let _ = SetFileAttributesW(&path, FILE_FLAGS_AND_ATTRIBUTES(looks));
            }
        }
        if moving {
            keep_created(&folder.to, &folder.data);
            if whole[folder.item] && !erase_folder(&folder.from) {
                // Something new has appeared inside.
                whole[folder.item] = false;
            }
            if !whole[folder.item] {
                if outcome.cancelled {
                    // Nothing got here before the user stopped it.
                    erase_folder(&folder.to);
                } else {
                    outcome.husks.push(folder.from.clone());
                }
            }
        }
    }
    if moving {
        for (item, path) in paths.iter().enumerate() {
            if whole[item] && !outcome.left.contains(path) {
                let new = plain(&base.join(places::label(path)));
                outcome.moved.push((path.clone(), new));
            }
        }
        for (index, file) in files.iter().enumerate() {
            if gone[index] && !whole[file.item] {
                outcome.moved.push((plain(&file.from), plain(&file.to)));
            }
        }
    }
    outcome
}

// Deletes for good. The question was asked before. Only what was listed goes
// away, links are never followed, and whatever resists is left to Windows.
pub fn destroy(hwnd: HWND, paths: &[String]) -> Outcome {
    let mut outcome = Outcome::default();
    let drives = Drives::default();
    let (mut folders, mut files) = (Vec::<Folder>::new(), Vec::<File>::new());
    let mut whole = vec![false; paths.len()];
    for (item, path) in paths.iter().enumerate() {
        let plan = || -> io::Result<(Vec<Folder>, Vec<File>)> {
            let from = wide(path);
            let data = fs::symlink_metadata(&from)?;
            let attributes = data.file_attributes();
            let looks = FILE_ATTRIBUTE_READONLY.0 | FILE_ATTRIBUTE_SYSTEM.0;
            if !drives.local(path)
                || places::label(path) == path
                || attributes & SPECIAL != 0
                || data.is_dir() && attributes & looks != 0
            {
                return Err(special());
            }
            let (mut folders, mut files) = (Vec::new(), Vec::new());
            if data.is_dir() {
                walk(from, PathBuf::new(), data, item, &mut folders, &mut files)?;
            } else {
                files.push(File {
                    from,
                    to: PathBuf::new(),
                    data,
                    item,
                    top: true,
                });
            }
            Ok((folders, files))
        };
        if let Ok((mut inner, mut content)) = plan() {
            whole[item] = true;
            folders.append(&mut inner);
            files.append(&mut content);
        }
    }
    let place = parents(paths).next().unwrap_or_default();
    let place = format!("Z: {place}");
    let done = pool(hwnd, "Usuwanie na stałe", &place, &files, 0, |file, _| {
        erase(&file.from)
    });
    outcome.cancelled = done.cancelled;
    for (index, file) in files.iter().enumerate() {
        whole[file.item] &= done.ok(index);
    }
    if !done.cancelled {
        for folder in &folders {
            whole[folder.item] &= erase_folder(&folder.from);
        }
    }
    for (item, path) in paths.iter().enumerate() {
        if !whole[item] {
            outcome.left.push(path.clone());
        }
    }
    outcome.erased = (0..files.len()).any(|index| done.ok(index)) || whole.contains(&true);
    if outcome.erased {
        notify(parents(paths));
    }
    outcome
}
