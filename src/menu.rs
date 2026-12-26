use crate::{
    App, copy,
    jobs::{self, Job, Record, Step},
    places, shell,
};
use std::{
    cell::RefCell,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
};
use windows::{
    Win32::{
        Foundation::*,
        Storage::FileSystem::{FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_SYSTEM},
        System::{
            DataExchange::*, Diagnostics::Debug::MessageBeep, Memory::*, Ole::CF_UNICODETEXT,
        },
        UI::{Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
    },
    core::{Error, HRESULT, HSTRING, Interface, PCSTR, PCWSTR, PSTR, Result, s, w},
};

const SHELF: usize = 31;
const SVG_PNG: usize = 34;
const LIMIT: usize = 33;
const FORMAT: usize = 40;
const OPEN: usize = 1;
const NEW_TAB: usize = 26;
const OPEN_WITH: usize = 2;
const RENAME: usize = 3;
pub(crate) const COPY: usize = 4;
pub(crate) const CUT: usize = 5;
pub(crate) const PASTE: usize = 6;
const RECYCLE: usize = 7;
const ERASE: usize = 8;
const PROPERTIES: usize = 9;
pub const CREATE: usize = 10;
const ZIP_OPEN: usize = 11;
const ZIP_ADD: usize = 12;
pub(crate) const COPY_PATH: usize = 13;
const UNDO: usize = 14;
const SELECT_ALL: usize = 15;
pub(crate) const WEIGH: usize = 25;
// Room for the numbers of other commands.
pub(crate) const HIDE: usize = 20;
pub(crate) const SHOW_HIDDEN: usize = 21;

fn zip_dir() -> Option<&'static Path> {
    static DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
    DIR.get_or_init(|| {
        ["ProgramFiles", "ProgramFiles(x86)"]
            .into_iter()
            .filter_map(std::env::var_os)
            .map(|dir| PathBuf::from(dir).join("7-Zip"))
            .find(|dir| dir.join("7zFM.exe").is_file() && dir.join("7zG.exe").is_file())
    })
    .as_deref()
}

struct Popup(HMENU);
impl Drop for Popup {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyMenu(self.0);
        }
    }
}

