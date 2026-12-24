// Thin helpers over Windows Shell. Used on demand, never to list a folder.
use crate::jobs;
use windows::{
    Win32::{
        Foundation::{GlobalFree, HWND},
        System::{
            Com::*,
            DataExchange::RegisterClipboardFormatW,
            Memory::*,
            Ole::{CF_HDROP, ReleaseStgMedium},
        },
        UI::{
            Shell::{Common::ITEMIDLIST, *},
            WindowsAndMessaging::*,
        },
    },
    core::{GUID, HSTRING, Interface, PCSTR, PWSTR, Result},
};

pub fn take_string(value: PWSTR) -> String {
    unsafe {
        let text = String::from_utf16_lossy(value.as_wide());
        CoTaskMemFree(Some(value.0.cast()));
        text
    }
}

// COM for the current background thread.
pub struct Com(bool);
impl Com {
    pub fn new() -> Self {
        Self(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok())
    }
}
impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() }
        }
    }
}

struct Pidl(*mut ITEMIDLIST);
impl Drop for Pidl {
    fn drop(&mut self) {
        unsafe { ILFree(Some(self.0)) }
    }
}

// A folder whose files are being named to the Shell.
struct Near<'a> {
    path: &'a str,
    base: Pidl,
    folder: IShellFolder,
}
impl<'a> Near<'a> {
    fn new(path: &'a str) -> Result<Self> {
        unsafe {
            // Without the last mark "C:" would mean something else.
            let item: IShellItem =
                SHCreateItemFromParsingName(&HSTRING::from(format!(r"{path}\")), None)?;
            let folder: IShellFolder = item.BindToHandler(None, &BHID_SFObject)?;
            let base = Pidl(SHGetIDListFromObject(&folder)?);
            Ok(Self { path, base, folder })
        }
    }
    fn child(&self, name: &str) -> Result<Pidl> {
        unsafe {
            let mut id = std::ptr::null_mut();
            let (text, none) = (HSTRING::from(name), std::ptr::null_mut());
            (self.folder).ParseDisplayName(HWND::default(), None, &text, None, &mut id, none)?;
            let id = Pidl(id);
            Ok(Pidl(ILCombine(Some(self.base.0), Some(id.0))))
        }
    }
}

pub fn items(paths: &[String]) -> Result<IShellItemArray> {
    unsafe {
        let mut all = Vec::with_capacity(paths.len());
        let mut near: Option<Near> = None;
        for path in paths {
            // Following the whole path anew for every file takes much longer.
            let quick = path.rsplit_once('\\').and_then(|(dir, name)| {
                if name.is_empty() || paths.len() == 1 {
                    return None;
                }
                if near.as_ref().is_none_or(|near| near.path != dir) {
                    near = Near::new(dir).ok();
                }
                near.as_ref()?.child(name).ok().filter(|id| !id.0.is_null())
            });
            if let Some(id) = quick {
                all.push(id);
                continue;
            }
            let mut id = std::ptr::null_mut();
            SHParseDisplayName(&HSTRING::from(path), None, &mut id, 0, None)?;
            all.push(Pidl(id));
        }
        let ids: Vec<_> = all.iter().map(|id| id.0.cast_const()).collect();
        SHCreateShellItemArrayFromIDLists(&ids)
    }
}

fn handler<T: Interface>(paths: &[String], id: &GUID) -> Result<T> {
    unsafe { items(paths)?.BindToHandler(None, id) }
}
pub fn data(paths: &[String]) -> Result<IDataObject> {
    handler(paths, &BHID_DataObject)
}
// Up to this many files the Shell describes in a moment.
pub const FEW: usize = 200;
// How the Shell itself names files. Explorer needs it to paste shortcuts.
pub fn id_list(paths: &[String]) -> Result<Vec<u8>> {
    unsafe {
        let format = FORMATETC {
            cfFormat: RegisterClipboardFormatW(CFSTR_SHELLIDLIST) as u16,
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
            ..Default::default()
        };
        let mut medium = data(paths)?.GetData(&format)?;
        let memory = medium.u.hGlobal;
        let place = GlobalLock(memory).cast::<u8>();
        let mut bytes = Vec::new();
        if !place.is_null() {
            bytes.extend_from_slice(std::slice::from_raw_parts(place, GlobalSize(memory)));
            let _ = GlobalUnlock(memory);
        }
        ReleaseStgMedium(&mut medium);
        Ok(bytes)
    }
}

// Files to drag. The Shell describes a few of them in every way it knows, but
// for thousands that would hold the window, so those come as plain paths.
pub fn dragged(paths: &[String]) -> Result<IDataObject> {
    if paths.len() <= FEW {
        return data(paths);
    }
    unsafe {
        let data: IDataObject = SHCreateDataObject(None, None, None)?;
        let format = FORMATETC {
            cfFormat: CF_HDROP.0,
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
            ..Default::default()
        };
        let memory = jobs::memory(&jobs::list_of(paths))?;
        let medium = STGMEDIUM {
            tymed: TYMED_HGLOBAL.0 as u32,
            u: STGMEDIUM_0 { hGlobal: memory },
            ..Default::default()
        };
        if let Err(e) = data.SetData(&format, &medium, true) {
            let _ = GlobalFree(Some(memory));
            return Err(e);
        }
        Ok(data)
    }
}
pub fn menu(paths: &[String]) -> Result<IContextMenu> {
    handler(paths, &BHID_SFUIObject)
}
// The object behind the empty area of a folder: its drop target or its menu.
pub fn background<T: Interface>(dir: &str, hwnd: HWND) -> Result<T> {
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(dir), None)?;
        let folder: IShellFolder = item.BindToHandler(None, &BHID_SFObject)?;
        folder.CreateViewObject(hwnd)
    }
}

pub fn invoke(menu: &IContextMenu, verb: PCSTR, hwnd: HWND) -> Result<()> {
    let info = CMINVOKECOMMANDINFO {
        cbSize: size_of::<CMINVOKECOMMANDINFO>() as u32,
        hwnd,
        lpVerb: verb,
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe {
        // Most verbs work without loading every shell extension first.
        menu.InvokeCommand(&info).or_else(|_| {
            let popup = CreatePopupMenu()?;
            let result = menu
                .QueryContextMenu(popup, 0, 1, 0x7fff, CMF_NORMAL)
                .ok()
                .and_then(|()| menu.InvokeCommand(&info));
            let _ = DestroyMenu(popup);
            result
        })
    }
}

pub fn operation(hwnd: HWND, flags: FILEOPERATION_FLAGS) -> Result<IFileOperation> {
    unsafe {
        let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_INPROC_SERVER)?;
        op.SetOwnerWindow(hwnd)?;
        op.SetOperationFlags(flags)?;
        Ok(op)
    }
}
