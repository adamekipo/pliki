// Names of all folders on the drives, kept ready for searching. Everything here
// runs on background threads.
use crate::{disk, places};
use std::{
    collections::{HashMap, HashSet},
    fs,
    os::windows::fs::MetadataExt,
    path::PathBuf,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering::*},
        mpsc::{Receiver, Sender},
    },
    time::{Duration, Instant},
};

const ROWS: usize = 10;
pub const FILE: &str = "folders.txt";
const THREADS: usize = 4;
const LIMIT: usize = 400_000;
const DEPTH: usize = 12;
// Opening the window again soon does not read the drives once more.
const FRESH: Duration = Duration::from_secs(600);

pub enum Ask {
    // The window was opened.
    Start,
    Find(u64, String),
    // Folders found so far, and whether these are all.
    Scanned(Vec<String>, bool),
}
pub struct Answer {
    pub id: u64,
    pub paths: Vec<String>,
    // The drives are being read for the first time.
    pub early: bool,
}

struct Folder {
    path: String,
    plain: String,
    // Where the name starts in the plain path.
    name: usize,
    weight: f64,
}
impl Folder {
    fn new(path: String, weight: f64) -> Self {
        let plain = disk::fold(&path);
        let name = plain
            .trim_end_matches('\\')
            .rfind('\\')
            .map_or(0, |i| i + 1);
        Self {
            path,
            plain,
            name,
            weight,
        }
    }
    // How well it fits, or nothing when it does not.
    fn score(&self, query: &str, words: &[&str]) -> Option<f64> {
        let often = (1. + self.weight).ln() * 25.;
        if words.is_empty() {
            return (self.weight > 0.).then_some(often);
        }
        let name = &self.plain[self.name..];
        let mut score = 0.;
        let mut any = false;
        for word in words {
            if let Some(at) = name.find(word) {
                any = true;
                let before = name[..at].chars().next_back();
                let starts = before.is_none_or(|c| !c.is_alphanumeric());
                score += if starts { 30. } else { 12. };
            } else if !self.plain.contains(word) {
                return None;
            }
        }
        if !any {
            return None;
        }
        if name == query {
            score += 60.;
        } else if name.starts_with(query) {
            score += 25.;
        }
        let depth = self.plain.matches('\\').count() as f64;
        Some(score + often - depth * 2. - name.len() as f64 / 10.)
    }
}

#[cfg(not(test))]
fn roots() -> Vec<String> {
    drives()
}
#[cfg(test)]
fn roots() -> Vec<String> {
    vec![std::env::var("EXPLORER_TEST_ROOT").unwrap()]
}
// Network and removable drives may be asleep or gone.
fn drives() -> Vec<String> {
    use windows::{Win32::Storage::FileSystem::GetDriveTypeW, core::HSTRING};
    const FIXED: u32 = 3;
    places::drives()
        .filter(|drive| unsafe { GetDriveTypeW(&HSTRING::from(drive)) } == FIXED)
        .collect()
}

// Folders of the system and of tools, where nobody keeps projects.
fn skipped(name: &str, attributes: u32) -> bool {
    const HIDDEN: u32 = 2;
    const SYSTEM: u32 = 4;
    const LINK: u32 = 0x400;
    const NAMES: [&str; 8] = [
        "node_modules",
        "__pycache__",
        "site-packages",
        "windows",
        "program files",
        "program files (x86)",
        "programdata",
        "appdata",
    ];
    attributes & (HIDDEN | SYSTEM | LINK) != 0
        || name.starts_with(['.', '$'])
        || NAMES.iter().any(|n| name.eq_ignore_ascii_case(n))
}

fn scan(roots: Vec<String>, mut partly: impl FnMut(&Mutex<Vec<String>>)) -> Vec<String> {
    let left = AtomicUsize::new(roots.len());
    let queue: Mutex<Vec<(PathBuf, usize)>> =
        Mutex::new(roots.into_iter().map(|root| (root.into(), 0)).collect());
    let found = Mutex::new(Vec::new());
    let walk = || {
        while left.load(Acquire) > 0 {
            let next = queue.lock().unwrap().pop();
            let Some((folder, depth)) = next else {
                std::thread::sleep(Duration::from_millis(1));
                continue;
            };
            let items = fs::read_dir(&folder).into_iter().flatten().flatten();
            let inside: Vec<PathBuf> = items
                .filter(|item| item.file_type().is_ok_and(|kind| kind.is_dir()))
                .filter(|item| {
                    let attributes = item.metadata().map_or(0, |m| m.file_attributes());
                    !skipped(&item.file_name().to_string_lossy(), attributes)
                })
                .map(|item| item.path())
                .collect();
            let full = {
                let mut found = found.lock().unwrap();
                let texts = inside.iter().filter_map(|path| path.to_str());
                found.extend(texts.map(String::from));
                found.len() >= LIMIT
            };
            if depth < DEPTH && !full {
                left.fetch_add(inside.len(), AcqRel);
                let deeper = inside.into_iter().map(|path| (path, depth + 1));
                queue.lock().unwrap().extend(deeper);
            }
            left.fetch_sub(1, AcqRel);
        }
    };
    std::thread::scope(|scope| {
        let threads: Vec<_> = (0..THREADS).map(|_| scope.spawn(walk)).collect();
        let (mut last, mut pause) = (Instant::now(), 300);
        while threads.iter().any(|thread| !thread.is_finished()) {
            std::thread::sleep(Duration::from_millis(5));
            if last.elapsed() > Duration::from_millis(pause) {
                partly(&found);
                last = Instant::now();
                // Preparing a growing list takes longer each time.
                pause *= 2;
            }
        }
    });
    found.into_inner().unwrap()
}