impl Popup {
    fn line(&self, id: usize, label: &str) -> Result<()> {
        unsafe {
            AppendMenuW(
                self.0,
                if id == 0 { MF_SEPARATOR } else { MF_STRING },
                id,
                &HSTRING::from(label),
            )
        }
    }
    // Virtual places list files kept elsewhere, so nothing there can be
    // renamed, moved or deleted by accident.
    fn build(
        chosen: &[(String, bool)],
        directory: bool,
        real: bool,
        undo: Option<&str>,
    ) -> Result<Self> {
        let count = chosen.len();
        let menu = Self(unsafe { CreatePopupMenu()? });
        if count > 0 {
            if count == 1 {
                menu.line(OPEN, "Otwórz\tEnter")?;
                if !directory {
                    menu.line(OPEN_WITH, "Otwórz za pomocą…")?;
                } else {
                    menu.line(NEW_TAB, "Otwórz w nowej karcie\tCtrl+Enter")?;
                }
                if real {
                    menu.line(RENAME, "Zmień nazwę\tF2")?;
                }
            }
            if real && count > 1 {
                menu.line(RENAME, "Zmień nazwy…\tF2")?;
            }
            let all = |types: &str| {
                chosen.iter().all(|(p, d)| {
                    !d && Path::new(p)
                        .extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| {
                            types.split_whitespace().any(|t| t.eq_ignore_ascii_case(e))
                        })
                })
            };
            let images = all("png jpg jpeg bmp webp avif tif tiff");
            if all("svg") {
                menu.line(SVG_PNG, "Konwertuj do PNG")?;
            }
            if images {
                let sub = Self(unsafe { CreatePopupMenu()? });
                for (i, f) in crate::toolbox::FORMATS.iter().enumerate() {
                    if !all(f) {
                        sub.line(FORMAT + i, f)?;
                    }
                }
                unsafe {
                    AppendMenuW(menu.0, MF_POPUP, sub.0.0 as usize, w!("Konwertuj do"))?;
                }
                std::mem::forget(sub);
            }
            if images || all("mp4 mov avi mkv webm m4v wmv") {
                menu.line(
                    LIMIT,
                    if images {
                        "Zmniejsz do… (WebP)"
                    } else {
                        "Zmniejsz do… (MP4)"
                    },
                )?;
            }
            menu.line(SHELF, "Dodaj do półki")?;
            if real && (directory || count > 1) {
                menu.line(WEIGH, "Policz rozmiary folderów\tCtrl+Shift+S")?;
            }
            if real && zip_dir().is_some() {
                let sub = Self(unsafe { CreatePopupMenu()? });
                if count == 1 {
                    sub.line(ZIP_OPEN, "Otwórz w 7-Zip")?;
                }
                sub.line(ZIP_ADD, "Dodaj do archiwum…")?;
                unsafe {
                    AppendMenuW(menu.0, MF_POPUP, sub.0.0 as usize, w!("7-Zip"))?;
                }
                // DestroyMenu on the parent now owns the submenu.
                std::mem::forget(sub);
            }
            menu.line(0, "")?;
            menu.line(COPY, "Kopiuj\tCtrl+C")?;
            if real {
                menu.line(CUT, "Wytnij\tCtrl+X")?;
            }
            let label = if count == 1 {
                "Kopiuj ścieżkę\tCtrl+Shift+C".into()
            } else {
                format!("Kopiuj ścieżki ({count})\tCtrl+Shift+C")
            };
            menu.line(COPY_PATH, &label)?;
            menu.line(0, "")?;
            if real {
                menu.line(RECYCLE, "Usuń do Kosza\tDel")?;
                menu.line(ERASE, "Usuń na stałe…\tShift+Del")?;
                menu.line(0, "")?;
            }
        } else {
            menu.line(CREATE, "Nowy folder\tCtrl+Shift+N")?;
            menu.line(WEIGH, "Policz rozmiary folderów\tCtrl+Shift+S")?;
            menu.line(
                PASTE,
                if crate::toolbox::bitmap() {
                    "Wklej jako PNG\tCtrl+V"
                } else {
                    "Wklej\tCtrl+V"
                },
            )?;
            if let Some(undo) = undo {
                menu.line(UNDO, &format!("Cofnij {undo}\tCtrl+Z"))?;
            }
            menu.line(COPY_PATH, "Kopiuj ścieżkę folderu\tCtrl+Shift+C")?;
            menu.line(0, "")?;
        }
        menu.line(PROPERTIES, "Właściwości\tAlt+Enter")?;
        Ok(menu)
    }
}

pub(crate) fn remove(app: &App, paths: &[String], permanent: bool, ask: bool) -> Result<()> {
    if paths.is_empty() {
        return Ok(());
    }
    if paths.iter().any(|path| Path::new(path).parent().is_none()) {
        return Err(Error::new(E_ACCESSDENIED, "Nie można usunąć dysku."));
    }
    if permanent && ask {
        let count = paths.len();
        let names: Vec<_> = paths.iter().take(4).map(|p| places::label(p)).collect();
        let prompt = format!(
            "Usunąć na stałe zaznaczone elementy ({count})?\n\n{}{}\n\nTa operacja pomija Kosz.",
            names.join("\n"),
            if count > 4 { "\n…" } else { "" }
        );
        let answer = unsafe {
            MessageBoxW(
                Some(app.hwnd),
                &HSTRING::from(prompt),
                w!("Trwałe usuwanie"),
                MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
            )
        };
        if answer != IDYES {
            return Ok(());
        }
    }
    let paths = paths.to_vec();
    app.jobs
        .start(app.hwnd, Job::Delete { paths, permanent }, 0);
    Ok(())
}

