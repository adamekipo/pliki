use crate::theme;
use std::{cell::RefCell, rc::Rc};
use windows::{
    Win32::{
        Foundation::*,
        Storage::EnhancedStorage::PKEY_Media_Duration,
        System::Com::*,
        UI::{
            Shell::{Common::ITEMIDLIST, *},
            WindowsAndMessaging::*,
        },
    },
    core::{HSTRING, Interface, PWSTR, Ref, Result, implement},
};

pub const NAVIGATED: u32 = WM_APP + 1;
pub const FAILED: u32 = WM_APP + 2;
pub const PC: &str = "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}";

pub fn take_string(value: PWSTR) -> String {
    unsafe {
        let text = String::from_utf16_lossy(value.as_wide());
        CoTaskMemFree(Some(value.0.cast()));
        text
    }
}

// The PIDL passed to the callback is only borrowed for the duration of that call.
struct Location(*mut ITEMIDLIST);
impl Drop for Location {
    fn drop(&mut self) {
        unsafe { ILFree(Some(self.0)) }
    }
}

#[derive(Default)]
pub struct Navigation {
    current: Option<Location>,
    child: Option<Location>,
    pub path: String,
}
impl Navigation {
    pub fn restore(&self, view: &IShellView) -> Result<()> {
        if let Some(child) = &self.child {
            let flags = SVSI_SELECT.0
                | SVSI_DESELECTOTHERS.0
                | SVSI_ENSUREVISIBLE.0
                | SVSI_FOCUSED.0
                | SVSI_SELECTIONMARK.0;
            unsafe {
                view.SelectItem(ILFindLastID(child.0), flags as u32)?;
            }
        }
        Ok(())
    }
}

// The folder view accepts colors but returns E_NOTIMPL for the row height.
pub fn style(view: &IShellView) {
    if let Ok(look) = view.cast::<IVisualProperties>() {
        unsafe {
            let _ = look.SetColor(VPCF_TEXT, theme::INK);
            let _ = look.SetColor(VPCF_SUBTEXT, theme::MUTED);
        }
    }
}

#[implement(IExplorerBrowserEvents)]
struct Events {
    hwnd: HWND,
    nav: Rc<RefCell<Navigation>>,
}

impl IExplorerBrowserEvents_Impl for Events_Impl {
    fn OnNavigationPending(&self, _: *const ITEMIDLIST) -> Result<()> {
        Ok(())
    }
    fn OnViewCreated(&self, _: Ref<IShellView>) -> Result<()> {
        Ok(())
    }
    fn OnNavigationFailed(&self, _: *const ITEMIDLIST) -> Result<()> {
        unsafe { PostMessageW(Some(self.hwnd), FAILED, WPARAM(0), LPARAM(0)) }
    }
    fn OnNavigationComplete(&self, id: *const ITEMIDLIST) -> Result<()> {
        unsafe {
            let path = SHGetNameFromIDList(id, SIGDN_FILESYSPATH)
                .or_else(|_| SHGetNameFromIDList(id, SIGDN_NORMALDISPLAY))
                .map(take_string)
                .unwrap_or_default();
            let copy = ILClone(id);
            let mut nav = self.nav.borrow_mut();
            nav.path = path;
            nav.child = nav
                .current
                .take()
                .filter(|old| ILIsParent(id, old.0, true).as_bool());
            nav.current = (!copy.is_null()).then(|| Location(copy));
            PostMessageW(Some(self.hwnd), NAVIGATED, WPARAM(0), LPARAM(0))
        }
    }
}

pub struct Browser {
    pub inner: IExplorerBrowser,
    pub nav: Rc<RefCell<Navigation>>,
    cookie: u32,
}
impl Browser {
    pub fn new(hwnd: HWND, rect: RECT) -> Result<Self> {
        unsafe {
            let inner: IExplorerBrowser =
                CoCreateInstance(&ExplorerBrowser, None, CLSCTX_INPROC_SERVER)?;
            inner.SetOptions(EBO_NOBORDER | EBO_NOPERSISTVIEWSTATE)?;
            let settings = FOLDERSETTINGS {
                ViewMode: FVM_DETAILS.0 as u32,
                fFlags: (FWF_FULLROWSELECT | FWF_AUTOARRANGE).0 as u32,
            };
            inner.Initialize(hwnd, &rect, Some(&settings))?;
            let nav = Rc::default();
            let events: IExplorerBrowserEvents = Events {
                hwnd,
                nav: Rc::clone(&nav),
            }
            .into();
            let cookie = inner.Advise(&events)?;
            Ok(Self { inner, nav, cookie })
        }
    }
    pub fn open(&self, path: &str) -> Result<()> {
        unsafe {
            let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path), None)?;
            self.inner.BrowseToObject(&item, SBSP_SAMEBROWSER)
        }
    }
    pub fn travel(&self, direction: u32) -> Result<()> {
        unsafe {
            self.inner
                .BrowseToIDList(std::ptr::null(), direction | SBSP_SAMEBROWSER)
        }
    }
    pub fn view(&self) -> Result<IShellView> {
        unsafe { self.inner.GetCurrentView() }
    }
    pub fn folder(&self) -> Result<IFolderView2> {
        unsafe { self.inner.GetCurrentView() }
    }
    // Let the Shell read metadata for the visible rows. Never scan the folder
    // ourselves or open media files on the UI thread.
    pub fn show_duration(&self) -> Result<()> {
        if !std::path::Path::new(&self.nav.borrow().path).is_absolute() {
            return Ok(());
        }
        unsafe {
            let manager: IColumnManager = self.inner.GetCurrentView()?;
            let n = manager.GetColumnCount(CM_ENUM_VISIBLE)?;
            if n == 0 {
                return Ok(());
            }
            let mut keys = vec![PROPERTYKEY::default(); n as usize];
            manager.GetColumns(CM_ENUM_VISIBLE, &mut keys)?;
            if !keys.contains(&PKEY_Media_Duration) {
                keys.push(PKEY_Media_Duration);
                manager.SetColumns(&keys)?;
            }
        }
        Ok(())
    }
    pub fn set_size(&self, size: i32) -> Result<()> {
        let mode = if size == 0 { FVM_DETAILS } else { FVM_ICON };
        unsafe {
            self.folder()?
                .SetViewModeAndIconSize(mode, if size == 0 { 16 } else { size })
        }
    }
}
impl Drop for Browser {
    fn drop(&mut self) {
        unsafe {
            let _ = self.inner.Unadvise(self.cookie);
            let _ = self.inner.Destroy();
        }
    }
}
