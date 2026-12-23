// Fast copying on local disks. Only plain files that collide with nothing are
// copied here. Whatever needs a question or special care is returned, so that
// Windows can handle it with its own messages.
use crate::{disk, places};
use std::{
    cell::Cell,
    collections::HashSet,
    ffi::c_void,
    fs, io,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed},
        mpsc::{RecvTimeoutError, channel},
    },
    time::{Duration, Instant},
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
const SPECIAL: u32 = FILE_ATTRIBUTE_REPARSE_POINT.0
    | FILE_ATTRIBUTE_OFFLINE.0
    | FILE_ATTRIBUTE_RECALL_ON_OPEN.0
    | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0;
const FOLDER_LOOKS: u32 =
    FILE_ATTRIBUTE_READONLY.0 | FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0;

#[derive(Default)]
pub struct Outcome {
    // New files and folders directly in the target folder.
    pub created: Vec<String>,
    // Chosen items that were not touched.
    pub left: Vec<String>,
    // Single files that failed and the folders they belong to.
    pub failed: Vec<(String, String)>,
    pub cancelled: bool,
}

struct Folder {
    from: PathBuf,
    to: PathBuf,
    attributes: u32,
}
struct File {
    from: PathBuf,
    to: PathBuf,
    size: u64,
    top: bool,
}

fn special() -> io::Error {
    io::ErrorKind::Unsupported.into()
}
fn wide(path: &str) -> PathBuf {
    disk::wide_path(path).into()
}
// The form people and the Shell use, without the long path prefix.
fn plain(path: &Path) -> String {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\UNC\") {
        Some(rest) => format!(r"\\{rest}"),
        None => text.strip_prefix(r"\\?\").unwrap_or(&text).into(),
    }
}

// Lists everything before the first write, so a copy never copies itself.
fn walk(folder: &Folder, folders: &mut Vec<Folder>, files: &mut Vec<File>) -> io::Result<()> {
    for entry in fs::read_dir(&folder.from)? {
        let entry = entry?;
        let data = entry.metadata()?;
        let attributes = data.file_attributes();
        if attributes & SPECIAL != 0 {
            return Err(special());
        }
        let (from, to) = (entry.path(), folder.to.join(entry.file_name()));
        if data.is_dir() {
            let inner = Folder {
                from,
                to,
                attributes,
            };
            walk(&inner, folders, files)?;
            folders.push(inner);
        } else {
            let size = data.len();
            files.push(File {
                from,
                to,
                size,
                top: false,
            });
        }
    }
    Ok(())
}