fn paste(app: &App, dir: String) -> Result<()> {
    let hwnd = app.hwnd;
    let Some((paths, cut)) = jobs::clipboard(hwnd) else {
        shell::invoke(&shell::background(&dir, hwnd)?, s!("paste"), hwnd)?;
        app.list().changed();
        return Ok(());
    };
    if !cut {
        app.jobs.start(hwnd, Job::Copy { paths, dir }, 0);
        return Ok(());
    }
    let paths = jobs::outside(paths, &dir);
    if !paths.is_empty() {
        let ticket = unsafe { GetClipboardSequenceNumber() } as usize;
        app.jobs.start(hwnd, Job::Move { paths, dir }, ticket);
    }
    Ok(())
}

fn undo(app: &App) {
    // During a long copy it would take back something older by surprise.
    let last = if app.jobs.busy() {
        None
    } else {
        app.jobs.last()
    };
    match last {
        Some(record) => app.jobs.start(app.hwnd, Job::Undo(record), 0),
        None => unsafe {
            let _ = MessageBeep(MB_OK);
        },
    }
}

// Changes the name at once. False leaves everything as it was, for Windows to
// explain: a taken or wrong name, missing rights or a folder it looks after.
pub(crate) fn valid_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim_end();
    let port = |kind: &str| {
        let head = stem
            .get(..3)
            .is_some_and(|head| head.eq_ignore_ascii_case(kind));
        head && stem.chars().count() == 4
    };
    let device = ["con", "prn", "aux", "nul", "conin$", "conout$"]
        .iter()
        .any(|word| stem.eq_ignore_ascii_case(word));
    let wrong = |c: char| c < ' ' || r#"\/:*?"<>|"#.contains(c);
    if name.contains(wrong) || name.ends_with([' ', '.']) || device || port("com") || port("lpt") {
        return false;
    }
    !name.is_empty()
}
fn rename_now(path: &str, name: &str) -> bool {
    if !valid_name(name) {
        return false;
    }
    let looks = FILE_ATTRIBUTE_READONLY.0 | FILE_ATTRIBUTE_SYSTEM.0;
    let Ok(data) = std::fs::symlink_metadata(copy::wide(path)) else {
        return false;
    };
    if data.is_dir() && data.file_attributes() & looks != 0 {
        return false;
    }
    let new = Path::new(path).with_file_name(name);
    let new = new.to_string_lossy();
    if !copy::rename(path, &new) {
        return false;
    }
    let event = if data.is_dir() {
        SHCNE_RENAMEFOLDER
    } else {
        SHCNE_RENAMEITEM
    };
    let (old, new) = (HSTRING::from(path), HSTRING::from(&*new));
    let (old, new) = (Some(old.as_ptr().cast()), Some(new.as_ptr().cast()));
    unsafe { SHChangeNotify(event, SHCNF_PATHW, old, new) };
    true
}

pub(crate) fn rename(hwnd: HWND, path: &str, name: &str) -> Result<()> {
    if rename_now(path, name) {
        return Ok(());
    }
    unsafe {
        let op = shell::operation(hwnd, FOF_ALLOWUNDO | FOFX_ADDUNDORECORD)?;
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path), None)?;
        op.RenameItem(&item, &HSTRING::from(name), None)?;
        op.PerformOperations()
    }
}

pub(crate) fn new_folder(base: &Path) -> std::io::Result<PathBuf> {
    for n in 1..=10000 {
        let name = if n == 1 {
            "Nowy folder".to_string()
        } else {
            format!("Nowy folder ({n})")
        };
        let path = base.join(name);
        match std::fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::ErrorKind::AlreadyExists.into())
}

fn create(app: &App, dir: &str) -> Result<()> {
    let path =
        new_folder(Path::new(dir)).map_err(|e| Error::new(E_FAIL, crate::disk::plain(&e)))?;
    app.jobs.remember(Record {
        label: "tworzenie folderu",
        steps: vec![Step::Created(path.to_string_lossy().into_owned())],
        lost: None,
    });
    app.sidebar.refresh(dir);
    app.list()
        .want(vec![places::label(&path.to_string_lossy()).into()], true);
    Ok(())
}

