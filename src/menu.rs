use crate::{App, app, key_down, places, shell::take_string};
use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
};
use windows::{
    Win32::{
        Foundation::*,
        Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, WIN32_FIND_DATAW},
        System::Com::*,
        UI::{Input::KeyboardAndMouse::VK_SHIFT, Shell::*, WindowsAndMessaging::*},
    },
    core::{Error, HRESULT, HSTRING, PCSTR, PCWSTR, Result, s, w},
};

const OPEN: usize = 1;
const OPEN_WITH: usize = 2;
const RENAME: usize = 3;
const COPY: usize = 4;
const CUT: usize = 5;
const PASTE: usize = 6;
const RECYCLE: usize = 7;
const ERASE: usize = 8;
const PROPERTIES: usize = 9;
const CREATE: usize = 10;
const ZIP_OPEN: usize = 11;
const ZIP_ADD: usize = 12;
const COPY_PATH: usize = 13;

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
    fn build(count: i32, directory: bool) -> Result<Self> {
        let menu = Self(unsafe { CreatePopupMenu()? });
        if count > 0 {
            if count == 1 {
                menu.line(OPEN, "Otwórz\tEnter")?;
                if !directory {
                    menu.line(OPEN_WITH, "Otwórz za pomocą…")?;
                }
                menu.line(RENAME, "Zmień nazwę\tF2")?;
            }
            if zip_dir().is_some() {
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
            menu.line(CUT, "Wytnij\tCtrl+X")?;
            if count == 1 {
                menu.line(COPY_PATH, "Kopiuj ścieżkę")?;
            }
            menu.line(0, "")?;
            menu.line(RECYCLE, "Usuń do Kosza\tDel")?;
            menu.line(ERASE, "Usuń na stałe…\tShift+Del")?;
            menu.line(0, "")?;
        } else {
            menu.line(CREATE, "Nowy folder\tCtrl+Shift+N")?;
            menu.line(PASTE, "Wklej\tCtrl+V")?;
            menu.line(COPY_PATH, "Kopiuj ścieżkę folderu")?;
            menu.line(0, "")?;
        }
        menu.line(PROPERTIES, "Właściwości\tAlt+Enter")?;
        Ok(menu)
    }
}

fn invoke(view: &IShellView, background: bool, verb: PCSTR, hwnd: HWND) -> Result<()> {
    // Do not request handlers or enumerate shell extensions when displaying the menu.
    unsafe {
        let ctx: IContextMenu = view.GetItemObject(if background {
            SVGIO_BACKGROUND
        } else {
            SVGIO_SELECTION
        })?;
        ctx.InvokeCommand(&CMINVOKECOMMANDINFO {
            cbSize: size_of::<CMINVOKECOMMANDINFO>() as u32,
            hwnd,
            lpVerb: verb,
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        })
    }
}

fn selected_path(items: &IShellItemArray, i: u32) -> Result<String> {
    unsafe {
        items
            .GetItemAt(i)?
            .GetDisplayName(SIGDN_FILESYSPATH)
            .map(take_string)
    }
}

// Use the find data already held by the folder view. Avoid opening a selected
// network or cloud path to decide which menu entries to display.
fn is_directory(folder: &IFolderView2) -> Result<bool> {
    unsafe {
        let parent: IShellFolder = folder.GetFolder()?;
        let id = folder.Item(folder.GetSelectedItem(-1)?)?;
        let mut data = WIN32_FIND_DATAW::default();
        let result = SHGetDataFromIDListW(
            &parent,
            id,
            SHGDFIL_FINDDATA,
            (&mut data as *mut WIN32_FIND_DATAW).cast(),
            size_of::<WIN32_FIND_DATAW>() as i32,
        );
        CoTaskMemFree(Some(id.cast()));
        result?;
        Ok(data.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0)
    }
}

