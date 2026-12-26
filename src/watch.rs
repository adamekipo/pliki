// Tells at once when something changes in a folder on a built-in drive, long
// before the Shell does. One listener on the root serves the whole program: an
// open handle to the folder itself would stop everybody from renaming the
// folders above it. Drives that can be unplugged stay with the Shell, because
// a listener would not let them go.
use crate::disk;
use std::{
    collections::{BTreeMap, HashSet},
    sync::{Arc, Condvar, Mutex, Weak},
    time::Duration,
};
use windows::{
    Win32::{
        Foundation::*,
        Storage::FileSystem::*,
        System::{IO::DeviceIoControl, Ioctl::*},
        UI::WindowsAndMessaging::PostMessageW,
    },
    core::HSTRING,
};

struct Place {
    window: usize,
    message: u32,
    // Only new, renamed and removed items matter.
    names: bool,
    folders: Mutex<HashSet<String>>,
    changed: Mutex<HashSet<String>>,
}
pub struct Watch(Arc<Place>);

static PLACES: Mutex<Vec<Weak<Place>>> = Mutex::new(Vec::new());
// Whether a drive has a listener. Nothing while that is being checked.
static DRIVES: Mutex<BTreeMap<u8, Option<bool>>> = Mutex::new(BTreeMap::new());
static DECIDED: Condvar = Condvar::new();

pub fn key(path: &str) -> String {
    path.trim_end_matches('\\').to_lowercase()
}

impl Watch {
    // The window gets one message until it takes what has changed.
    pub fn new(window: HWND, message: u32, names: bool) -> Self {
        let place = Arc::new(Place {
            window: window.0 as usize,
            message,
            names,
            folders: Mutex::default(),
            changed: Mutex::default(),
        });
        let mut all = PLACES.lock().unwrap();
        all.retain(|place| place.strong_count() > 0);
        all.push(Arc::downgrade(&place));
        Self(place)
    }
    pub fn set<'a>(&self, folders: impl Iterator<Item = &'a str>) {
        let folders: HashSet<_> = folders.map(key).collect();
        for folder in &folders {
            if let [letter @ b'a'..=b'z', b':', ..] = folder.as_bytes() {
                listen(*letter);
            }
        }
        *self.0.folders.lock().unwrap() = folders;
    }
    pub fn take(&self) -> HashSet<String> {
        std::mem::take(&mut self.0.changed.lock().unwrap())
    }
}

fn listen(letter: u8) {
    let mut drives = DRIVES.lock().unwrap();
    if drives.contains_key(&letter) {
        return;
    }
    drives.insert(letter, None);
    std::thread::spawn(move || {
        let drive = built_in(letter).then(|| open(letter)).flatten();
        decide(letter, drive.is_some());
        if let Some(drive) = drive {
            follow(letter, drive);
            // The drive went away and may come back.
            DRIVES.lock().unwrap().remove(&letter);
        }
    });
}
fn decide(letter: u8, on: bool) {
    DRIVES.lock().unwrap().insert(letter, Some(on));
    DECIDED.notify_all();
}