// The chosen folders, or all of them, which then get sorted by size.
fn weigh(app: &App, dir: String) {
    let chosen = app.list().selected();
    let (paths, sort) = if chosen.is_empty() {
        (app.list().folders(), Some(dir))
    } else {
        let folders = chosen.into_iter().filter(|(_, folder)| *folder);
        (folders.map(|(path, _)| path).collect(), None)
    };
    if !paths.is_empty() {
        crate::sizes::start(app.hwnd, paths, sort);
        app.list().repaint();
    }
}

fn archive(paths: &[String], add: bool) -> Result<()> {
    let Some(dir) = zip_dir() else { return Ok(()) };
    let path = &paths[0];
    let mut launch = Command::new(dir.join(if add { "7zG.exe" } else { "7zFM.exe" }));
    if add {
        launch
            .arg("a")
            .arg("-ad")
            .arg(format!("{path}.7z"))
            .arg("--")
            .args(paths);
    } else {
        launch.arg(path);
    }
    launch
        .spawn()
        .map_err(|e| Error::new(E_FAIL, crate::disk::plain(&e)))?;
    Ok(())
}

pub(crate) fn execute(app: &App, id: usize) -> Result<()> {
    let hwnd = app.hwnd;
    let list = &app.list();
    let dir = list.path();
    let real = Path::new(&dir).is_absolute();
    let paths: Vec<_> = list.selected().into_iter().map(|(p, _)| p).collect();
    let verb = |verb: PCSTR| shell::invoke(&shell::menu(&paths)?, verb, hwnd);
    match id {
        SELECT_ALL => list.select_all(),
        PROPERTIES if paths.is_empty() && real => {
            shell::invoke(&shell::menu(&[dir])?, s!("properties"), hwnd)?
        }
        COPY_PATH if paths.is_empty() => app.action(crate::COPY)?,
        PASTE if real && crate::toolbox::bitmap() => {
            let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
            let name = format!(
                "Obraz {:04}-{:02}-{:02} {:02}-{:02}-{:02}-{:03}.png",
                t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds
            );
            crate::toolbox::launch("png", &dir, std::slice::from_ref(&name));
            list.want(vec![name], true);
        }
        PASTE if real => paste(app, dir)?,
        WEIGH if real => weigh(app, dir),
        UNDO => undo(app),
        CREATE if real => create(app, &dir)?,
        SHOW_HIDDEN => {
            places::show_hidden().map_err(|e| Error::new(E_FAIL, crate::disk::plain(&e)))?;
            list.refresh();
        }
        _ if paths.is_empty() => {}
        SVG_PNG => crate::toolbox::launch("svg", &dir, &paths),
        SHELF => crate::toolbox::launch(crate::toolbox::SHELF, &dir, &paths),
        LIMIT => crate::toolbox::launch("limit", &dir, &paths),
        FORMAT..=43 => crate::toolbox::launch(crate::toolbox::FORMATS[id - FORMAT], &dir, &paths),
        NEW_TAB => {
            if paths.len() > crate::MANY && !app.agrees(paths.len()) {
                return Ok(());
            }
            app.open_behind(&paths[1..].iter().collect::<Vec<_>>());
            app.open_tab(&paths[0], true);
        }
        OPEN => app.open_files(),
        HIDE => {
            places::hide(&paths).map_err(|e| Error::new(E_FAIL, crate::disk::plain(&e)))?;
            list.refresh();
        }
        COPY => {
            jobs::to_clipboard(hwnd, &paths, false)?;
            app.mark_cut(&[]);
        }
        PROPERTIES if paths.len() > 1 => unsafe {
            SHMultiFileProperties(&shell::data(&paths)?, 0)?;
        },
        PROPERTIES => verb(s!("properties"))?,
        COPY_PATH => copy_text(hwnd, &paths.join("\r\n"))?,
        OPEN_WITH => unsafe {
            let text = HSTRING::from(&paths[0]);
            SHOpenWithDialog(
                Some(hwnd),
                &OPENASINFO {
                    pcszFile: PCWSTR(text.as_ptr()),
                    pcszClass: PCWSTR::null(),
                    oaifInFlags: OAIF_EXEC,
                },
            )?;
        },
        _ if !real => {}
        CUT => {
            jobs::to_clipboard(hwnd, &paths, true)?;
            app.mark_cut(&paths);
        }
        RENAME if paths.len() > 1 => crate::toolbox::launch("rename", &dir, &paths),
        RENAME => list.rename(),
        RECYCLE | ERASE => remove(app, &paths, id == ERASE, true)?,
        ZIP_OPEN | ZIP_ADD => archive(&paths, id == ZIP_ADD)?,
        _ => {}
    }
    Ok(())
}

