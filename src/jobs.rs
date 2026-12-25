// Copying, moving, deleting and undoing. The work runs on its own thread, so
// the window stays free, and every finished step is noted for Ctrl+Z.
use crate::{copy, places, shell};
use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
    path::Path,
    rc::Rc,
};
use windows::{
    Win32::{
        Foundation::*,
        Storage::FileSystem::*,
        System::{DataExchange::*, Memory::*, Ole::*, Threading::GetCurrentThreadId},
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::{Error, HRESULT, HSTRING, PCWSTR, Ref, Result, implement, w},
};

pub const DONE: u32 = WM_APP + 9;
const REMEMBERED: usize = 50;

pub enum Step {
    Created(String),
    Moved { old: String, new: String },
    Recycled { old: String, bin: String },
}
impl Step {
    // Where the file is now.
    fn place(&self) -> &str {
        match self {
            Step::Created(new) | Step::Moved { new, .. } => new,
            Step::Recycled { bin, .. } => bin,
        }
    }
    // Where it is after undoing, if anywhere.
    fn home(&self) -> Option<&str> {
        match self {
            Step::Created(_) => None,
            Step::Moved { old, .. } | Step::Recycled { old, .. } => Some(old),
        }
    }
}

pub struct Record {
    pub label: &'static str,
    pub steps: Vec<Step>,
    // What undoing cannot bring back.
    pub lost: Option<&'static str>,
}

pub enum Job {
    Copy { paths: Vec<String>, dir: String },
    Move { paths: Vec<String>, dir: String },
    Delete { paths: Vec<String>, permanent: bool },
    Undo(Record),
}

// Selecting more takes Windows longer than it helps.
const SHOWN: usize = 300;

pub struct Done {
    pub result: Result<()>,
    pub record: Option<Record>,
    // What to select afterwards.
    pub show: Vec<String>,
    pub ticket: usize,
}

// Undo history and the number of running jobs. Used by the UI thread only.
#[derive(Default)]
pub struct Jobs {
    history: RefCell<Vec<Record>>,
    running: Cell<usize>,
}
impl Jobs {
    pub fn start(&self, hwnd: HWND, job: Job, ticket: usize) {
        self.running.set(self.running.get() + 1);
        let window = hwnd.0 as usize;
        std::thread::spawn(move || {
            let _com = shell::Com::new();
            let window = HWND(window as *mut _);
            let done = Box::into_raw(Box::new(perform(window, job, ticket)));
            unsafe {
                if PostMessageW(Some(window), DONE, WPARAM(0), LPARAM(done as isize)).is_err() {
                    drop(Box::from_raw(done));
                }
            }
        });
    }
    pub fn finished(&self) {
        self.running.set(self.running.get() - 1);
    }
    pub fn busy(&self) -> bool {
        self.running.get() > 0
    }
    pub fn remember(&self, record: Record) {
        let mut history = self.history.borrow_mut();
        history.push(record);
        if history.len() > REMEMBERED {
            history.remove(0);
        }
    }
    pub fn last(&self) -> Option<Record> {
        self.history.borrow_mut().pop()
    }
    pub fn label(&self) -> Option<&'static str> {
        self.history.borrow().last().map(|r| r.label)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Copy,
    Move,
    Delete,
}

#[derive(Default)]
struct Notes {
    // Targets that were there before, so they are not ours to remove.
    present: HashSet<String>,
    steps: Vec<Step>,
    replaced: bool,
    erased: bool,
}

#[implement(IFileOperationProgressSink)]
struct Sink {
    kind: Kind,
    notes: Rc<RefCell<Notes>>,
}

fn path_of(item: Ref<IShellItem>) -> Option<String> {
    let item = item.as_ref()?;
    unsafe {
        item.GetDisplayName(SIGDN_FILESYSPATH)
            .or_else(|_| item.GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING))
            .ok()
            .map(shell::take_string)
    }
}
fn exists(path: &str) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