fn remove(hwnd: HWND, items: &IShellItemArray, permanent: bool) -> Result<()> {
    unsafe {
        let count = items.GetCount()?;
        if count == 0 {
            return Ok(());
        }
        let mut names = Vec::new();
        for i in 0..count {
            let path = selected_path(items, i)?;
            if Path::new(&path).parent().is_none() {
                return Err(Error::new(E_ACCESSDENIED, "Nie można usunąć dysku."));
            }
            if i < 4 {
                names.push(places::label(&path).to_string());
            }
        }
        let flags = if permanent {
            let prompt = format!(
                "Usunąć na stałe zaznaczone elementy ({count})?\n\n{}{}\n\nTa operacja pomija Kosz.",
                names.join("\n"),
                if count > 4 { "\n…" } else { "" }
            );
            if MessageBoxW(
                Some(hwnd),
                &HSTRING::from(prompt),
                w!("Trwałe usuwanie"),
                MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
            ) != IDYES
            {
                return Ok(());
            }
            FOF_NOCONFIRMATION
        } else {
            FOFX_RECYCLEONDELETE | FOFX_ADDUNDORECORD | FOF_WANTNUKEWARNING
        };
        let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_INPROC_SERVER)?;
        op.SetOwnerWindow(hwnd)?;
        op.SetOperationFlags(flags)?;
        op.DeleteItems(items)?;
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

fn create(app: &App, view: &IShellView, dir: &str) -> Result<()> {
    let path = new_folder(Path::new(dir)).map_err(|e| Error::new(E_FAIL, e.to_string()))?;
    app.sidebar.refresh(dir);
    unsafe {
        let wide = HSTRING::from(path.as_os_str());
        SHChangeNotify(
            SHCNE_MKDIR,
            SHCNF_PATHW | SHCNF_FLUSH,
            Some(wide.as_ptr().cast()),
            None,
        );
        let mut pidl = std::ptr::null_mut();
        SHParseDisplayName(&wide, None, &mut pidl, 0, None)?;
        let flags = SVSI_EDIT.0 | SVSI_DESELECTOTHERS.0 | SVSI_ENSUREVISIBLE.0 | SVSI_FOCUSED.0;
        let result = view.SelectItem(ILFindLastID(pidl), flags as u32);
        ILFree(Some(pidl));
        result
    }
}

fn archive(items: &IShellItemArray, add: bool) -> Result<()> {
    let Some(dir) = zip_dir() else { return Ok(()) };
    let path = selected_path(items, 0)?;
    let mut launch = Command::new(dir.join(if add { "7zG.exe" } else { "7zFM.exe" }));
    if add {
        launch
            .arg("a")
            .arg("-ad")
            .arg(format!("{path}.7z"))
            .arg("--");
        for i in 0..unsafe { items.GetCount()? } {
            launch.arg(selected_path(items, i)?);
        }
    } else {
        launch.arg(path);
    }
    launch
        .spawn()
        .map_err(|e| Error::new(E_FAIL, e.to_string()))?;
    Ok(())
}

fn execute(app: &App, view: &IShellView, id: usize, count: i32, dir: &str) -> Result<()> {
    let hwnd = app.hwnd;
    match id {
        COPY => invoke(view, false, s!("copy"), hwnd),
        CUT => invoke(view, false, s!("cut"), hwnd),
        PASTE => invoke(view, true, s!("paste"), hwnd),
        PROPERTIES => invoke(view, count == 0, s!("properties"), hwnd),
        CREATE => create(app, view, dir),
        COPY_PATH if count == 0 => app.action(crate::COPY),
        _ => unsafe {
            let folder = app.browser.folder()?;
            let items = folder.GetSelection(false)?;
            if items.GetCount()? as i32 != count || count < 1 {
                return Ok(());
            }
            match id {
                RENAME => {
                    let index = folder.GetSelectedItem(-1)?;
                    folder.SelectItem(
                        index,
                        (SVSI_EDIT.0 | SVSI_FOCUSED.0 | SVSI_ENSUREVISIBLE.0) as u32,
                    )
                }
                RECYCLE | ERASE => remove(hwnd, &items, id == ERASE),
                ZIP_OPEN | ZIP_ADD => archive(&items, id == ZIP_ADD),
                OPEN | OPEN_WITH | COPY_PATH => {
                    let path = selected_path(&items, 0)?;
                    if id == COPY_PATH {
                        SetWindowTextW(app.edit, &HSTRING::from(&path))?;
                        crate::select_all(app.edit);
                        SendMessageW(app.edit, WM_COPY, None, None);
                        app.address();
                        Ok(())
                    } else if Path::new(&path).is_dir() {
                        app.browser.open(&path)
                    } else if id == OPEN_WITH {
                        let text = HSTRING::from(&path);
                        SHOpenWithDialog(
                            Some(hwnd),
                            &OPENASINFO {
                                pcszFile: PCWSTR(text.as_ptr()),
                                pcszClass: PCWSTR::null(),
                                oaifInFlags: OAIF_EXEC,
                            },
                        )
                    } else {
                        invoke(view, false, s!("open"), hwnd)
                    }
                }
                _ => Ok(()),
            }
        },
    }
}

#[cfg(test)]
pub static OPENED: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);