// One path in a line, ready to paste into a message or a prompt.
// Text from the clipboard, or nothing.
pub(crate) fn pasted_text(hwnd: HWND) -> Vec<u16> {
    let mut text = Vec::new();
    unsafe {
        if OpenClipboard(Some(hwnd)).is_ok() {
            if let Ok(data) = GetClipboardData(CF_UNICODETEXT.0 as u32) {
                let memory = HGLOBAL(data.0);
                let place = GlobalLock(memory).cast::<u16>();
                if !place.is_null() {
                    let units = std::slice::from_raw_parts(place, GlobalSize(memory) / 2);
                    text = units
                        .iter()
                        .copied()
                        .take_while(|unit| *unit != 0)
                        .collect();
                    let _ = GlobalUnlock(memory);
                }
            }
            let _ = CloseClipboard();
        }
    }
    text
}
pub(crate) fn copy_text(hwnd: HWND, text: &str) -> Result<()> {
    let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
    unsafe {
        OpenClipboard(Some(hwnd))?;
        let copy = || -> Result<()> {
            EmptyClipboard()?;
            let memory = GlobalAlloc(GMEM_MOVEABLE, units.len() * 2)?;
            let place = GlobalLock(memory).cast::<u16>();
            if place.is_null() {
                return Err(Error::from_thread());
            }
            place.copy_from_nonoverlapping(units.as_ptr(), units.len());
            let _ = GlobalUnlock(memory);
            // The clipboard owns the memory from now on.
            SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(memory.0)))?;
            Ok(())
        };
        let result = copy();
        let _ = CloseClipboard();
        result
    }
}

pub(crate) fn run(app: &App, id: usize) {
    if let Err(e) = execute(app, id) {
        report(app.hwnd, e);
    }
}
pub fn report(hwnd: HWND, error: Error) {
    // The user closed a system dialog, which needs no comment.
    let quiet = [
        HRESULT::from_win32(ERROR_CANCELLED.0),
        COPYENGINE_E_USER_CANCELLED,
    ];
    if cfg!(test) {
        println!("   komunikat: {error}");
        return;
    }
    if !quiet.contains(&error.code()) {
        unsafe {
            MessageBoxW(
                Some(hwnd),
                &HSTRING::from(error.message()),
                w!("Pliki"),
                MB_ICONWARNING,
            );
        }
    }
}

pub fn shortcut(app: &App, key: VIRTUAL_KEY, ctrl: bool, shift: bool, alt: bool) -> bool {
    let id = match key {
        VK_C if ctrl && shift => COPY_PATH,
        VK_C if ctrl => COPY,
        VK_X if ctrl => CUT,
        VK_V if ctrl => PASTE,
        VK_Z if ctrl => UNDO,
        VK_A if ctrl => SELECT_ALL,
        VK_N if ctrl && shift => CREATE,
        VK_S if ctrl && shift => WEIGH,
        VK_DELETE if shift => ERASE,
        VK_DELETE => RECYCLE,
        VK_F2 => RENAME,
        VK_RETURN if alt => PROPERTIES,
        VK_RETURN if ctrl => {
            let chosen = app.list().selected();
            if chosen.is_empty() || chosen.iter().any(|(_, folder)| !folder) {
                return false;
            }
            NEW_TAB
        }
        _ => return false,
    };
    run(app, id);
    true
}

