//! A directory owns its path once. The UI only receives up to 500 matches.
use super::*;
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap, HashSet},
    io::{BufRead, BufReader, BufWriter, Write},
    os::windows::fs::MetadataExt,
    sync::{
        Arc, RwLock,
        atomic::{AtomicBool, AtomicU64, Ordering::*},
    },
    time::{Duration, Instant},
};
use windows::Win32::Storage::FileSystem::GetDriveTypeW;

const MAX: usize = 500;
pub(crate) const CACHE: &str = "file-index-v1.txt";
pub(super) fn roots() -> Vec<String> {
    crate::places::drives()
        .filter(|d| unsafe { GetDriveTypeW(&HSTRING::from(d)) == 3 })
        .collect()
}
struct File {
    name: Box<str>,
    lower: Option<Box<str>>,
    size: u64,
}
impl File {
    fn new(name: String, size: u64) -> Self {
        // Most entries already use lowercase. Keep just one copy for those.
        let lower = if name.is_ascii() {
            name.bytes()
                .any(|c| c.is_ascii_uppercase())
                .then(|| name.to_ascii_lowercase().into_boxed_str())
        } else {
            let folded = name.to_lowercase();
            (folded != name).then(|| folded.into_boxed_str())
        };
        Self {
            name: name.into_boxed_str(),
            lower,
            size,
        }
    }
}
struct Folder {
    path: String,
    files: Vec<File>,
    children: Vec<String>,
}
type Ranking = BinaryHeap<Reverse<(u64, String)>>;
#[derive(Default)]
struct Data {
    folders: HashMap<String, Arc<Folder>>,
    count: usize,
    skipped: usize,
    largest: Ranking,
    ready: bool,
}
fn rank(heap: &mut Ranking, size: u64, path: impl FnOnce() -> String) {
    if heap.len() == MAX {
        if heap.peek().is_some_and(|min| min.0.0 >= size) {
            return;
        }
        heap.pop();
    }
    heap.push(Reverse((size, path())));
}
impl Data {
    fn add(&mut self, folder: Folder) {
        let key = crate::watch::key(&folder.path);
        if let Some(old) = self.folders.remove(&key) {
            self.count -= old.files.len();
        }
        self.count += folder.files.len();
        for f in &folder.files {
            rank(&mut self.largest, f.size, || join(&folder.path, &f.name));
        }
        self.folders.insert(key, Arc::new(folder));
    }
    fn rerank(&mut self) {
        self.largest.clear();
        for folder in self.folders.values() {
            for f in &folder.files {
                rank(&mut self.largest, f.size, || join(&folder.path, &f.name));
            }
        }
    }
}
fn join(dir: &str, name: &str) -> String {
    format!(r"{}\{}", dir.trim_end_matches('\\'), name)
}
fn read(path: String) -> io::Result<Folder> {
    let mut folder = Folder {
        path,
        files: vec![],
        children: vec![],
    };
    for entry in fs::read_dir(&folder.path)? {
        let Ok(entry) = entry else { continue };
        let Ok(m) = entry.metadata() else { continue };
        if m.file_attributes() & 0x400 != 0 {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if m.is_dir() {
            folder.children.push(join(&folder.path, &name));
        } else {
            folder.files.push(File::new(name, m.len()));
        }
    }
    Ok(folder)
}
fn save(all: &Data, roots: &[String]) -> io::Result<()> {
    let dir = crate::places::storage();
    fs::create_dir_all(&dir)?;
    let tmp = dir.join(format!("index-{}.tmp", std::process::id()));
    let mut w = BufWriter::new(fs::File::create(&tmp)?);
    writeln!(w, "{}", roots.join("|"))?;
    for folder in all.folders.values() {
        if folder.files.is_empty() {
            continue;
        }
        writeln!(w, "/{}", folder.path)?;
        for f in &folder.files {
            writeln!(w, "{}\t{}", f.size, f.name)?;
        }
    }
    w.flush()?;
    drop(w);
    fs::rename(tmp, dir.join(CACHE))
}
fn load(roots: &[String]) -> Option<Data> {
    let f = fs::File::open(crate::places::storage().join(CACHE)).ok()?;
    let mut records = BufReader::new(f).lines();
    if records.next()?.ok()? != roots.join("|") {
        return None;
    }
    let mut data = Data::default();
    let mut folder: Option<Folder> = None;
    for line in records {
        let line = line.ok()?;
        if let Some(path) = line.strip_prefix('/') {
            if !roots.iter().any(|r| path.starts_with(r)) {
                return None;
            }
            if let Some(old) = folder.take() {
                data.add(old);
            }
            folder = Some(Folder {
                path: path.into(),
                files: vec![],
                children: vec![],
            });
        } else {
            let (n, name) = line.split_once('\t')?;
            if name.contains(['\\', '/', ':']) {
                return None;
            }
            folder
                .as_mut()?
                .files
                .push(File::new(name.into(), n.parse().ok()?));
        }
    }
    if let Some(last) = folder {
        data.add(last);
    }
    Some(data)
}
pub(super) struct Index {
    data: RwLock<Data>,
    dirty: Mutex<HashSet<String>>,
    revision: AtomicU64,
    busy: AtomicBool,
    reset: AtomicBool,
    scope: String,
    scope_key: String,
}
static ACTIVE: Mutex<Vec<Arc<Index>>> = Mutex::new(Vec::new());
pub(crate) fn changed(paths: Option<&HashSet<String>>) {
    for db in ACTIVE.lock().unwrap().iter() {
        if let Some(paths) = paths {
            let mut dirty = db.dirty.lock().unwrap();
            if dirty.len() < 4096 {
                dirty.extend(
                    paths
                        .iter()
                        .filter(|p| {
                            db.scope_key.is_empty()
                                || p.strip_prefix(&db.scope_key)
                                    .is_some_and(|s| s.is_empty() || s.starts_with('\\'))
                        })
                        .cloned(),
                );
            } else {
                db.reset.store(true, Release);
            }
        } else {
            db.reset.store(true, Release);
        }
    }
}
pub(super) fn get(scope: &str) -> Arc<Index> {
    let mut active = ACTIVE.lock().unwrap();
    if let Some(db) = active.iter().find(|db| db.scope == scope) {
        return db.clone();
    }
    if active.len() >= 3
        && let Some(i) = active
            .iter()
            .position(|db| !db.scope.is_empty() && Arc::strong_count(db) == 1)
    {
        active.remove(i);
    }
    let db = Arc::new(Index {
        data: Default::default(),
        dirty: Default::default(),
        revision: AtomicU64::new(0),
        busy: AtomicBool::new(false),
        reset: AtomicBool::new(true),
        scope: scope.into(),
        scope_key: crate::watch::key(scope),
    });
    active.push(db.clone());
    db
}
impl Index {
    pub fn revision(&self) -> u64 {
        self.revision.load(Acquire)
    }
    pub fn refresh(&self) {
        self.reset.store(true, Release);
    }
    pub fn update(self: &Arc<Self>) {
        if self.busy.load(Acquire)
            || (!self.reset.load(Acquire) && self.dirty.lock().unwrap().is_empty())
        {
            return;
        }
        if self.busy.swap(true, AcqRel) {
            return;
        }
        let db = self.clone();
        thread::spawn(move || {
            let dirty = std::mem::take(&mut *db.dirty.lock().unwrap());
            if db.reset.swap(false, AcqRel) {
                db.scan();
            } else {
                db.patch(dirty);
            }
            db.busy.store(false, Release);
        });
    }
    fn scan(self: &Arc<Self>) {
        let global = self.scope.is_empty();
        let dirs = if global {
            roots()
        } else {
            vec![self.scope.clone()]
        };
        for r in &dirs {
            let _ = crate::watch::covers(r);
        }
        if global
            && self.revision() == 0
            && let Some(saved) = load(&dirs)
        {
            *self.data.write().unwrap() = saved;
            self.revision.fetch_add(1, Release);
        }
        let mut stack = dirs.clone();
        let mut fresh = Data::default();
        let private = crate::watch::key(&crate::places::storage().to_string_lossy());
        let preview = self.data.read().unwrap().count == 0;
        let mut tick = Instant::now();
        while let Some(path) = stack.pop() {
            // The registry and this worker are the last two owners after the
            // panel closes or switches scope. Resume with a fresh scan on demand.
            if self.reset.load(Acquire) || Arc::strong_count(self) <= 2 {
                self.reset.store(true, Release);
                return;
            }
            if global && crate::watch::key(&path) == private {
                continue;
            }
            match read(path) {
                Ok(folder) => {
                    stack.extend(folder.children.iter().cloned());
                    fresh.add(folder);
                }
                Err(_) => fresh.skipped += 1,
            }
            if preview && tick.elapsed() >= Duration::from_millis(180) {
                let mut data = self.data.write().unwrap();
                data.count = fresh.count;
                data.skipped = fresh.skipped;
                data.largest = fresh.largest.clone();
                data.folders.extend(fresh.folders.drain());
                self.revision.fetch_add(1, Release);
                tick = Instant::now();
            }
        }
        fresh.ready = true;
        {
            let mut data = self.data.write().unwrap();
            if preview {
                fresh.folders.extend(data.folders.drain());
            }
            *data = fresh;
        }
        self.revision.fetch_add(1, Release);
        if global {
            let _ = save(&self.data.read().unwrap(), &dirs);
        }
    }
    fn patch(&self, changed: HashSet<String>) {
        let mut todo: Vec<_> = {
            let data = self.data.read().unwrap();
            changed
                .iter()
                .filter_map(|k| data.folders.get(k).map(|d| d.path.clone()))
                .collect()
        };
        let mut seen = HashSet::new();
        let mut removed = vec![];
        let mut updates = vec![];
        while let Some(path) = todo.pop() {
            let key = crate::watch::key(&path);
            if !seen.insert(key.clone()) {
                continue;
            }
            if self.scope.is_empty()
                && key == crate::watch::key(&crate::places::storage().to_string_lossy())
            {
                continue;
            }
            let Ok(new) = read(path) else {
                removed.push(key);
                continue;
            };
            let data = self.data.read().unwrap();
            if let Some(old) = data.folders.get(&key) {
                let now: HashSet<_> = new.children.iter().map(|p| crate::watch::key(p)).collect();
                removed.extend(
                    old.children
                        .iter()
                        .map(|p| crate::watch::key(p))
                        .filter(|k| !now.contains(k)),
                );
            }
            todo.extend(
                new.children
                    .iter()
                    .filter(|p| !data.folders.contains_key(&crate::watch::key(p)))
                    .cloned(),
            );
            updates.push(new);
        }
        if updates.is_empty() && removed.is_empty() {
            return;
        }
        let mut data = self.data.write().unwrap();
        while let Some(key) = removed.pop() {
            if let Some(old) = data.folders.remove(&key) {
                seen.insert(key);
                data.count -= old.files.len();
                removed.extend(old.children.iter().map(|p| crate::watch::key(p)));
            }
        }
        // An update outside the top 500 can only add candidates to the heap.
        let rebuild = data.largest.iter().any(|Reverse((_, path))| {
            Path::new(path)
                .parent()
                .is_some_and(|p| seen.contains(&crate::watch::key(&p.to_string_lossy())))
        });
        for d in updates {
            data.add(d);
        }
        if rebuild {
            data.rerank();
        }
        self.revision.fetch_add(1, Release);
    }
    pub fn query(
        &self,
        text: &str,
        big: bool,
        cancel: impl Fn() -> bool,
    ) -> (Vec<(String, u64)>, String) {
        let data = self.data.read().unwrap();
        let status = format!(
            "{}    ·    {} plików    ·    pominięte foldery: {}",
            if data.ready {
                "Gotowe"
            } else {
                "Indeksowanie…"
            },
            data.count,
            data.skipped
        );
        let needle = text.trim().to_lowercase();
        let mut results = vec![];
        if needle.is_empty() && !big {
            return (results, status);
        }
        let mut heap = Ranking::new();
        if big && needle.is_empty() {
            heap = data.largest.clone();
        } else {
            'folders: for group in data.folders.values() {
                if cancel() {
                    return (vec![], String::new());
                }
                for (i, f) in group.files.iter().enumerate() {
                    if i % 1024 == 0 && cancel() {
                        return (vec![], String::new());
                    }
                    if !f.lower.as_deref().unwrap_or(&f.name).contains(&needle) {
                        continue;
                    }
                    if big {
                        rank(&mut heap, f.size, || join(&group.path, &f.name));
                    } else {
                        results.push((join(&group.path, &f.name), f.size));
                        if results.len() == MAX {
                            break 'folders;
                        }
                    }
                }
            }
        }
        if big {
            results.extend(
                heap.into_sorted_vec()
                    .into_iter()
                    .map(|Reverse((s, p))| (p, s)),
            );
        }
        (results, status)
    }
}

#[test]
#[ignore = "synthetic 500k file benchmark, run separately"]
fn synthetic_queries() {
    let db = get("synthetic");
    let mut data = db.data.write().unwrap();
    for i in 0..100 {
        let files = (0..5000)
            .map(|j| {
                let name = format!("plik-{j:04}.txt");
                File::new(name, j)
            })
            .collect();
        data.add(Folder {
            path: format!(r"X:\Folder {i}"),
            children: vec![],
            files,
        });
    }
    drop(data);
    for (q, big, count) in [
        ("not-here", false, 0),
        ("plik", false, 500),
        ("", true, 500),
    ] {
        let mut times = vec![];
        for _ in 0..9 {
            let start = Instant::now();
            let hits = db.query(q, big, || false).0;
            times.push(start.elapsed());
            assert_eq!(hits.len(), count);
            if big {
                assert_eq!(hits[0].1, 4999);
                assert!(hits.windows(2).all(|pair| pair[0].1 >= pair[1].1));
            }
        }
        times.sort();
        println!("500k query {q:?} big={big}: {:?}", times[4]);
    }
}