// Whether changes in this folder come from here, so that the Shell need not
// watch it. Waits for a new drive, so only background threads may ask.
pub fn covers(path: &str) -> bool {
    let path = key(path);
    let [letter @ b'a'..=b'z', b':', ..] = path.as_bytes() else {
        return false;
    };
    listen(*letter);
    let drives = DRIVES.lock().unwrap();
    let unknown = |drives: &mut BTreeMap<u8, Option<bool>>| drives.get(letter) == Some(&None);
    let wait = DECIDED.wait_timeout_while(drives, Duration::from_secs(5), unknown);
    let on = wait.unwrap().0.get(letter) == Some(&Some(true));
    // Changes behind a link are told under the real path.
    on && std::fs::canonicalize(disk::wide_path(&format!(r"{path}\"))).is_ok_and(|real| {
        real.to_str()
            .is_some_and(|real| key(real) == format!(r"\\?\{path}"))
    })
}

fn built_in(letter: u8) -> bool {
    let letter = letter as char;
    unsafe {
        if GetDriveTypeW(&HSTRING::from(format!(r"{letter}:\"))) != 3 {
            return false;
        }
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
        let name = HSTRING::from(format!(r"\\.\{letter}:"));
        let none = FILE_FLAGS_AND_ATTRIBUTES(0);
        let Ok(drive) = CreateFileW(&name, 0, share, None, OPEN_EXISTING, none, None) else {
            return false;
        };
        let ask = STORAGE_PROPERTY_QUERY {
            PropertyId: StorageDeviceProperty,
            QueryType: PropertyStandardQuery,
            ..Default::default()
        };
        // The answer is followed by names, which do not matter here.
        let mut answer = [0u64; 128];
        let result = DeviceIoControl(
            drive,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some((&raw const ask).cast()),
            size_of_val(&ask) as u32,
            Some(answer.as_mut_ptr().cast()),
            size_of_val(&answer) as u32,
            None,
            None,
        );
        let _ = CloseHandle(drive);
        let about = &*answer.as_ptr().cast::<STORAGE_DEVICE_DESCRIPTOR>();
        let inside = [
            BusTypeScsi,
            BusTypeAta,
            BusTypeRAID,
            BusTypeSas,
            BusTypeSata,
            BusTypeSpaces,
            BusTypeNvme,
        ];
        result.is_ok() && !about.RemovableMedia && inside.contains(&about.BusType)
    }
}

fn open(letter: u8) -> Option<HANDLE> {
    let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
    let (list, flags) = (FILE_LIST_DIRECTORY.0, FILE_FLAG_BACKUP_SEMANTICS);
    let root = HSTRING::from(format!(r"{}:\", letter as char));
    unsafe { CreateFileW(&root, list, share, None, OPEN_EXISTING, flags, None).ok() }
}

fn follow(letter: u8, drive: HANDLE) {
    let root = format!("{}:", letter as char);
    unsafe {
        let what = FILE_NOTIFY_CHANGE_FILE_NAME
            | FILE_NOTIFY_CHANGE_DIR_NAME
            | FILE_NOTIFY_CHANGE_ATTRIBUTES
            | FILE_NOTIFY_CHANGE_SIZE
            | FILE_NOTIFY_CHANGE_LAST_WRITE;
        let mut buffer = vec![0u32; 16 * 1024];
        loop {
            let mut size = 0;
            let place = buffer.as_mut_ptr().cast();
            let room = size_of_val(&buffer[..]) as u32;
            let result =
                ReadDirectoryChangesW(drive, place, room, true, what, Some(&mut size), None, None);
            match result {
                Ok(()) if size > 0 => {
                    let changes = parse(&root, &buffer[..size as usize / 4]);
                    crate::toolbox::index::changed(Some(&changes.any));
                    tell(|place, folder| changes.touch(folder, place.names));
                }
                // Too many changes to list them, so everything may be different.
                Ok(()) => {
                    crate::toolbox::index::changed(None);
                    tell(|_, folder| folder.starts_with(&root));
                }
                Err(e) if e.code() == ERROR_NOTIFY_ENUM_DIR.to_hresult() => {
                    crate::toolbox::index::changed(None);
                    tell(|_, folder| folder.starts_with(&root));
                }
                Err(_) => break,
            }
        }
        let _ = CloseHandle(drive);
    }
}

#[derive(Default)]
struct Changes {
    // Folders with any change, and those where names have changed.
    any: HashSet<String>,
    names: HashSet<String>,
    // Items that are no longer under this name.
    gone: HashSet<String>,
}
impl Changes {
    fn touch(&self, folder: &str, names: bool) -> bool {
        let changed = if names { &self.names } else { &self.any };
        let mut above = std::iter::successors(Some(folder), |path| {
            path.rsplit_once('\\').map(|(above, _)| above)
        });
        changed.contains(folder)
            || !self.gone.is_empty() && above.any(|path| self.gone.contains(path))
    }
}

fn parse(root: &str, buffer: &[u32]) -> Changes {
    let mut changes = Changes::default();
    let mut rest = buffer;
    while let [next, action, bytes, name @ ..] = rest {
        let units: Vec<u16> = (name
            .iter()
            .flat_map(|two| [*two as u16, (two >> 16) as u16]))
        .take(*bytes as usize / 2)
        .collect();
        let path = format!(
            r"{root}\{}",
            String::from_utf16_lossy(&units).to_lowercase()
        );
        let folder = path.rsplit_once('\\').map_or(root, |(folder, _)| folder);
        if !changes.any.contains(folder) {
            changes.any.insert(folder.to_string());
        }
        if *action != FILE_ACTION_MODIFIED.0 && !changes.names.contains(folder) {
            changes.names.insert(folder.to_string());
        }
        if [FILE_ACTION_REMOVED.0, FILE_ACTION_RENAMED_OLD_NAME.0].contains(action) {
            changes.gone.insert(path);
        }
        if *next == 0 {
            break;
        }
        rest = rest.get(*next as usize / 4..).unwrap_or_default();
    }
    changes
}

fn tell(hit: impl Fn(&Place, &str) -> bool) {
    let places: Vec<_> = PLACES
        .lock()
        .unwrap()
        .iter()
        .filter_map(Weak::upgrade)
        .collect();
    for place in places {
        let hits: Vec<String> = {
            let folders = place.folders.lock().unwrap();
            let hits = folders.iter().filter(|folder| hit(&place, folder));
            hits.cloned().collect()
        };
        if hits.is_empty() {
            continue;
        }
        let first = {
            let mut changed = place.changed.lock().unwrap();
            let first = changed.is_empty();
            changed.extend(hits);
            first
        };
        if first {
            let window = Some(HWND(place.window as *mut _));
            let sent = unsafe { PostMessageW(window, place.message, WPARAM(0), LPARAM(0)) };
            if sent.is_err() {
                place.changed.lock().unwrap().clear();
            }
        }
    }
}

// Whether a folder or a file is certainly not there any more.
pub fn gone(path: &str) -> bool {
    let found = std::fs::symlink_metadata(disk::wide_path(path));
    found.is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
}

#[test]
fn changes_belong_to_their_folders() {
    let mut buffer = Vec::new();
    for (last, action, name) in [
        (false, FILE_ACTION_REMOVED, r"Dane\Żółw.txt"),
        (true, FILE_ACTION_MODIFIED, "plik"),
    ] {
        let units: Vec<u16> = name.encode_utf16().collect();
        let words = units.len().div_ceil(2);
        buffer.extend([
            if last { 0 } else { (3 + words) as u32 * 4 },
            action.0,
            units.len() as u32 * 2,
        ]);
        buffer.extend(
            units
                .chunks(2)
                .map(|two| two[0] as u32 | (*two.get(1).unwrap_or(&0) as u32) << 16),
        );
    }
    let changes = parse("e:", &buffer);
    let touched = |names| {
        let all = ["e:", r"e:\dane", r"e:\dane\żółw.txt\w środku", r"e:\inne"];
        all.map(|folder| changes.touch(folder, names))
    };
    assert_eq!(touched(false), [true, true, true, false]);
    assert_eq!(touched(true), [false, true, true, false]);
}
