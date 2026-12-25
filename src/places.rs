use crate::shell::{Com, take_string};
use std::{
    cmp::Reverse,
    fs, io,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        mpsc::{Sender, channel},
    },
    thread::JoinHandle,
    time::{Duration, SystemTime},
};
use windows::{
    Win32::{Storage::FileSystem::GetLogicalDrives, System::Com::*, UI::Shell::*},
    core::{GUID, HSTRING, Interface},
};

// Items the user does not want to see on the page of recent ones.
const HIDDEN: &str = "hidden.json";
pub fn hidden() -> Vec<String> {
    serde_json::from_slice(&load(HIDDEN)).unwrap_or_default()
}
pub fn hide(paths: &[String]) -> io::Result<()> {
    let mut all = hidden();
    all.extend(paths.iter().map(|path| plain(path)));
    all.sort();
    all.dedup();
    save(HIDDEN, &serde_json::to_vec(&all)?)
}
pub fn show_hidden() -> io::Result<()> {
    save(HIDDEN, b"[]")
}

// How many places and files the page of recent ones shows.
const FOLDERS: usize = 12;
const FILES: usize = 50;
const HISTORY: usize = 400;
// Going deeper this fast means that a folder was only on the way.
const PASSING: u64 = 3000;
const WEEK: f64 = 7. * 24. * 3600. * 1000.;

// A visited folder or an opened file. The weight grows with every visit and
// halves each week, so it tells what is used often and lately.
#[derive(Clone, Debug, PartialEq)]
struct Use {
    path: String,
    time: u64,
    weight: f64,
}
impl Use {
    fn weight_at(&self, now: u64) -> f64 {
        self.weight * 0.5f64.powf(now.saturating_sub(self.time) as f64 / WEEK)
    }
}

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

fn plain(path: &str) -> String {
    path.trim_end_matches('\\').to_lowercase()
}

