#[cfg(not(test))]
use crate::shell::take_string;
use std::{
    cmp::Reverse,
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
    sync::mpsc::{Sender, channel},
    thread::JoinHandle,
    time::SystemTime,
};
use windows::{
    Win32::{System::Com::*, UI::Shell::*},
    core::{HSTRING, Interface},
};

pub const LIMIT: usize = 50;
pub type Visit = (String, u64);

fn timestamp(time: SystemTime) -> u64 {
    time.duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub fn label(path: &str) -> &str {
    Path::new(path)
        .file_name()
        .and_then(|v| v.to_str())
        .unwrap_or(path)
}

pub fn same(a: &str, b: &str) -> bool {
    a.trim_end_matches('\\').to_lowercase() == b.trim_end_matches('\\').to_lowercase()
}

fn newest(mut entries: Vec<Visit>) -> Vec<Visit> {
    entries.sort_by_key(|(_, time)| Reverse(*time));
    let mut seen = HashSet::new();
    entries.retain(|(path, _)| seen.insert(path.trim_end_matches('\\').to_lowercase()));
    entries.truncate(LIMIT);
    entries
}

#[cfg(test)]
fn storage() -> PathBuf {
    PathBuf::from(std::env::var_os("EXPLORER_TEST_ROOT").unwrap()).join("settings")
}

#[cfg(not(test))]
fn storage() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").expect("LOCALAPPDATA")).join("ExplorerRust")
}

fn load(name: &str) -> Vec<u8> {
    fs::read(storage().join(name)).unwrap_or_default()
}

fn save(name: &str, data: &[u8]) -> io::Result<()> {
    let dir = storage();
    fs::create_dir_all(&dir)?;
    let tmp = dir.join(format!("{name}.{}.tmp", std::process::id()));
    fs::write(&tmp, data)?;
    fs::rename(tmp, dir.join(name))
}

pub fn favorites() -> Vec<String> {
    serde_json::from_slice(&load("favorites.json")).unwrap_or_default()
}

pub fn toggle(path: &str) -> io::Result<Vec<String>> {
    let mut paths = favorites();
    if let Some(index) = paths.iter().position(|p| same(p, path)) {
        paths.remove(index);
    } else {
        paths.push(path.to_string());
    }
    save("favorites.json", &serde_json::to_vec(&paths)?)?;
    Ok(paths)
}

pub fn record(path: &str) {
    if !Path::new(path).is_absolute() {
        return;
    }
    let mut visits: Vec<Visit> = serde_json::from_slice(&load("visits.json")).unwrap_or_default();
    visits.insert(0, (path.to_string(), timestamp(SystemTime::now())));
    if let Ok(bytes) = serde_json::to_vec(&newest(visits)) {
        let _ = save("visits.json", &bytes);
    }
}

// Saves visits off the UI thread. Dropping it waits for the pending writes.
pub struct Recorder(Option<Sender<String>>, Option<JoinHandle<()>>);
impl Recorder {
    pub fn new() -> Self {
        let (sender, paths) = channel::<String>();
        let thread = std::thread::spawn(move || paths.iter().for_each(|path| record(&path)));
        Self(Some(sender), Some(thread))
    }
    pub fn later(&self, path: &str) {
        if let Some(sender) = &self.0 {
            let _ = sender.send(path.into());
        }
    }
}
impl Drop for Recorder {
    fn drop(&mut self) {
        self.0.take();
        if let Some(thread) = self.1.take() {
            let _ = thread.join();
        }
    }
}

// Only names are read, so even thousands of files take a few milliseconds.
pub fn has_media(folder: &str) -> bool {
    const MEDIA: [&str; 22] = [
        "mp3", "wav", "flac", "m4a", "aac", "ogg", "opus", "wma", "aiff", "mid", "mp4", "mkv",
        "avi", "mov", "wmv", "webm", "m4v", "mpg", "mpeg", "ts", "mts", "3gp",
    ];
    fs::read_dir(folder).is_ok_and(|files| {
        files.flatten().any(|file| {
            let name = file.file_name();
            Path::new(&name)
                .extension()
                .and_then(|v| v.to_str())
                .is_some_and(|v| MEDIA.iter().any(|m| v.eq_ignore_ascii_case(m)))
        })
    })
}

#[cfg(not(test))]
fn windows_recent() -> Option<PathBuf> {
    unsafe {
        SHGetKnownFolderPath(&FOLDERID_Recent, KF_FLAG_DONT_VERIFY, None)
            .ok()
            .map(take_string)
            .map(PathBuf::from)
    }
}
#[cfg(test)]
pub fn windows_recent() -> Option<PathBuf> {
    Some(storage().join("Recent"))
}

// Read the target only. Never invoke a .lnk or replay its command-line arguments.
fn target(link: &Path) -> Option<String> {
    unsafe {
        let item: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let file: IPersistFile = item.cast().ok()?;
        file.Load(&HSTRING::from(link.as_os_str()), STGM_READ)
            .ok()?;
        let mut buf = vec![0; 32768];
        item.GetPath(&mut buf, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)
            .ok()?;
        let path = String::from_utf16_lossy(&buf[..buf.iter().position(|v| *v == 0)?]);
        Path::new(&path).is_absolute().then_some(path)
    }
}

pub struct Row {
    pub path: String,
    pub time: u64,
    pub folder: bool,
}

pub fn recent() -> Vec<Row> {
    let mut visits: Vec<Visit> = serde_json::from_slice(&load("visits.json")).unwrap_or_default();
    if let Some(files) = windows_recent().and_then(|dir| fs::read_dir(dir).ok()) {
        let mut links = files
            .flatten()
            .filter_map(|file| {
                let path = file.path();
                if !path.extension()?.eq_ignore_ascii_case("lnk") {
                    return None;
                }
                Some((path, timestamp(file.metadata().ok()?.modified().ok()?)))
            })
            .collect::<Vec<_>>();
        links.sort_by_key(|(_, time)| Reverse(*time));
        for (link, time) in links.into_iter().take(LIMIT * 3) {
            if let Some(path) = target(&link) {
                visits.push((path, time));
            }
        }
    }
    let mut folders = HashSet::new();
    visits.retain_mut(|(path, time)| {
        let Ok(meta) = fs::metadata(&path) else {
            return false;
        };
        if meta.is_dir() {
            folders.insert(path.clone());
        } else if let Ok(changed) = meta.modified() {
            *time = (*time).max(timestamp(changed));
        }
        true
    });
    newest(visits)
        .into_iter()
        .map(|(path, time)| Row {
            folder: folders.contains(&path),
            path,
            time,
        })
        .collect()
}

#[test]
fn visits_are_unique_limited_and_newest_first() {
    let mut visits: Vec<_> = (0..65).map(|i| (format!(r"E:\test{i}"), i)).collect();
    visits.push((r"e:\TEST30\".into(), 99));
    let rows = newest(visits);
    assert_eq!(rows.len(), 50);
    assert_eq!(rows[0].1, 99);
    assert_eq!(rows[1].1, 64);
    assert_eq!(rows.last().unwrap().1, 15);
    assert!(!rows.iter().any(|r| r.1 == 30));
    assert!(same(r"D:\Zażółć", r"d:\ZAŻÓŁĆ\"));
}