#[cfg(test)]
pub static OPENED: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);

pub fn open(app: &App, lp: LPARAM) {
    if let Err(e) = popup(app, lp) {
        report(app.hwnd, e);
    }
}

fn menu_point(app: &App, lp: LPARAM) -> POINT {
    if lp.0 == -1 {
        app.list().anchor()
    } else {
        POINT {
            x: lp.0 as i16 as i32,
            y: (lp.0 >> 16) as i16 as i32,
        }
    }
}

fn popup(app: &App, lp: LPARAM) -> Result<()> {
    let dir = app.list().path();
    let real = Path::new(&dir).is_absolute();
    let chosen = app.list().selected();
    #[cfg(test)]
    {
        OPENED.store(chosen.len() as i32, std::sync::atomic::Ordering::Relaxed);
        if std::env::var_os("EXPLORER_TEST_ROOT").is_some() {
            return Ok(());
        }
    }
    let recent = dir == crate::RECENT;
    if chosen.is_empty() && !real {
        let hidden = if recent { places::hidden().len() } else { 0 };
        if hidden > 0 {
            let menu = Popup(unsafe { CreatePopupMenu()? });
            menu.line(SHOW_HIDDEN, &format!("Przywróć ukryte ({hidden})"))?;
            let id = track(menu.0, menu_point(app, lp), app.hwnd);
            execute(app, id)?;
        }
        return Ok(());
    }
    let point = menu_point(app, lp);
    if crate::key_down(VK_SHIFT) {
        let paths: Vec<_> = chosen.into_iter().map(|(p, _)| p).collect();
        return system(app, point, &paths, &dir);
    }
    let menu = Popup::build(
        &chosen,
        chosen.len() == 1 && chosen[0].1,
        real,
        app.jobs.label(),
    )?;
    if recent {
        menu.line(0, "")?;
        menu.line(HIDE, "Ukryj z Ostatnich")?;
    }
    let id = track(menu.0, point, app.hwnd);
    if id != 0 && dir == app.list().path() {
        execute(app, id)?;
    }
    Ok(())
}

// The menu of a folder in the tree.
pub(crate) fn branch_lines(app: &App, path: &str) -> Vec<(usize, &'static str)> {
    let mut lines = vec![(NEW_TAB, "Otwórz w nowej karcie")];
    if Path::new(path).is_absolute() {
        let pinned = app.sidebar.pinned(path);
        lines.extend([
            (
                crate::PIN,
                if pinned {
                    "Usuń z ulubionych"
                } else {
                    "Dodaj do ulubionych"
                },
            ),
            (COPY_PATH, "Kopiuj ścieżkę"),
            (0, ""),
            (PROPERTIES, "Właściwości"),
        ]);
    }
    lines
}
pub(crate) fn branch_run(app: &App, path: &str, id: usize) -> Result<()> {
    match id {
        NEW_TAB => app.open_tab(path, true),
        crate::PIN => app.pin(path),
        COPY_PATH => copy_text(app.hwnd, path)?,
        PROPERTIES => {
            let menu = shell::menu(&[path.to_string()])?;
            shell::invoke(&menu, s!("properties"), app.hwnd)?
        }
        _ => {}
    }
    Ok(())
}
pub fn branch(app: &App, path: &str, point: POINT) {
    let show = || -> Result<()> {
        let menu = Popup(unsafe { CreatePopupMenu()? });
        for (id, name) in branch_lines(app, path) {
            menu.line(id, name)?;
        }
        branch_run(app, path, track(menu.0, point, app.hwnd))
    };
    if let Err(e) = show() {
        report(app.hwnd, e);
    }
}