fn prepare(paths: Vec<String>) -> Vec<Folder> {
    let mut weights: HashMap<String, (String, f64)> = places::weights()
        .into_iter()
        .map(|(path, weight)| (path.to_lowercase(), (path, weight)))
        .collect();
    let mut known = HashSet::new();
    let mut all: Vec<_> = paths
        .into_iter()
        .map(|path| {
            let key = path.to_lowercase();
            let weight = weights.remove(&key).map_or(0., |(_, weight)| weight);
            known.insert(key);
            Folder::new(path, weight)
        })
        .collect();
    // Visited ones may be in places that are not read.
    let near = drives();
    for (path, weight) in weights.into_values() {
        if near.iter().any(|drive| path.starts_with(drive.as_str()))
            && PathBuf::from(&path).is_dir()
        {
            all.push(Folder::new(path, weight));
        }
    }
    all
}

fn find(all: &[Folder], text: &str) -> Vec<String> {
    let query = disk::fold(&text.replace(['\\', '/'], " "));
    let query = query.trim();
    let words: Vec<_> = query.split_whitespace().collect();
    let mut hits: Vec<_> = all
        .iter()
        .filter_map(|folder| Some((folder.score(query, &words)?, folder)))
        .collect();
    hits.sort_by(|(a, x), (b, y)| b.total_cmp(a).then_with(|| x.plain.cmp(&y.plain)));
    let paths = hits.into_iter().map(|(_, folder)| folder.path.clone());
    paths.take(ROWS).collect()
}

pub fn work(asks: Receiver<Ask>, own: Sender<Ask>, answer: impl Fn(Answer)) {
    let mut all: Vec<Folder> = Vec::new();
    let mut read: Option<Instant> = None;
    let mut early = false;
    let mut query = (0, String::new());
    while let Ok(first) = asks.recv() {
        // Only the newest text matters when typing is faster than searching.
        for ask in std::iter::once(first).chain(asks.try_iter().collect::<Vec<_>>()) {
            match ask {
                Ask::Find(id, text) => query = (id, text),
                Ask::Scanned(paths, done) => {
                    if done {
                        let _ = places::save(FILE, paths.join("\n").as_bytes());
                        early = false;
                    }
                    if done || early {
                        all = prepare(paths);
                    }
                }
                Ask::Start => {
                    if read.is_some_and(|time| time.elapsed() < FRESH) {
                        continue;
                    }
                    read = Some(Instant::now());
                    if all.is_empty() {
                        let saved = String::from_utf8(places::load(FILE)).unwrap_or_default();
                        early = saved.is_empty();
                        all = prepare(saved.lines().map(String::from).collect());
                    }
                    let own = own.clone();
                    std::thread::spawn(move || {
                        let all = scan(roots(), |part| {
                            if early {
                                let part = part.lock().unwrap().clone();
                                let _ = own.send(Ask::Scanned(part, false));
                            }
                        });
                        let _ = own.send(Ask::Scanned(all, true));
                    });
                }
            }
        }
        answer(Answer {
            id: query.0,
            paths: find(&all, &query.1),
            early,
        });
    }
}

#[test]
fn best_folders_come_first() {
    let all: Vec<_> = [
        (r"D:\Klienci\Żółw Studio", 0.),
        (r"D:\Klienci\Żółw Studio\Materiały", 0.),
        (r"D:\Archiwum\Stary zolw", 0.),
        (r"D:\Inne\Bezżółwia", 0.),
        (r"D:\Materiały", 0.),
        (r"D:\Często", 9.),
    ]
    .map(|(path, weight)| Folder::new(path.into(), weight))
    .into();
    let zolw = find(&all, "ZOLW");
    assert_eq!(zolw[0], r"D:\Klienci\Żółw Studio");
    assert_eq!((zolw.len(), zolw[2].as_str()), (3, r"D:\Inne\Bezżółwia"));
    let inside = find(&all, "zolw mat");
    assert_eq!(inside[0], r"D:\Klienci\Żółw Studio\Materiały");
    assert!(!inside.contains(&r"D:\Materiały".to_string()));
    assert_eq!(find(&all, ""), [r"D:\Często"]);
    assert!(find(&all, "klienci").is_empty());
}

// Reads the real drives and prints only numbers.
#[test]
#[ignore = "pomiar na prawdziwych dyskach"]
fn speed() {
    let start = Instant::now();
    let paths = scan(drives(), |_| ());
    let (count, read) = (paths.len(), start.elapsed());
    let start = Instant::now();
    let all: Vec<_> = paths.into_iter().map(|p| Folder::new(p, 0.)).collect();
    let ready = start.elapsed();
    let start = Instant::now();
    find(&all, "projekt a");
    let search = start.elapsed();
    println!("OK: {count} folderów, odczyt {read:?}, przygotowanie {ready:?}, szukanie {search:?}");
}
