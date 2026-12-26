//! Native tools. The main message loop never waits for indexing or encoding.
mod files;
pub(crate) mod index;
mod rename;
#[cfg(test)]
mod tests;
mod window;

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock, mpsc},
    thread,
};
use windows::{
    Win32::System::{
        DataExchange::IsClipboardFormatAvailable,
        Ole::{CF_BITMAP, CF_DIB, CF_DIBV5, CF_HDROP},
    },
    core::{HSTRING, w},
};
pub const SHELF: &str = "::shelf";
pub const BIG: &str = "::big";
pub const FORMATS: [&str; 4] = ["JPG", "PNG", "WebP", "AVIF"];
pub fn bitmap() -> bool {
    unsafe {
        IsClipboardFormatAvailable(CF_HDROP.0.into()).is_err()
            && [CF_BITMAP, CF_DIB, CF_DIBV5]
                .iter()
                .any(|f| IsClipboardFormatAvailable(f.0.into()).is_ok())
    }
}

#[cfg(test)]
fn report(e: impl std::fmt::Display) {
    panic!("tool error: {e}")
}
#[cfg(not(test))]
fn report(e: impl std::fmt::Display) {
    use windows::Win32::UI::WindowsAndMessaging::*;
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(e.to_string()),
            w!("Pliki"),
            MB_ICONWARNING,
        );
    }
}

// Finish user operations even when the main window closes.
static TASKS: Mutex<Vec<thread::JoinHandle<()>>> = Mutex::new(Vec::new());
fn spawn(job: impl FnOnce() -> io::Result<()> + Send + 'static) {
    let mut tasks = TASKS.lock().unwrap();
    tasks.retain(|t| !t.is_finished());
    tasks.push(thread::spawn(move || {
        if let Err(e) = job() {
            report(e)
        }
    }));
}
pub fn finish() {
    loop {
        let task = TASKS.lock().unwrap().pop();
        match task {
            Some(t) => {
                let _ = t.join();
            }
            None => break,
        }
    }
    if let Some(tx) = SHELF_TX.get() {
        let (done, wait) = mpsc::channel();
        if tx.send(Change::Flush(done)).is_ok() {
            let _ = wait.recv();
        }
    }
}

enum Change {
    Add(Vec<String>),
    Remove(Vec<String>),
    Flush(mpsc::Sender<()>),
}
static SHELF_TX: OnceLock<mpsc::Sender<Change>> = OnceLock::new();
fn change(op: Change) {
    let tx = SHELF_TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            for op in rx {
                if let Change::Flush(done) = op {
                    let _ = done.send(());
                    continue;
                }
                if let Err(e) = update_shelf(op) {
                    report(e);
                }
            }
        });
        tx
    });
    let _ = tx.send(op);
}
fn shelf_path() -> PathBuf {
    crate::places::storage().join("shelf.txt")
}
fn shelf() -> io::Result<Vec<String>> {
    match fs::read_to_string(shelf_path()) {
        Ok(s) => Ok(s
            .trim_start_matches('\u{feff}')
            .lines()
            .filter(|s| Path::new(s).is_absolute())
            .map(String::from)
            .collect()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(e),
    }
}
fn update_shelf(op: Change) -> io::Result<()> {
    use std::collections::HashSet;
    fs::create_dir_all(crate::places::storage())?;
    // Multiple Pliki windows can be separate processes.
    let lock = fs::File::options()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(shelf_path().with_extension("lock"))?;
    lock.lock()?;
    let mut paths = shelf()?;
    match op {
        Change::Add(add) => {
            let mut seen: HashSet<_> = paths.iter().map(|p| p.to_lowercase()).collect();
            paths.extend(add.into_iter().filter(|p| seen.insert(p.to_lowercase())));
        }
        Change::Remove(remove) => {
            let gone: HashSet<_> = remove.into_iter().collect();
            paths.retain(|p| !gone.contains(p));
        }
        Change::Flush(_) => return Ok(()),
    }
    crate::places::save("shelf.txt", paths.join("\r\n").as_bytes())
}

pub fn launch(mode: &str, dir: &str, paths: &[String]) {
    if mode == SHELF && !paths.is_empty() {
        change(Change::Add(paths.to_vec()));
        return;
    }
    let (mode, dir, paths) = (mode.to_owned(), dir.to_owned(), paths.to_vec());
    spawn(move || match mode.as_str() {
        "png" => files::paste(&Path::new(&dir).join(&paths[0])),
        "svg" => paths
            .iter()
            .try_for_each(|p| crate::preview::svg::export(Path::new(p))),
        _ => window::run(mode, dir, paths).map_err(io::Error::other),
    });
}