impl Sink {
    fn before(&self, kind: Kind, item: Ref<IShellItem>, dir: Ref<IShellItem>, name: &PCWSTR) {
        if kind != self.kind {
            return;
        }
        let (Some(item), Some(dir)) = (path_of(item), path_of(dir)) else {
            return;
        };
        let name = if name.is_null() {
            String::new()
        } else {
            unsafe { name.to_string() }.unwrap_or_default()
        };
        let name = if name.is_empty() {
            places::label(&item)
        } else {
            &name
        };
        let target = Path::new(&dir).join(name).to_string_lossy().into_owned();
        if exists(&target) {
            let mut notes = self.notes.borrow_mut();
            notes.present.insert(target.to_lowercase());
        }
    }
    fn after(&self, kind: Kind, item: Ref<IShellItem>, code: HRESULT, new: Ref<IShellItem>) {
        if kind != self.kind || code.is_err() || code == COPYENGINE_S_USER_IGNORED {
            return;
        }
        let (Some(old), Some(new)) = (path_of(item), path_of(new)) else {
            return;
        };
        let mut notes = self.notes.borrow_mut();
        let present = notes.present.contains(&new.to_lowercase());
        if present && Path::new(&new).is_dir() {
            // Merged folders. Their new files are reported one by one.
            return;
        }
        notes.replaced |= present;
        if kind == Kind::Move {
            notes.steps.push(Step::Moved { old, new });
        } else if !present {
            notes.steps.push(Step::Created(new));
        }
    }
}

impl IFileOperationProgressSink_Impl for Sink_Impl {
    fn StartOperations(&self) -> Result<()> {
        Ok(())
    }
    fn FinishOperations(&self, _: HRESULT) -> Result<()> {
        Ok(())
    }
    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostRenameItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> Result<()> {
        Ok(())
    }
    fn PreMoveItem(
        &self,
        _: u32,
        item: Ref<IShellItem>,
        dir: Ref<IShellItem>,
        name: &PCWSTR,
    ) -> Result<()> {
        self.before(Kind::Move, item, dir, name);
        Ok(())
    }
    fn PostMoveItem(
        &self,
        _: u32,
        item: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        code: HRESULT,
        new: Ref<IShellItem>,
    ) -> Result<()> {
        self.after(Kind::Move, item, code, new);
        Ok(())
    }
    fn PreCopyItem(
        &self,
        _: u32,
        item: Ref<IShellItem>,
        dir: Ref<IShellItem>,
        name: &PCWSTR,
    ) -> Result<()> {
        self.before(Kind::Copy, item, dir, name);
        Ok(())
    }
    fn PostCopyItem(
        &self,
        _: u32,
        item: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        code: HRESULT,
        new: Ref<IShellItem>,
    ) -> Result<()> {
        self.after(Kind::Copy, item, code, new);
        Ok(())
    }
    fn PreDeleteItem(&self, _: u32, _: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }
    fn PostDeleteItem(
        &self,
        _: u32,
        item: Ref<IShellItem>,
        code: HRESULT,
        new: Ref<IShellItem>,
    ) -> Result<()> {
        if self.kind != Kind::Delete || code.is_err() || code == COPYENGINE_S_USER_IGNORED {
            return Ok(());
        }
        let mut notes = self.notes.borrow_mut();
        match (path_of(item), path_of(new)) {
            (Some(old), Some(bin)) if places::label(&bin).starts_with("$R") => {
                notes.steps.push(Step::Recycled { old, bin });
            }
            _ => notes.erased = true,
        }
        Ok(())
    }
    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostNewItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: &PCWSTR,
        _: u32,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> Result<()> {
        Ok(())
    }
    fn UpdateProgress(&self, _: u32, _: u32) -> Result<()> {
        Ok(())
    }
    fn ResetTimer(&self) -> Result<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> Result<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> Result<()> {
        Ok(())
    }
}

fn item(path: &str) -> Result<IShellItem> {
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(path), None) }
}
fn recycle_flags() -> FILEOPERATION_FLAGS {
    FOFX_RECYCLEONDELETE | FOFX_ADDUNDORECORD | FOF_WANTNUKEWARNING
}
fn finish(op: &IFileOperation) -> Result<()> {
    unsafe {
        op.PerformOperations()?;
        if op.GetAnyOperationsAborted()?.as_bool() {
            return Err(COPYENGINE_E_USER_CANCELLED.into());
        }
        Ok(())
    }
}