fn visit(all: &mut Vec<Use>, path: &str, folder: bool, now: u64) {
    if folder
        && let Some(last) = all.iter_mut().max_by_key(|u| u.time)
        && now.saturating_sub(last.time) < PASSING
        && plain(path).starts_with(&(plain(&last.path) + r"\"))
    {
        last.weight = (last.weight - 1.).max(0.);
    }
    let mut weight = 1.;
    all.retain(|u| {
        let old = same(&u.path, path);
        if old {
            weight += u.weight_at(now);
        }
        !old
    });
    all.push(Use {
        path: path.into(),
        time: now,
        weight,
    });
    all.sort_by_key(|u| Reverse(u.time));
    all.truncate(HISTORY);
}

#[cfg(test)]
fn storage() -> PathBuf {
    PathBuf::from(std::env::var_os("EXPLORER_TEST_ROOT").unwrap()).join("settings")
}

#[cfg(not(test))]
fn storage() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").expect("LOCALAPPDATA")).join("ExplorerRust")
}

pub fn load(name: &str) -> Vec<u8> {
    fs::read(storage().join(name)).unwrap_or_default()
}

pub fn save(name: &str, data: &[u8]) -> io::Result<()> {
    let dir = storage();
    fs::create_dir_all(&dir)?;
    let tmp = dir.join(format!("{name}.{}.tmp", std::process::id()));
    fs::write(&tmp, data)?;
    fs::rename(tmp, dir.join(name))
}

pub fn forget() {
    let _ = fs::remove_file(storage().join(HIDDEN));
    for name in [
        "favorites.json",
        "visits.json",
        "history.json",
        "last.json",
        crate::jump::FILE,
        crate::looks::FILE,
        crate::panes::FILE,
        crate::place::FILE,
        crate::place::COLUMNS,
        crate::tabs::FILE,
    ] {
        let _ = fs::remove_file(storage().join(name));
    }
    let _ = fs::remove_dir(storage());
}

// What the window closed last was showing.
pub fn closed(path: &str) {
    if let Ok(bytes) = serde_json::to_vec(path)
        && !path.is_empty()
    {
        let _ = save("last.json", &bytes);
    }
}
pub fn last_closed() -> Option<String> {
    let path: String = serde_json::from_slice(&load("last.json")).ok()?;
    if !Path::new(&path).is_absolute() {
        return Some(path);
    }
    // A sleeping network drive must not hold up the start.
    let (sender, answer) = channel();
    let folder = path.clone();
    std::thread::spawn(move || sender.send(Path::new(&folder).is_dir()));
    let there = answer.recv_timeout(Duration::from_millis(500));
    there.unwrap_or(false).then_some(path)
}

pub fn remove(name: &str) {
    let _ = fs::remove_file(storage().join(name));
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

// Folders that Windows has counted so far, the most used first.
#[cfg(not(test))]
fn windows_frequent() -> Vec<String> {
    let read = || -> windows::core::Result<Vec<String>> {
        let mut paths = Vec::new();
        unsafe {
            let name = HSTRING::from("shell:::{3936E9E4-D92C-4EEE-A85A-BC16D5EA0819}");
            let home: IShellItem = SHCreateItemFromParsingName(&name, None)?;
            let all: IEnumShellItems = home.BindToHandler(None, &BHID_EnumItems)?;
            loop {
                let mut item = [None];
                if all.Next(&mut item, None).is_err() {
                    break;
                }
                let Some(item) = item[0].take() else {
                    break;
                };
                if let Ok(path) = item.GetDisplayName(SIGDN_FILESYSPATH) {
                    paths.push(take_string(path));
                }
            }
        }
        Ok(paths)
    };
    read().unwrap_or_default()
}
#[cfg(test)]
fn windows_frequent() -> Vec<String> {
    Vec::new()
}

// The first time it takes over the older history and the folders of Windows.
static HISTORY_FILE: Mutex<()> = Mutex::new(());
fn history() -> Vec<Use> {
    if let Ok(rows) = serde_json::from_slice::<Vec<(String, u64, f64)>>(&load("history.json")) {
        let rows = rows.into_iter();
        return rows
            .map(|(path, time, weight)| Use { path, time, weight })
            .collect();
    }
    let old: Vec<(String, u64)> = serde_json::from_slice(&load("visits.json")).unwrap_or_default();
    let mut all: Vec<Use> = Vec::new();
    for (path, time) in old {
        all.push(Use {
            path,
            time,
            weight: 1.,
        });
    }
    let now = timestamp(SystemTime::now());
    for (i, path) in windows_frequent().into_iter().enumerate() {
        let weight = 6. / (1. + i as f64 * 0.2);
        match all.iter_mut().find(|u| same(&u.path, &path)) {
            Some(known) => known.weight += weight,
            None => all.push(Use {
                path,
                time: now - 1 - i as u64,
                weight,
            }),
        }
    }
    save_history(&all);
    all
}
fn save_history(all: &[Use]) {
    let rows: Vec<_> = all.iter().map(|u| (&u.path, u.time, u.weight)).collect();
    if let Ok(bytes) = serde_json::to_vec(&rows) {
        let _ = save("history.json", &bytes);
    }
}

// How much each place is used now.
pub fn weights() -> Vec<(String, f64)> {
    let _alone = HISTORY_FILE.lock();
    let now = timestamp(SystemTime::now());
    let all = history().into_iter();
    all.map(|u| (u.path.clone(), u.weight_at(now))).collect()
}

pub fn record(path: &str) {
    if !Path::new(path).is_absolute() {
        return;
    }
    let _alone = HISTORY_FILE.lock();
    let mut all = history();
    let folder = Path::new(path).is_dir();
    visit(&mut all, path, folder, timestamp(SystemTime::now()));
    save_history(&all);
}

// Saves visits off the UI thread. Dropping it waits for the pending writes.
pub struct Recorder(Option<Sender<String>>, Option<JoinHandle<()>>);
impl Recorder {
    pub fn new() -> Self {
        let (sender, paths) = channel::<String>();
        let thread = std::thread::spawn(move || {
            let _com = Com::new();
            paths.iter().for_each(|path| record(&path));
        });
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

pub fn letters(mask: u32) -> impl Iterator<Item = String> {
    (b'A'..=b'Z')
        .filter(move |&letter| mask & (1 << (letter - b'A')) != 0)
        .map(|letter| format!("{}:\\", letter as char))
}
pub fn drives() -> impl Iterator<Item = String> {
    letters(unsafe { GetLogicalDrives() })
}
pub fn known(id: &GUID) -> Option<String> {
    unsafe { SHGetKnownFolderPath(id, KF_FLAG_DONT_VERIFY, None) }
        .ok()
        .map(take_string)
}

#[cfg(not(test))]
fn windows_recent() -> Option<PathBuf> {
    known(&FOLDERID_Recent).map(PathBuf::from)
}
#[cfg(test)]
pub fn windows_recent() -> Option<PathBuf> {
    Some(storage().join("Recent"))
}

// Read the target only. Never invoke a .lnk or replay its command-line arguments.
pub fn target(link: &Path) -> Option<String> {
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
    pub pinned: bool,
    pub attributes: u32,
}
fn row(path: &str, time: u64, pinned: bool) -> Option<Row> {
    let meta = fs::metadata(path).ok()?;
    let changed = meta.modified().map_or(0, timestamp);
    Some(Row {
        path: path.into(),
        time: if meta.is_dir() {
            time
        } else {
            time.max(changed)
        },
        folder: meta.is_dir(),
        pinned,
        attributes: meta.file_attributes(),
    })
}

// Folders first: favourites, then the most used. After them the files, newest
// first, together with those opened in other programs.
pub fn recent() -> Vec<Row> {
    let mut all = {
        let _alone = HISTORY_FILE.lock();
        history()
    };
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
        for (link, time) in links.into_iter().take(FILES * 3) {
            if let Some(path) = target(&link) {
                match all.iter_mut().find(|u| same(&u.path, &path)) {
                    Some(known) if known.time < time => {
                        // The weight has faded until now.
                        known.weight = known.weight_at(time);
                        known.time = time;
                    }
                    Some(_) => {}
                    None => all.push(Use {
                        path,
                        time,
                        weight: 0.,
                    }),
                }
            }
        }
    }
    let hidden = hidden();
    let secret = |path: &str| hidden.contains(&plain(path));
    all.retain(|u| !secret(&u.path));
    let pinned = favorites();
    let mut rows: Vec<_> = pinned.iter().filter_map(|p| row(p, 0, true)).collect();
    rows.retain(|r| r.folder && !secret(&r.path));
    let known = |path: &str| pinned.iter().any(|p| same(p, path));
    let (mut folders, mut files): (Vec<_>, Vec<_>) = all
        .iter()
        .filter(|u| !known(&u.path))
        .filter_map(|u| Some((u, row(&u.path, u.time, false)?)))
        .partition(|(_, row)| row.folder);
    let now = timestamp(SystemTime::now());
    folders.sort_by(|(a, _), (b, _)| {
        let order = b.weight_at(now).total_cmp(&a.weight_at(now));
        order.then(b.time.cmp(&a.time))
    });
    // A few places always remain for folders in use, whatever is pinned.
    let room = FOLDERS.saturating_sub(rows.len()).max(4);
    rows.extend(folders.into_iter().map(|(_, row)| row).take(room));
    files.sort_by_key(|(_, row)| Reverse(row.time));
    rows.extend(files.into_iter().map(|(_, row)| row).take(FILES));
    rows
}

#[test]
fn often_used_folders_beat_those_on_the_way() {
    let mut all = Vec::new();
    let minute = 60_000;
    for i in 0..3 {
        visit(&mut all, r"D:\", true, i * minute);
        visit(&mut all, r"D:\Praca", true, i * minute + 500);
        visit(&mut all, r"D:\Praca\Zażółć", true, i * minute + 900);
        // Opening a file at once does not make its folder a passage.
        visit(&mut all, r"D:\Praca\Zażółć\a.txt", false, i * minute + 1000);
    }
    assert_eq!(all.len(), 4);
    let weight = |path: &str| all.iter().find(|u| same(&u.path, path)).unwrap().weight;
    assert!(weight(r"D:\") < 0.1 && weight(r"D:\Praca") < 0.1);
    assert!(weight(r"d:\praca\ZAŻÓŁĆ\") > 2.9);
    let old = Use {
        path: "D".into(),
        time: 0,
        weight: 4.,
    };
    assert_eq!(old.weight_at(WEEK as u64 * 2), 1.);
    for i in 0..500 {
        visit(&mut all, &format!(r"E:\test{i}"), true, minute * 10 + i);
    }
    assert_eq!(all.len(), HISTORY);
    assert_eq!(all[0].path, r"E:\test499");
    assert!(same(r"D:\Zażółć", r"d:\ZAŻÓŁĆ\"));
}
