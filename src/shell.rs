// Thin helpers over Windows Shell. Used on demand, never to list a folder.
use windows::{
    Win32::{
        Foundation::HWND,
        System::Com::*,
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

pub fn items(paths: &[String]) -> Result<IShellItemArray> {
    unsafe {
        let mut all = Vec::with_capacity(paths.len());
        for path in paths {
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