// Copying a folder reports its content too. The folder alone is enough.
fn outermost(steps: Vec<Step>) -> Vec<Step> {
    let all: HashSet<_> = steps.iter().map(|s| s.place().to_lowercase()).collect();
    let inner = |step: &Step| {
        let place = step.place().to_lowercase();
        let mut above = Path::new(&place).ancestors().skip(1);
        above.any(|dir| dir.to_str().is_some_and(|dir| all.contains(dir)))
    };
    steps.into_iter().filter(|step| !inner(step)).collect()
}

fn on_window_thread(hwnd: HWND) -> bool {
    unsafe { GetWindowThreadProcessId(hwnd, None) == GetCurrentThreadId() }
}

pub fn perform(hwnd: HWND, job: Job, ticket: usize) -> Done {
    let (kind, label, permanent) = match &job {
        Job::Undo(_) => {
            let Job::Undo(record) = job else {
                unreachable!()
            };
            return undo(hwnd, record, ticket);
        }
        Job::Copy { .. } => (Kind::Copy, "kopiowanie", false),
        Job::Move { .. } => (Kind::Move, "przenoszenie", false),
        Job::Delete { permanent, .. } => (Kind::Delete, "usuwanie", *permanent),
    };
    let notes = Rc::<RefCell<Notes>>::default();
    // On the thread of the window Windows does it all, because it keeps the
    // window alive meanwhile.
    let own = on_window_thread(hwnd);
    let (mut job, mut failed, mut husks) = (job, Vec::new(), Vec::new());
    let mut result = Ok(());
    let mut remains = true;
    let quick = match &job {
        _ if own => None,
        Job::Copy { paths, dir } => Some(copy::run(hwnd, paths, dir)),
        Job::Move { paths, dir } => Some(copy::relocate(hwnd, paths, dir)),
        Job::Delete { paths, permanent } if *permanent => Some(copy::destroy(hwnd, paths)),
        _ => None,
    };
    if let Some(done) = quick {
        let mut notes = notes.borrow_mut();
        let created = done.created.into_iter().map(Step::Created);
        notes.steps.extend(created);
        let moved = done.moved.into_iter();
        notes
            .steps
            .extend(moved.map(|(old, new)| Step::Moved { old, new }));
        notes.erased |= done.erased;
        remains = !done.cancelled && (!done.left.is_empty() || !done.failed.is_empty());
        if done.cancelled {
            result = Err(COPYENGINE_E_USER_CANCELLED.into());
        }
        if let Job::Copy { paths, .. } | Job::Move { paths, .. } | Job::Delete { paths, .. } =
            &mut job
        {
            *paths = done.left;
        }
        failed = done.failed;
        husks = done.husks;
    }
    let work = || -> Result<()> {
        let mut flags = match &job {
            Job::Delete { permanent, .. } if *permanent => FOF_NOCONFIRMATION,
            Job::Delete { .. } => recycle_flags(),
            // A copy next to the original gets its own name.
            Job::Copy { paths, dir } if paths.iter().any(|path| inside(path, dir)) => {
                FOF_RENAMEONCOLLISION
            }
            _ => FOF_ALLOWUNDO,
        };
        if cfg!(test) {
            flags |= FOF_NOCONFIRMATION;
        }
        unsafe {
            let op = shell::operation(hwnd, flags)?;
            let sink: IFileOperationProgressSink = Sink {
                kind,
                notes: notes.clone(),
            }
            .into();
            op.Advise(&sink)?;
            match &job {
                Job::Copy { paths, dir } => {
                    if !paths.is_empty() {
                        op.CopyItems(&shell::items(paths)?, &item(dir)?)?;
                    }
                    for (file, dir) in &failed {
                        op.CopyItem(&item(file)?, &item(dir)?, None, None)?;
                    }
                }
                Job::Move { paths, dir } => {
                    if !paths.is_empty() {
                        op.MoveItems(&shell::items(paths)?, &item(dir)?)?;
                    }
                    for (file, dir) in &failed {
                        op.MoveItem(&item(file)?, &item(dir)?, None, None)?;
                    }
                }
                Job::Delete { paths, .. } => op.DeleteItems(&shell::items(paths)?)?,
                Job::Undo(_) => {}
            }
            finish(&op)
        }
    };
    if remains {
        result = work();
    }
    // Folders emptied by both ways together. Inner ones come first.
    for folder in &husks {
        copy::erase_folder(folder);
    }
    // Also after a cancelled operation, because a part of it was done.
    let notes = notes.take();
    let steps = outermost(notes.steps);
    let lost = if permanent {
        Some("Plików usuniętych na stałe nie da się przywrócić.")
    } else if notes.erased {
        Some("Część usuniętych plików nie trafiła do Kosza i nie da się ich przywrócić.")
    } else if notes.replaced {
        Some("Cofnięto, ale plików zastąpionych nowymi wersjami nie da się przywrócić.")
    } else {
        None
    };
    let new = steps
        .iter()
        .filter(|step| matches!(step, Step::Created(_) | Step::Moved { .. }));
    let show = new.take(SHOWN + 1).map(|step| step.place().to_string());
    let show = few(show.collect());
    let some = !steps.is_empty() || notes.erased || notes.replaced;
    Done {
        result,
        record: some.then_some(Record { label, steps, lost }),
        show,
        ticket,
    }
}

