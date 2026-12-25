// Counts how much space folders take, only when the user asks for it.
use crate::{
    App,
    disk::{Entry, wide_path},
    list,
};
use std::{
    cell::RefCell,
    collections::HashMap,
    fs,
    path::PathBuf,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::*},
    },
    time::{Duration, Instant},
};
use windows::Win32::{Foundation::*, UI::WindowsAndMessaging::*};

pub const COUNTED: u32 = WM_APP + 10;
// Measured: a fifth faster than four, and sixteen add nothing.
const THREADS: usize = 8;

#[derive(Clone, Copy, Default)]
struct Size {
    bytes: u64,
    done: bool,
    // Some folders inside could not be read.
    partial: bool,
}
pub struct Report {
    run: u64,
    sizes: Vec<(String, Size)>,
    // The folder to sort once everything in it is counted.
    finished: Option<String>,
}

// The newest counting. An older one stops when it sees a different number.
static RUN: AtomicU64 = AtomicU64::new(0);
thread_local! {
    static KNOWN: RefCell<HashMap<String, Size>> = RefCell::default();
}

struct Root {
    path: String,
    bytes: AtomicU64,
    // Folders found and not read yet.
    left: AtomicUsize,
    partial: AtomicBool,
}

fn walk(run: u64, roots: &[Root], queue: &Mutex<Vec<(usize, PathBuf)>>) {
    while RUN.load(Relaxed) == run {
        let next = queue.lock().unwrap().pop();
        let Some((index, folder)) = next else {
            if roots.iter().all(|root| root.left.load(Acquire) == 0) {
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
            continue;
        };
        let root = &roots[index];
        let (mut bytes, mut inside) = (0, Vec::new());
        match fs::read_dir(&folder) {
            Ok(items) => {
                for item in items.flatten() {
                    // Links lead elsewhere, sometimes in a circle.
                    match item.metadata() {
                        Ok(meta) if meta.is_symlink() => {}
                        Ok(meta) if meta.is_dir() => inside.push((index, item.path())),
                        Ok(meta) => bytes += meta.len(),
                        Err(_) => root.partial.store(true, Relaxed),
                    }
                }
            }
            Err(_) => root.partial.store(true, Relaxed),
        }
        root.bytes.fetch_add(bytes, Relaxed);
        root.left.fetch_add(inside.len(), AcqRel);
        queue.lock().unwrap().extend(inside);
        root.left.fetch_sub(1, AcqRel);
    }
}

pub fn start(window: HWND, paths: Vec<String>, sort: Option<String>) {
    let run = RUN.fetch_add(1, Relaxed) + 1;
    KNOWN.with_borrow_mut(|known| {
        known.retain(|_, size| size.done);
        for path in &paths {
            known.insert(path.clone(), Size::default());
        }
    });
    let window = window.0 as usize;
    std::thread::spawn(move || {
        let roots: Vec<_> = paths
            .into_iter()
            .map(|path| Root {
                path,
                bytes: AtomicU64::new(0),
                left: AtomicUsize::new(1),
                partial: AtomicBool::new(false),
            })
            .collect();
        // The first ones are taken from the end.
        let queue = roots.iter().enumerate().rev();
        let queue = Mutex::new(
            queue
                .map(|(i, root)| (i, PathBuf::from(wide_path(&root.path))))
                .collect(),
        );
        let report = |finished: Option<String>| {
            let sizes = roots.iter().map(|root| {
                let done = root.left.load(Acquire) == 0;
                let size = Size {
                    bytes: root.bytes.load(Relaxed),
                    done,
                    partial: root.partial.load(Relaxed),
                };
                (root.path.clone(), size)
            });
            let report = Box::into_raw(Box::new(Report {
                run,
                sizes: sizes.collect(),
                finished,
            }));
            unsafe {
                let window = Some(HWND(window as *mut _));
                if PostMessageW(window, COUNTED, WPARAM(0), LPARAM(report as isize)).is_err() {
                    drop(Box::from_raw(report));
                }
            }
        };
        std::thread::scope(|scope| {
            let threads: Vec<_> = (0..THREADS)
                .map(|_| scope.spawn(|| walk(run, &roots, &queue)))
                .collect();
            let mut last = Instant::now();
            while threads.iter().any(|thread| !thread.is_finished()) {
                std::thread::sleep(Duration::from_millis(5));
                if last.elapsed() > Duration::from_millis(150) {
                    last = Instant::now();
                    report(None);
                }
            }
        });
        if RUN.load(Relaxed) == run {
            report(Some(sort.unwrap_or_default()));
        }
    });
}

pub fn counted(app: &App, report: Report) {
    if report.run != RUN.load(Relaxed) {
        return;
    }
    KNOWN.with_borrow_mut(|known| known.extend(report.sizes));
    match report.finished {
        Some(folder) => {
            for list in app.lists() {
                if !folder.is_empty() {
                    list.largest_first(&folder);
                }
                list.refresh();
            }
        }
        None => app.lists().iter().for_each(|list| list.repaint()),
    }
}

// Forgets what was counted in this folder, because it may have changed.
pub fn forget(folder: &str) {
    let start = format!(r"{}\", folder.trim_end_matches('\\'));
    KNOWN.with_borrow_mut(|known| known.retain(|path, _| !path.starts_with(&start)));
}

pub fn text(path: &str) -> Option<String> {
    let size = KNOWN.with_borrow(|known| known.get(path).copied())?;
    Some(match size {
        Size { done: false, .. } => format!("{}…", short(size.bytes)),
        Size { partial: true, .. } => format!("> {}", short(size.bytes)),
        _ => short(size.bytes),
    })
}

// Puts counted sizes into entries, which makes them sort like files.
pub fn weigh(folder: &str, files: &mut [Entry]) -> bool {
    KNOWN.with_borrow(|known| {
        if known.is_empty() {
            return false;
        }
        for file in files.iter_mut().filter(|file| file.folder) {
            let path = list::join(folder, file);
            if let Some(size) = known.get(&path).filter(|size| size.done) {
                file.size = size.bytes;
            }
        }
        true
    })
}

fn short(bytes: u64) -> String {
    let mut value = bytes as f64;
    let mut unit = "B";
    for next in ["KB", "MB", "GB", "TB"] {
        // Such a value would already round up to 1000.
        if value < 999.5 {
            break;
        }
        value /= 1024.;
        unit = next;
    }
    let digits = if unit == "B" || value >= 99.95 { 0 } else { 1 };
    format!("{value:.digits$} {unit}").replace('.', ",")
}

#[test]
fn sizes_are_short() {
    assert_eq!(short(0), "0 B");
    assert_eq!(short(999), "999 B");
    assert_eq!(short(1000), "1,0 KB");
    assert_eq!(short(1536), "1,5 KB");
    assert_eq!(short(350 << 20), "350 MB");
    assert_eq!(short(1420 << 20), "1,4 GB");
}