fn popup(app: &App, lp: LPARAM) -> Result<()> {
    let view = app.browser.view()?;
    let dir = app.browser.nav.borrow().path.clone();
    let folder = app.browser.folder()?;
    let count = unsafe { folder.ItemCount(SVGIO_SELECTION)? };
    let menu = Popup::build(count, count == 1 && is_directory(&folder).unwrap_or(false))?;
    #[cfg(test)]
    {
        OPENED.store(count, std::sync::atomic::Ordering::Relaxed);
        if std::env::var_os("EXPLORER_TEST_ROOT").is_some() {
            return Ok(());
        }
    }
    let mut point = POINT {
        x: lp.0 as i16 as i32,
        y: (lp.0 >> 16) as i16 as i32,
    };
    unsafe {
        if lp.0 == -1 {
            GetCursorPos(&mut point)?;
        }
        let cmd = TrackPopupMenu(
            menu.0,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
            point.x,
            point.y,
            None,
            app.hwnd,
            None,
        )
        .0;
        if cmd != 0
            && view.GetWindow()? == app.browser.view()?.GetWindow()?
            && dir == app.browser.nav.borrow().path
        {
            execute(app, &view, cmd as usize, count, &dir)?;
        }
    }
    Ok(())
}

const SUBCLASS: usize = 0x4552;

extern "system" fn intercept(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    unsafe {
        if msg == WM_NCDESTROY {
            let _ = RemoveWindowSubclass(hwnd, Some(intercept), id);
        }
        if msg == WM_CONTEXTMENU
            && !key_down(VK_SHIFT)
            && let Some(a) = app()
            && !a.recent.active.get()
            && Path::new(&a.browser.nav.borrow().path).is_absolute()
        {
            if let Err(e) = popup(&a, lp)
                && e.code() != HRESULT::from_win32(ERROR_CANCELLED.0)
            {
                MessageBoxW(
                    Some(a.hwnd),
                    &HSTRING::from(e.message()),
                    w!("Pliki"),
                    MB_ICONWARNING,
                );
            }
            return LRESULT(0);
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }
}

extern "system" fn attach_child(hwnd: HWND, _: LPARAM) -> windows::core::BOOL {
    unsafe {
        let mut buf = [0; 64];
        let len = GetClassNameW(hwnd, &mut buf);
        let class = String::from_utf16_lossy(&buf[..len as usize]);
        if matches!(
            class.as_str(),
            "DirectUIHWND" | "SysListView32" | "SHELLDLL_DefView"
        ) {
            let _ = SetWindowSubclass(hwnd, Some(intercept), SUBCLASS, 0);
        }
    }
    TRUE
}

pub fn attach(view: &IShellView) {
    unsafe {
        if let Ok(hwnd) = view.GetWindow() {
            let _ = SetWindowSubclass(hwnd, Some(intercept), SUBCLASS, 0);
            let _ = EnumChildWindows(Some(hwnd), Some(attach_child), LPARAM(0));
        }
    }
}