fn few(show: Vec<String>) -> Vec<String> {
    if show.len() > SHOWN { Vec::new() } else { show }
}

fn undo(hwnd: HWND, mut record: Record, ticket: usize) -> Done {
    let before = record.steps.len();
    record.steps.retain(|step| exists(step.place()));
    let gone = before - record.steps.len();
    let homes = record.steps.iter().filter_map(|step| step.home());
    let show = few(homes.take(SHOWN + 1).map(String::from).collect());
    let mut result = take_back(hwnd, &record.steps);
    if result.is_ok() {
        record.steps.clear();
        let text = if before > 0 && gone == before {
            Some("Nie ma czego cofnąć. Tych plików nie ma już tam, gdzie były po operacji.")
        } else if gone > 0 {
            Some("Cofnięto tylko część. Pozostałych plików nie było już na miejscu.")
        } else {
            record.lost
        };
        if let Some(text) = text {
            result = Err(Error::new(E_FAIL, text));
        }
    } else {
        // Whatever is still not back can be tried again.
        record.steps.retain(|step| exists(step.place()));
    }
    Done {
        result,
        record: (!record.steps.is_empty()).then_some(record),
        show,
        ticket,
    }
}

fn take_back(hwnd: HWND, steps: &[Step]) -> Result<()> {
    let failed = |e: std::io::Error| Error::new(E_FAIL, crate::disk::plain(&e));
    let mut created = Vec::new();
    let mut moves = None;
    let mut trouble = None;
    let quick = move_back(hwnd, steps)?;
    for step in steps {
        match step {
            Step::Created(new) => created.push(new.clone()),
            Step::Moved { old, new } => unsafe {
                let Some(dir) = Path::new(old).parent() else {
                    continue;
                };
                if quick.contains(new) {
                    continue;
                }
                let name = HSTRING::from(places::label(old));
                if moves.is_none() {
                    moves = Some(shell::operation(hwnd, FOF_ALLOWUNDO | FOFX_ADDUNDORECORD)?);
                }
                let op = moves.as_ref().unwrap();
                let from = item(new)?;
                if Path::new(new).parent() == Some(dir) {
                    op.RenameItem(&from, &name, None)?;
                } else {
                    std::fs::create_dir_all(dir).map_err(failed)?;
                    op.MoveItem(&from, &item(&dir.to_string_lossy())?, &name, None)?;
                }
            },
            Step::Recycled { old, bin } => {
                if let Err(e) = restore(old, bin) {
                    trouble = Some(e);
                }
            }
        }
    }
    if let Some(e) = trouble {
        return Err(e);
    }
    if let Some(op) = moves {
        finish(&op)?;
    }
    if !created.is_empty() {
        // To the Recycle Bin, because the copies may have been edited since.
        unsafe {
            // No question, except when a file would be lost for good.
            let op = shell::operation(hwnd, recycle_flags() | FOF_NOCONFIRMATION)?;
            op.DeleteItems(&shell::items(&created)?)?;
            finish(&op)?;
        }
    }
    Ok(())
}

