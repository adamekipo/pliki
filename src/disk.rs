// Reads folders straight from the file system. Runs on background threads only.
use crate::places;
use std::{
    cmp::Ordering,
    io,
    path::Path,
    sync::atomic::{AtomicBool, Ordering::Relaxed},
};
use windows::{
    Win32::{
        Foundation::*,
        Globalization::*,
        Storage::FileSystem::*,
        System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime},
        UI::Shell::*,
    },
    core::{HSTRING, PCWSTR},
};

pub const PC: &str = "Ten komputer";
pub const RECENT: &str = "Ostatnie";
const HIDDEN: u32 = FILE_ATTRIBUTE_HIDDEN.0;
const SYSTEM: u32 = FILE_ATTRIBUTE_SYSTEM.0;
// Files kept in the cloud. Reading their content would download them.
const REMOTE: u32 = FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0
    | FILE_ATTRIBUTE_RECALL_ON_OPEN.0
    | FILE_ATTRIBUTE_OFFLINE.0;

static SHOW_HIDDEN: AtomicBool = AtomicBool::new(false);
static SHOW_SYSTEM: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    // Set when the entry does not live directly in the displayed folder.
    pub target: Option<String>,
    pub folder: bool,
    pub attributes: u32,
    pub size: u64,
    pub free: u64,
    pub time: u64,
    // A favourite on the page of recent places.
    pub pinned: bool,
    key: Vec<u8>,
    folded: String,
}
impl Entry {
    pub fn set_name(&mut self, new: &str) {
        self.name = new.into();
        self.key = sort_key(new);
        self.folded = fold(new);
    }
    pub fn folded(&self) -> std::borrow::Cow<'_, str> {
        if self.folded.is_empty() {
            std::borrow::Cow::Owned(fold(&self.name))
        } else {
            std::borrow::Cow::Borrowed(&self.folded)
        }
    }
    pub fn hidden(&self) -> bool {
        self.attributes & HIDDEN != 0
    }
    pub fn remote(&self) -> bool {
        self.attributes & REMOTE != 0
    }
    pub fn extension(&self) -> String {
        match self.name.rfind('.') {
            Some(at) if !self.folder => self.name[at + 1..].to_lowercase(),
            _ => String::new(),
        }
    }
    // The extension letter by letter, which needs no memory while sorting.
    fn kind(&self) -> impl Iterator<Item = char> {
        let at = self.name.rfind('.').filter(|_| !self.folder);
        let end = at.map_or("", |at| &self.name[at + 1..]);
        end.chars().flat_map(char::to_lowercase)
    }
    pub fn has_length(&self) -> bool {
        const MEDIA: [&str; 22] = [
            "mp3", "wav", "flac", "m4a", "aac", "ogg", "opus", "wma", "aiff", "mid", "mp4", "mkv",
            "avi", "mov", "wmv", "webm", "m4v", "mpg", "mpeg", "ts", "mts", "3gp",
        ];
        let Some((_, end)) = self.name.rsplit_once('.') else {
            return false;
        };
        !self.folder && MEDIA.iter().any(|m| end.eq_ignore_ascii_case(m))
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Sort {
    Name,
    Time,
    Kind,
    Size,
}

// The same visibility rules as in Windows settings.
pub fn load_settings() {
    unsafe {
        let mut state = SHELLSTATEA::default();
        let mask = SSF_MASK(SSF_SHOWALLOBJECTS.0 | SSF_SHOWSUPERHIDDEN.0);
        SHGetSetSettings(Some(&mut state), mask, false);
        SHOW_HIDDEN.store(state._bitfield1 & 1 != 0, Relaxed);
        SHOW_SYSTEM.store(state._bitfield1 & 1 << 15 != 0, Relaxed);
    }
}

// Comparing prepared keys is a memcmp. Digits sort by value and Polish letters
// land where the user expects them.
pub fn sort_key(name: &str) -> Vec<u8> {
    let text: Vec<u16> = name.encode_utf16().collect();
    if text.is_empty() {
        return Vec::new();
    }
    let flags = LCMAP_SORTKEY | SORT_DIGITSASNUMBERS.0 | NORM_IGNORECASE.0;
    unsafe {
        let mut buffer = [0u8; 1024];
        // With LCMAP_SORTKEY the destination is measured in bytes.
        let output = std::slice::from_raw_parts_mut(buffer.as_mut_ptr().cast(), buffer.len());
        let n = LCMapStringEx(
            PCWSTR::null(),
            flags,
            &text,
            Some(output),
            None,
            None,
            LPARAM(0),
        );
        if n > 0 {
            return buffer[..n as usize].to_vec();
        }
    }
    name.to_lowercase().into_bytes()
}

fn add_keys(entries: &mut [Entry]) {
    let fill = |part: &mut [Entry]| {
        for entry in part {
            entry.key = sort_key(&entry.name);
            entry.folded = fold(&entry.name);
        }
    };
    // Below this size starting threads costs more than it saves.
    if entries.len() < 1500 {
        fill(entries);
        return;
    }
    let part = entries.len().div_ceil(4);
    std::thread::scope(|scope| {
        for part in entries.chunks_mut(part) {
            scope.spawn(move || fill(part));
        }
    });
}

pub fn sort(entries: &mut [Entry], by: Sort, down: bool) {
    entries.sort_unstable_by(|a, b| {
        let order = match by {
            Sort::Name => Ordering::Equal,
            Sort::Time => a.time.cmp(&b.time),
            Sort::Size => a.size.cmp(&b.size),
            Sort::Kind => a.kind().cmp(b.kind()),
        };
        let names = || a.key.cmp(&b.key).then_with(|| a.name.cmp(&b.name));
        let order = order.then_with(names);
        // Folders stay on top in both directions.
        b.folder
            .cmp(&a.folder)
            .then(if down { order.reverse() } else { order })
    });
}

fn ticks(time: FILETIME) -> u64 {
    (time.dwHighDateTime as u64) << 32 | time.dwLowDateTime as u64
}

pub fn wide_path(path: &str) -> String {
    // Lifts the 260 character limit.
    if path.starts_with(r"\\") {
        if path.starts_with(r"\\?\") {
            path.into()
        } else {
            format!(r"\\?\UNC{}", &path[1..])
        }
    } else {
        format!(r"\\?\{path}")
    }
}

fn folder(path: &str, live: impl Fn() -> bool) -> io::Result<Vec<Entry>> {
    let (hidden, system) = (SHOW_HIDDEN.load(Relaxed), SHOW_SYSTEM.load(Relaxed));
    let mask = format!(r"{}\*", wide_path(path).trim_end_matches('\\'));
    let mut data = WIN32_FIND_DATAW::default();
    let mut entries = Vec::with_capacity(256);
    unsafe {
        // Skips short names and asks the file system for large batches.
        let find = match FindFirstFileExW(
            &HSTRING::from(mask),
            FindExInfoBasic,
            (&mut data as *mut WIN32_FIND_DATAW).cast(),
            FindExSearchNameMatch,
            None,
            FIND_FIRST_EX_LARGE_FETCH,
        ) {
            Ok(find) => find,
            // The root of an empty drive does not even contain "."
            Err(e) if e.code() == ERROR_FILE_NOT_FOUND.to_hresult() => return Ok(entries),
            Err(e) => return Err(io::Error::from_raw_os_error(e.code().0 & 0xffff)),
        };
        loop {
            if entries.len().is_multiple_of(256) && !live() {
                let _ = FindClose(find);
                return Err(io::ErrorKind::Interrupted.into());
            }
            let end = data.cFileName.iter().position(|c| *c == 0).unwrap_or(260);
            let name = &data.cFileName[..end];
            let flags = data.dwFileAttributes;
            let dots = name == [46] || name == [46, 46];
            let shown = flags & HIDDEN == 0 || hidden && (flags & SYSTEM == 0 || system);
            if !dots && shown {
                entries.push(Entry {
                    name: String::from_utf16_lossy(name),
                    target: None,
                    folder: flags & FILE_ATTRIBUTE_DIRECTORY.0 != 0,
                    attributes: flags,
                    size: (data.nFileSizeHigh as u64) << 32 | data.nFileSizeLow as u64,
                    free: 0,
                    time: ticks(data.ftLastWriteTime),
                    pinned: false,
                    folded: String::new(),
                    key: Vec::new(),
                });
            }
            if let Err(e) = FindNextFileW(find, &mut data) {
                // A drive that went away in the middle must not look like a
                // folder with fewer files.
                if e.code() != ERROR_NO_MORE_FILES.to_hresult() {
                    let _ = FindClose(find);
                    return Err(io::Error::from_raw_os_error(e.code().0 & 0xffff));
                }
                break;
            }
        }
        let _ = FindClose(find);
    }
    add_keys(&mut entries);
    Ok(entries)
}

fn place(name: String, target: String) -> Entry {
    Entry {
        name,
        target: Some(target),
        folder: true,
        attributes: FILE_ATTRIBUTE_DIRECTORY.0,
        size: 0,
        free: 0,
        time: 0,
        pinned: false,
        folded: String::new(),
        key: Vec::new(),
    }
}

// Folders of the user under the names that Windows shows.
fn user_folders() -> impl Iterator<Item = (&'static str, String)> {
    [
        ("Pulpit", FOLDERID_Desktop),
        ("Dokumenty", FOLDERID_Documents),
        ("Pobrane", FOLDERID_Downloads),
        ("Obrazy", FOLDERID_Pictures),
        ("Muzyka", FOLDERID_Music),
        ("Wideo", FOLDERID_Videos),
    ]
    .into_iter()
    .filter_map(|(name, id)| Some((name, places::known(&id)?)))
}

fn computer() -> Vec<Entry> {
    let mut entries: Vec<_> = user_folders()
        .map(|(name, path)| place(name.into(), path))
        .collect();
    for root in places::drives() {
        let wide = HSTRING::from(&root);
        let mut label = [0u16; 261];
        let (mut free, mut total) = (0, 0);
        let kind = unsafe {
            let _ = GetVolumeInformationW(&wide, Some(&mut label), None, None, None, None);
            let _ = GetDiskFreeSpaceExW(&wide, Some(&mut free), Some(&mut total), None);
            GetDriveTypeW(&wide)
        };
        let end = label.iter().position(|c| *c == 0).unwrap_or(0);
        let mut label = String::from_utf16_lossy(&label[..end]);
        if label.is_empty() {
            label = match kind {
                2 => "Dysk wymienny",
                4 => "Dysk sieciowy",
                5 => "Stacja dysków",
                _ => "Dysk lokalny",
            }
            .into();
        }
        entries.push(Entry {
            size: total,
            free,
            ..place(format!("{label} ({})", root.trim_end_matches('\\')), root)
        });
    }
    entries
}

fn recent() -> Vec<Entry> {
    let own: Vec<_> = user_folders().collect();
    let name = |path: &str| {
        let found = own.iter().find(|(_, own)| places::same(own, path));
        found.map_or(places::label(path), |(name, _)| *name).into()
    };
    places::recent()
        .into_iter()
        .map(|row| Entry {
            folder: row.folder,
            // Hidden files are not dimmed here, but some folders have own icons.
            attributes: row.attributes & !HIDDEN,
            pinned: row.pinned,
            time: row.time * 10_000 + 116_444_736_000_000_000,
            ..place(name(&row.path), row.path)
        })
        .collect()
}

pub fn read(path: &str) -> io::Result<Vec<Entry>> {
    read_if(path, || true)
}
pub fn read_if(path: &str, live: impl Fn() -> bool) -> io::Result<Vec<Entry>> {
    match path {
        PC => Ok(computer()),
        RECENT => Ok(recent()),
        _ => folder(path, live),
    }
}

// Windows quietly drops dots and spaces from the end of a name, although other
// systems can leave such folders on a disk. They open only by the exact path.
fn odd(text: &str) -> Option<String> {
    let path = text.trim_end_matches('\\');
    let [drive, b':', b'\\', ..] = path.as_bytes() else {
        return None;
    };
    let mut names = path[3..].split('\\');
    let strange = path[3..].split('\\').any(|name| name.ends_with(['.', ' ']));
    let plain = |name: &str| !matches!(name, "" | "." | "..") && !name.contains('/');
    let exact = drive.is_ascii_alphabetic() && strange && names.all(plain);
    (exact && std::fs::symlink_metadata(wide_path(path)).is_ok()).then(|| path.into())
}

// What went wrong, without the number that only programmers need.
pub fn plain(error: &io::Error) -> String {
    let text = error.to_string();
    let end = text.rfind(" (os error").unwrap_or(text.len());
    text[..end].into()
}
#[test]
fn errors_are_plain() {
    let text = plain(&io::Error::from_raw_os_error(5));
    assert!(!text.is_empty() && !text.contains("os error"), "{text}");
}

// Replaces names like %APPDATA% in a typed path. Unknown ones stay.
pub fn expand(text: &str) -> String {
    let mut parts = text.split('%');
    let mut all = parts.next().unwrap_or_default().to_string();
    while let Some(name) = parts.next() {
        match (std::env::var(name), parts.clone().next()) {
            (Ok(value), Some(rest)) if !name.is_empty() => {
                all += &value;
                all += rest;
                parts.next();
            }
            _ => {
                all.push('%');
                all += name;
            }
        }
    }
    all
}
#[test]
fn typed_variables_are_replaced() {
    let root = std::env::var("SystemRoot").unwrap();
    assert_eq!(expand(r"%SystemRoot%\Fonts"), format!(r"{root}\Fonts"));
    assert_eq!(expand(r"D:\50% i 100%"), r"D:\50% i 100%");
    assert_eq!(expand(r"D:\%nie ma%\a"), r"D:\%nie ma%\a");
}

// Turns what the user typed into the exact path used on disk.
pub fn resolve(text: &str) -> Option<String> {
    if let Some(path) = odd(text) {
        return Some(path);
    }
    let text = text.trim().trim_matches('"').trim();
    if [PC, RECENT].contains(&text) {
        return Some(text.into());
    }
    let mut text = text.replace('/', r"\");
    if text.len() == 2 && text.ends_with(':') {
        text.push('\\');
    }
    if !Path::new(&text).is_absolute() {
        return None;
    }
    let full = std::path::absolute(&text).ok()?;
    let mut path = full.to_str()?.to_string();
    unsafe {
        let mut real = vec![0u16; 32768];
        let n = GetLongPathNameW(&HSTRING::from(&path), Some(&mut real)) as usize;
        if n > 0 && n < real.len() {
            path = String::from_utf16_lossy(&real[..n]);
        }
    }
    if path.len() > 3 {
        path.truncate(path.trim_end_matches('\\').len());
    }
    if path.as_bytes().get(1) == Some(&b':') {
        path[..1].make_ascii_uppercase();
    }
    Some(path)
}

// Lets the user find names without Polish letters and capitals.
#[allow(dead_code)]
pub fn fold(text: &str) -> String {
    let plain = |c: char| match c {
        'ą' => 'a',
        'ć' => 'c',
        'ę' => 'e',
        'ł' => 'l',
        'ń' => 'n',
        'ó' => 'o',
        'ś' => 's',
        'ź' | 'ż' => 'z',
        _ => c,
    };
    text.chars()
        .flat_map(char::to_lowercase)
        .map(plain)
        .collect()
}

pub fn date(time: u64) -> String {
    if time == 0 {
        return String::new();
    }
    let stamp = FILETIME {
        dwLowDateTime: time as u32,
        dwHighDateTime: (time >> 32) as u32,
    };
    let (mut utc, mut date) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        if FileTimeToSystemTime(&stamp, &mut utc).is_err()
            || SystemTimeToTzSpecificLocalTime(None, &utc, &mut date).is_err()
        {
            return String::new();
        }
    }
    format!(
        "{:02}.{:02}.{} {:02}:{:02}",
        date.wDay, date.wMonth, date.wYear, date.wHour, date.wMinute
    )
}

pub fn kilobytes(size: u64) -> String {
    let digits = size.div_ceil(1024).to_string();
    let mut text = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            text.push('\u{a0}');
        }
        text.push(digit);
    }
    text + " KB"
}