fn local(path: &str) -> bool {
    let root: String = path.chars().take(3).collect();
    root.ends_with(r":\") && unsafe { GetDriveTypeW(&HSTRING::from(root)) } == 3
}

struct Shared {
    next: AtomicUsize,
    bytes: AtomicU64,
    count: AtomicUsize,
    stop: AtomicBool,
    large: Mutex<()>,
    failed: Mutex<Vec<usize>>,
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

fn work(files: &[File], shared: &Shared) {
    while !shared.stop.load(Relaxed) {
        let index = shared.next.fetch_add(1, Relaxed);
        let Some(file) = files.get(index) else {
            return;
        };
        let _alone = (file.size >= LARGE).then(|| shared.large.lock().unwrap());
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
        if result.is_err() {
            shared.failed.lock().unwrap().push(index);
        }
        shared.count.fetch_add(1, Relaxed);
    }
}

fn dialog(hwnd: HWND, dir: &str) -> Option<IProgressDialog> {
    unsafe {
        let dialog: IProgressDialog =
            CoCreateInstance(&PROGRESS_DIALOG, None, CLSCTX_INPROC_SERVER).ok()?;
        dialog.SetTitle(w!("Kopiowanie")).ok()?;
        let text = HSTRING::from(format!("Do: {dir}"));
        let _ = dialog.SetLine(1, &text, true, None);
        let _ = dialog.SetCancelMsg(w!("Przerywanie kopiowania…"), None);
        let flags = PROGDLG_AUTOTIME | PROGDLG_NOMINIMIZE;
        dialog
            .StartProgressDialog(Some(hwnd), None, flags, None)
            .ok()?;
        Some(dialog)
    }
}

pub fn run(hwnd: HWND, paths: &[String], dir: &str) -> Outcome {
    let start = Instant::now();
    let mut outcome = Outcome::default();
    let (mut folders, mut files) = (Vec::<Folder>::new(), Vec::<File>::new());
    let mut names = HashSet::new();
    let base = wide(dir);
    for path in paths {
        let name = places::label(path);
        let (from, to) = (wide(path), base.join(name));
        let plan = || -> io::Result<(Vec<Folder>, Vec<File>)> {
            let below = format!(r"{}\", dir.trim_end_matches('\\')).to_lowercase();
            let source = format!(r"{}\", path.trim_end_matches('\\')).to_lowercase();
            let data = fs::symlink_metadata(&from)?;
            if !local(path)
                || !local(dir)
                || name == path
                || below.starts_with(&source)
                || data.file_attributes() & SPECIAL != 0
                || fs::symlink_metadata(&to).is_ok()
            {
                return Err(special());
            }
            let (mut folders, mut files) = (Vec::new(), Vec::new());
            if data.is_dir() {
                let top = Folder {
                    from,
                    to: to.clone(),
                    attributes: data.file_attributes(),
                };
                walk(&top, &mut folders, &mut files)?;
                folders.push(top);
                // Outer folders first.
                folders.reverse();
            } else {
                files.push(File {
                    from,
                    to: to.clone(),
                    size: data.len(),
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

    let total: u64 = files.iter().map(|file| file.size).sum();
    let mut free = 0;
    let room = unsafe { GetDiskFreeSpaceExW(&HSTRING::from(dir), Some(&mut free), None, None) };
    if room.is_ok() && free < total {
        // Windows explains it and lets the user make room.
        outcome.left = paths.to_vec();
        return outcome;
    }

    let mut refused: Option<PathBuf> = None;
    let mut made = Vec::new();
    for folder in folders {
        if refused.as_ref().is_some_and(|r| folder.to.starts_with(r)) {
            continue;
        }
        let top = folder.to.parent() == Some(&base);
        if fs::create_dir(&folder.to).is_ok() {
            if top {
                outcome.created.push(plain(&folder.to));
            }
            made.push(folder);
            continue;
        }
        let from = plain(&folder.from);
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
    files.sort_by_key(|file| file.size >= LARGE);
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
        for _ in 0..WORKERS.min(files.len()) {
            let sender = sender.clone();
            let (files, shared) = (&files, &shared);
            scope.spawn(move || {
                let _sender = sender;
                work(files, shared);
            });
        }
        drop(sender);
        let mut window = None;
        // The channel closes together with the last worker.
        while ended.recv_timeout(Duration::from_millis(50)) == Err(RecvTimeoutError::Timeout) {
            if window.is_none() && start.elapsed() > DIALOG_AFTER {
                window = Some(dialog(hwnd, dir));
            }
            if let Some(Some(window)) = &window {
                let count = shared.count.load(Relaxed);
                let text = HSTRING::from(format!("Pliki: {count} z {}", files.len()));
                unsafe {
                    let _ = window.SetLine(2, &text, false, None);
                    // Empty files count too.
                    let now = shared.bytes.load(Relaxed) + count as u64;
                    let _ = window.SetProgress64(now, total + files.len() as u64);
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

    outcome.cancelled = shared.stop.load(Relaxed);
    let mut failed = shared.failed.into_inner().unwrap();
    failed.sort_unstable();
    let reached = shared.next.into_inner().min(files.len());
    for (index, file) in files[..reached].iter().enumerate() {
        if failed.binary_search(&index).is_err() {
            if file.top {
                outcome.created.push(plain(&file.to));
            }
        } else if !outcome.cancelled {
            let parent = file.to.parent().map(plain).unwrap_or_default();
            outcome.failed.push((plain(&file.from), parent));
        }
    }
    for folder in made.iter().rev() {
        let looks = folder.attributes & FOLDER_LOOKS;
        if looks != 0 {
            let path = HSTRING::from(folder.to.as_os_str());
            unsafe {
                let _ = SetFileAttributesW(&path, FILE_FLAGS_AND_ATTRIBUTES(looks));
            }
        }
    }
    if !outcome.created.is_empty() {
        let text = HSTRING::from(dir);
        unsafe {
            SHChangeNotify(
                SHCNE_UPDATEDIR,
                SHCNF_PATHW,
                Some(text.as_ptr().cast()),
                None,
            );
        }
    }
    outcome
}