// Moves back whatever fits without questions and tells which files did.
fn move_back(hwnd: HWND, steps: &[Step]) -> Result<HashSet<String>> {
    let mut back = HashSet::new();
    let mut dirs = Vec::new();
    // Files from another drive, grouped by the folder they came from.
    let mut far: Vec<(String, Vec<String>)> = Vec::new();
    for step in steps {
        let Step::Moved { old, new } = step else {
            continue;
        };
        let Some(dir) = Path::new(old).parent().and_then(Path::to_str) else {
            continue;
        };
        std::fs::create_dir_all(dir).map_err(|e| Error::new(E_FAIL, crate::disk::plain(&e)))?;
        if copy::rename(new, old) {
            dirs.extend(copy::parents(&[old.clone(), new.clone()]));
            back.insert(new.clone());
        } else if !exists(old) && places::label(old) == places::label(new) {
            match far.iter_mut().find(|(other, _)| other == dir) {
                Some((_, files)) => files.push(new.clone()),
                None => far.push((dir.to_string(), vec![new.clone()])),
            }
        }
    }
    if !on_window_thread(hwnd) {
        for (dir, files) in far {
            let done = copy::relocate(hwnd, &files, &dir);
            if done.cancelled {
                return Err(COPYENGINE_E_USER_CANCELLED.into());
            }
            // Partly moved folders stay on the list, so Windows does the rest.
            let whole = done.moved.into_iter().map(|(from, _)| from);
            back.extend(whole.filter(|from| files.contains(from)));
        }
    }
    copy::notify(dirs);
    Ok(back)
}

// The Recycle Bin of a drive is a folder on it, so this is a plain rename.
fn restore(old: &str, bin: &str) -> Result<()> {
    if let Some(dir) = Path::new(old).parent() {
        std::fs::create_dir_all(dir).map_err(|e| Error::new(E_FAIL, crate::disk::plain(&e)))?;
    }
    let (from, to) = (HSTRING::from(bin), HSTRING::from(old));
    unsafe {
        // Without permission to replace, an existing file stops it.
        MoveFileExW(&from, &to, MOVE_FILE_FLAGS(0)).map_err(|e| {
            if exists(old) {
                let name = places::label(old);
                let text = format!("„{name}” już tam jest. Usunięty plik został w Koszu.");
                Error::new(E_FAIL, text)
            } else {
                e
            }
        })?;
        // The bin keeps the original path in a twin file, now useless.
        let place = Path::new(bin);
        if let Some(name) = place.file_name().and_then(|n| n.to_str())
            && let Some(rest) = name.strip_prefix("$R")
        {
            let _ = std::fs::remove_file(place.with_file_name(format!("$I{rest}")));
        }
        let (dir, flags) = (Path::new(old).is_dir(), SHCNF_PATHW);
        let event = if dir { SHCNE_MKDIR } else { SHCNE_CREATE };
        SHChangeNotify(event, flags, Some(to.as_ptr().cast()), None);
        let event = if dir { SHCNE_RMDIR } else { SHCNE_DELETE };
        SHChangeNotify(event, flags, Some(from.as_ptr().cast()), None);
        Ok(())
    }
}

fn inside(path: &str, dir: &str) -> bool {
    let parent = Path::new(path).parent().and_then(Path::to_str);
    parent.is_some_and(|parent| places::same(parent, dir))
}
pub fn all_inside(paths: &[String], dir: &str) -> bool {
    paths.iter().all(|path| inside(path, dir))
}
// Files moved to the folder they are in stay where they are.
pub fn outside(paths: Vec<String>, dir: &str) -> Vec<String> {
    let mut paths = paths;
    paths.retain(|path| !inside(path, dir));
    paths
}

// Files as Windows passes them between programs: a header, then every path
// with a zero at the end, and one more zero.
pub fn list_of(paths: &[String]) -> Vec<u16> {
    // The size of the header, and that the paths are in UTF-16.
    let mut all = vec![20, 0, 0, 0, 0, 0, 0, 0, 1, 0];
    for path in paths {
        all.extend(path.encode_utf16().chain([0]));
    }
    all.push(0);
    all
}
pub fn memory<T: Copy>(data: &[T]) -> Result<HGLOBAL> {
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, size_of_val(data))?;
        let place = GlobalLock(memory).cast::<T>();
        if place.is_null() {
            let _ = GlobalFree(Some(memory));
            return Err(Error::from_thread());
        }
        place.copy_from_nonoverlapping(data.as_ptr(), data.len());
        let _ = GlobalUnlock(memory);
        Ok(memory)
    }
}