pub fn gigabytes(size: u64) -> String {
    let value = size as f64 / (1u64 << 30) as f64;
    let digits = if value < 10. { 2 } else { 0 };
    format!("{value:.digits$} GB").replace('.', ",")
}

pub fn length(ticks: u64) -> String {
    let all = (ticks + 5_000_000) / 10_000_000;
    let (h, m, s) = (all / 3600, all / 60 % 60, all % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

#[test]
fn sorts_like_a_person() {
    let make = |name: &str, folder, size| Entry {
        folder,
        size,
        target: None,
        folded: String::new(),
        key: sort_key(name),
        ..place(name.into(), String::new())
    };
    let mut all = vec![
        make("plik 10.txt", false, 1),
        make("żaba.txt", false, 5),
        make("Plik 2.txt", false, 9),
        make("łoś.txt", false, 3),
        make("lis.txt", false, 4),
        make("Zebra", true, 0),
    ];
    let names = |all: &[Entry]| all.iter().map(|e| e.name.clone()).collect::<Vec<_>>();
    sort(&mut all, Sort::Name, false);
    assert_eq!(
        names(&all),
        [
            "Zebra",
            "lis.txt",
            "łoś.txt",
            "Plik 2.txt",
            "plik 10.txt",
            "żaba.txt"
        ]
    );
    sort(&mut all, Sort::Size, true);
    assert_eq!(names(&all)[..3], ["Zebra", "Plik 2.txt", "żaba.txt"]);
}

#[test]
fn formats_and_paths() {
    assert_eq!(kilobytes(1), "1 KB");
    assert_eq!(kilobytes(1_234_567_890), "1\u{a0}205\u{a0}633 KB");
    assert_eq!(length(615_000_000), "1:02");
    assert_eq!(length(36_610_000_000), "1:01:01");
    assert_eq!(resolve("c:").as_deref(), Some(r"C:\"));
    assert_eq!(
        resolve(r#" "c:/WINDOWS/system32/" "#).as_deref(),
        Some(r"C:\Windows\System32")
    );
    assert_eq!(fold("ZAŻÓŁĆ Gęślą"), "zazolc gesla");
    assert_eq!(resolve("tekst"), None);
    assert_eq!(wide_path(r"\\nas\dane"), r"\\?\UNC\nas\dane");
}