// The number of panes chosen in a menu, or zero.
pub fn panes(hwnd: HWND, point: POINT, now: usize) -> usize {
    let Ok(menu) = (unsafe { CreatePopupMenu() }) else {
        return 0;
    };
    let menu = Popup(menu);
    let names = [
        "Jedna kolumna\tCtrl+Alt+1",
        "Dwie kolumny\tCtrl+Alt+2",
        "Trzy kolumny\tCtrl+Alt+3",
        "Cztery kafle\tCtrl+Alt+4",
    ];
    for (i, name) in names.iter().enumerate() {
        let _ = menu.line(i + 1, name);
    }
    unsafe {
        let _ = CheckMenuRadioItem(menu.0, 1, 4, now as u32, MF_BYCOMMAND.0);
    }
    track(menu.0, point, hwnd)
}

fn track(menu: HMENU, point: POINT, hwnd: HWND) -> usize {
    let flags = TPM_RETURNCMD | TPM_RIGHTBUTTON;
    unsafe { TrackPopupMenu(menu, flags, point.x, point.y, None, hwnd, None).0 as usize }
}

thread_local! {
    // The complete Windows menu draws some of its entries through our window.
    static SYSTEM: RefCell<Option<IContextMenu3>> = const { RefCell::new(None) };
}
pub fn message(msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    if !matches!(
        msg,
        WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR
    ) {
        return None;
    }
    let menu = SYSTEM.with_borrow(Clone::clone)?;
    let mut result = LRESULT(0);
    unsafe { menu.HandleMenuMsg2(msg, wp, lp, Some(&mut result)).ok()? };
    Some(result)
}

fn system(app: &App, point: POINT, paths: &[String], dir: &str) -> Result<()> {
    unsafe {
        let context: IContextMenu = if paths.is_empty() {
            shell::background(dir, app.hwnd)?
        } else {
            shell::menu(paths)?
        };
        let popup = Popup(CreatePopupMenu()?);
        let flags = CMF_NORMAL | CMF_EXPLORE | CMF_EXTENDEDVERBS | CMF_CANRENAME;
        context
            .QueryContextMenu(popup.0, 0, 1, 0x7fff, flags)
            .ok()?;
        SYSTEM.set(context.cast().ok());
        let id = track(popup.0, point, app.hwnd);
        SYSTEM.set(None);
        if id == 0 {
            return Ok(());
        }
        let mut verb = [0u8; 64];
        let name = PSTR(verb.as_mut_ptr());
        let _ = context.GetCommandString(id - 1, GCS_VERBA, None, name, 64);
        if verb.starts_with(b"rename\0") {
            app.list().rename();
            return Ok(());
        }
        // Done by us, these can be undone.
        for (name, own) in [(&b"paste\0"[..], PASTE), (&b"delete\0"[..], RECYCLE)] {
            if verb.starts_with(name) && Path::new(dir).is_absolute() {
                return execute(app, own);
            }
        }
        context.InvokeCommand(&CMINVOKECOMMANDINFO {
            cbSize: size_of::<CMINVOKECOMMANDINFO>() as u32,
            hwnd: app.hwnd,
            lpVerb: PCSTR((id - 1) as *const u8),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        })?;
        app.list().changed();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renames_only_what_is_safe() {
        let dir = std::env::temp_dir().join(format!("pliki-nazwy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let at = |name: &str| dir.join(name).to_string_lossy().into_owned();
        std::fs::write(at("a.txt"), "a").unwrap();
        std::fs::write(at("b.txt"), "b").unwrap();
        for name in [
            "b.txt", "x?.txt", r"x\y", "x:y", "x.", "x ", "CON", "nul.txt", "Com1", "..",
        ] {
            assert!(!rename_now(&at("a.txt"), name), "{name}");
        }
        assert_eq!(std::fs::read(at("b.txt")).unwrap(), b"b");
        assert!(rename_now(&at("a.txt"), "A.txt"), "zmiana wielkości liter");
        assert!(rename_now(&at("A.txt"), "Zażółć command.txt"));
        assert_eq!(std::fs::read(at("Zażółć command.txt")).unwrap(), b"a");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