// Written by us, because the Shell first examines every file, which for
// thousands of them takes seconds.
pub fn to_clipboard(hwnd: HWND, paths: &[String], cut: bool) -> Result<()> {
    let first: Vec<u16> = paths[0].encode_utf16().chain([0]).collect();
    let effect = if cut {
        DROPEFFECT_MOVE
    } else {
        DROPEFFECT_COPY | DROPEFFECT_LINK
    };
    unsafe {
        let mut formats = vec![
            (CF_HDROP.0 as u32, memory(&list_of(paths))?),
            (
                RegisterClipboardFormatW(w!("Preferred DropEffect")),
                memory(&[effect.0])?,
            ),
            // Some programs look only for the name of one file.
            (RegisterClipboardFormatW(w!("FileNameW")), memory(&first)?),
        ];
        if paths.len() <= shell::FEW
            && let Ok(ids) = shell::id_list(paths)
        {
            formats.push((RegisterClipboardFormatW(CFSTR_SHELLIDLIST), memory(&ids)?));
        }
        // Another program may be looking at the clipboard right now.
        let mut open = OpenClipboard(Some(hwnd));
        for _ in 0..10 {
            if open.is_ok() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
            open = OpenClipboard(Some(hwnd));
        }
        let mut result = open.and_then(|()| EmptyClipboard());
        for (format, memory) in formats {
            if result.is_ok() {
                // The clipboard owns the memory from now on.
                result = SetClipboardData(format, Some(HANDLE(memory.0))).map(drop);
                if result.is_ok() {
                    continue;
                }
            }
            let _ = GlobalFree(Some(memory));
        }
        let _ = CloseClipboard();
        result
    }
}

// Reads the paths in one go. Windows looks for each of them from the start,
// which for 5000 files takes over a second.
fn paths_in(files: HDROP) -> Option<Vec<String>> {
    unsafe {
        let memory = HGLOBAL(files.0);
        let size = GlobalSize(memory);
        let place = GlobalLock(memory).cast::<u8>().cast_const();
        if place.is_null() {
            return None;
        }
        let read = || {
            let header = (size >= size_of::<DROPFILES>())
                .then(|| place.cast::<DROPFILES>().read_unaligned())?;
            let start = header.pFiles as usize;
            // Old programs may use another encoding, or put it at an odd place.
            if !header.fWide.as_bool() || !start.is_multiple_of(2) || start > size {
                return None;
            }
            let units = place.add(start).cast::<u16>();
            let units = std::slice::from_raw_parts(units, (size - start) / 2);
            let paths = units.split(|unit| *unit == 0);
            let paths = paths.take_while(|path| !path.is_empty());
            Some(paths.map(String::from_utf16_lossy).collect())
        };
        let paths = read();
        let _ = GlobalUnlock(memory);
        paths
    }
}

pub fn dropped(files: HDROP) -> Vec<String> {
    if let Some(paths) = paths_in(files) {
        return paths;
    }
    unsafe {
        let count = DragQueryFileW(files, u32::MAX, None);
        (0..count)
            .map(|i| {
                let mut text = vec![0u16; DragQueryFileW(files, i, None) as usize + 1];
                let n = DragQueryFileW(files, i, Some(&mut text)) as usize;
                String::from_utf16_lossy(&text[..n])
            })
            .collect()
    }
}

// Files on the clipboard and whether they were cut. None when it holds
// something else, such as mail attachments, which only Windows can paste.
pub fn clipboard(hwnd: HWND) -> Option<(Vec<String>, bool)> {
    unsafe {
        OpenClipboard(Some(hwnd)).ok()?;
        let read = || {
            let data = GetClipboardData(CF_HDROP.0 as u32).ok()?;
            let paths = dropped(HDROP(data.0));
            let format = RegisterClipboardFormatW(w!("Preferred DropEffect"));
            let effect = GetClipboardData(format)
                .ok()
                .and_then(|data| {
                    let memory = HGLOBAL(data.0);
                    let value = GlobalLock(memory).cast::<u32>();
                    let effect = (!value.is_null()).then(|| value.read_unaligned());
                    let _ = GlobalUnlock(memory);
                    effect
                })
                .unwrap_or(DROPEFFECT_COPY.0);
            if paths.is_empty() || effect & (DROPEFFECT_COPY.0 | DROPEFFECT_MOVE.0) == 0 {
                return None;
            }
            Some((paths, effect & DROPEFFECT_COPY.0 == 0))
        };
        let found = read();
        let _ = CloseClipboard();
        found
    }
}
