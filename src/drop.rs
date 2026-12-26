// Accepts files dragged onto the list, the tabs and the tree. The Shell object of the pointed folder
// decides between copying and moving. Plain files are then handled by us, so
// that they can be undone, and everything else by the Shell.
use crate::{
    App, app,
    jobs::{self, Job},
    shell,
};
use std::{
    cell::{Cell, RefCell},
    path::Path,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::ScreenToClient,
        System::{
            Com::*, DataExchange::RegisterClipboardFormatW, Memory::*, Ole::*, SystemServices::*,
        },
        UI::{Controls::LVM_SCROLL, Shell::*, WindowsAndMessaging::*},
    },
    core::{Interface, Ref, Result, implement, w},
};

// A program that waits to be told when its files were taken.
pub struct Transfer {
    pub ticket: usize,
    source: IDataObjectAsyncCapability,
    effect: DROPEFFECT,
}
impl Transfer {
    pub fn end(self, result: &Result<()>) {
        let code = result.as_ref().map_or_else(|e| e.code(), |()| S_OK);
        unsafe {
            let _ = self.source.EndOperation(code, None, self.effect.0);
        }
    }
}

pub fn files(data: &IDataObject) -> Vec<String> {
    let format = FORMATETC {
        cfFormat: CF_HDROP.0,
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
        ..Default::default()
    };
    unsafe {
        let Ok(mut medium) = data.GetData(&format) else {
            return Vec::new();
        };
        let paths = jobs::dropped(HDROP(medium.u.hGlobal.0));
        ReleaseStgMedium(&mut medium);
        paths
    }
}

// False leaves the drop to the Shell.
pub fn take(data: &IDataObject, dir: &str, effect: DROPEFFECT) -> bool {
    let Some(app) = app() else {
        return false;
    };
    let moving = effect == DROPEFFECT_MOVE;
    if !moving && effect != DROPEFFECT_COPY {
        return false;
    }
    let mut paths = files(data);
    if paths.is_empty() {
        return false;
    }
    let dir = dir.to_string();
    if moving {
        paths = jobs::outside(paths, &dir);
        if paths.is_empty() {
            return true;
        }
    }
    let job = if moving {
        Job::Move { paths, dir }
    } else {
        Job::Copy { paths, dir }
    };
    if !app.dragged().is_empty() || marked(data) {
        app.jobs.start(app.hwnd, job, 0);
        return true;
    }
    let source = data.cast::<IDataObjectAsyncCapability>().ok();
    let source = source.filter(|s| unsafe { s.GetAsyncMode() }.is_ok_and(|on| on.as_bool()));
    if let Some(source) = source
        && unsafe { source.StartOperation(None) }.is_ok()
    {
        // Counted from the top, away from the clipboard numbers.
        thread_local!(static LAST: Cell<usize> = const { Cell::new(usize::MAX) });
        let ticket = LAST.replace(LAST.get() - 1);
        app.transfers.borrow_mut().push(Transfer {
            ticket,
            source,
            // The files are already gone, so the source deletes nothing.
            effect: if moving { DROPEFFECT_NONE } else { effect },
        });
        app.jobs.start(app.hwnd, job, ticket);
        return true;
    }
    // This program may delete its files as soon as the drop returns, so wait
    // here. Our own copying needs its own thread to stay fast.
    app.jobs.start(app.hwnd, job, 0);
    let mut msg = MSG::default();
    while app.jobs.busy() {
        if unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 <= 0 {
            unsafe { PostQuitMessage(0) };
            break;
        }
        crate::dispatch(&msg);
    }
    true
}

// Our windows never delete dragged files themselves, so the one that takes them
// does not have to keep the other waiting.
fn own_mark() -> FORMATETC {
    FORMATETC {
        cfFormat: unsafe { RegisterClipboardFormatW(w!("Pliki.Dragged")) } as u16,
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
        ..Default::default()
    }
}
pub fn mark(data: &IDataObject) {
    unsafe {
        let Ok(memory) = GlobalAlloc(GHND, 4) else {
            return;
        };
        let medium = STGMEDIUM {
            tymed: TYMED_HGLOBAL.0 as u32,
            u: STGMEDIUM_0 { hGlobal: memory },
            ..Default::default()
        };
        if data.SetData(&own_mark(), &medium, true).is_err() {
            let _ = GlobalFree(Some(memory));
        }
    }
}
fn marked(data: &IDataObject) -> bool {
    unsafe { data.QueryGetData(&own_mark()) == S_OK }
}

// Files cannot go where they already are, nor a folder into itself.
fn pointless(paths: &[String], target: &str, copying: bool) -> bool {
    let into_itself = |path: &String| Path::new(target).starts_with(path);
    paths.iter().any(into_itself)
        || !copying && !paths.is_empty() && jobs::all_inside(paths, target)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Zone {
    List,
    Tabs,
    Tree,
    Shelf,
}
// Holding files over a tab this long shows its folder.
const PAUSE: Duration = Duration::from_millis(600);

#[implement(IDropTarget)]
pub struct Target {
    hwnd: HWND,
    zone: Zone,
    // The tab under the files and since when.
    shelf: Cell<bool>,
    tab: Cell<Option<(usize, Instant)>>,
    helper: Option<IDropTargetHelper>,
    data: RefCell<Option<IDataObject>>,
    folder: RefCell<Option<(String, IDropTarget)>>,
    // Buttons and the effect shown last, both gone when the drop comes.
    last: Cell<(u32, DROPEFFECT)>,
}

impl Target {
    pub fn register(hwnd: HWND, zone: Zone) -> Result<()> {
        unsafe { RegisterDragDrop(hwnd, &Self::make(hwnd, zone)) }
    }
    pub fn make(hwnd: HWND, zone: Zone) -> IDropTarget {
        unsafe {
            Self {
                hwnd,
                zone,
                shelf: Cell::default(),
                tab: Cell::default(),
                helper: CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER).ok(),
                data: RefCell::default(),
                folder: RefCell::default(),
                last: Cell::default(),
            }
            .into()
        }
    }
    fn leave(&self) {
        if let Some((_, target)) = self.folder.take() {
            unsafe {
                let _ = target.DragLeave();
            }
        }
    }
    // Takes away the marks left by dragging.
    fn unmark(&self) {
        self.tab.set(None);
        if let Some(app) = app() {
            match self.zone {
                Zone::List => {
                    if let Some(list) = app.list_of(self.hwnd) {
                        list.point_at(-1);
                    }
                }
                Zone::Tabs => drop(app.tab_under(None)),
                Zone::Shelf => {}
                Zone::Tree => drop(app.sidebar.drag_over(None)),
            }
        }
    }
    fn place(&self, keys: MODIFIERKEYS_FLAGS, pt: &POINTL) -> Option<String> {
        if self.zone == Zone::Shelf {
            return Some(crate::toolbox::SHELF.into());
        }
        let app = app()?;
        let mut point = POINT { x: pt.x, y: pt.y };
        unsafe {
            let _ = ScreenToClient(self.hwnd, &mut point);
        }
        let target = match self.zone {
            Zone::List => self.over_list(&app, point)?,
            Zone::Tabs => self.over_tabs(&app, point)?,
            Zone::Shelf => unreachable!(),
            Zone::Tree => app.sidebar.drag_over(Some(point))?,
        };
        // The menu of the right button can make a copy in the same folder.
        let copying = keys.0 & (MK_CONTROL.0 | MK_RBUTTON.0) != 0;
        if target == crate::toolbox::SHELF {
            return Some(target);
        }
        let fine = Path::new(&target).is_absolute() && !pointless(&app.dragged(), &target, copying);
        fine.then_some(target)
    }
    fn over_tabs(&self, app: &App, point: POINT) -> Option<String> {
        let Some((index, path)) = app.tab_under(Some(point)) else {
            self.tab.set(None);
            return None;
        };
        match self.tab.get() {
            Some((old, since)) if old == index => {
                if since.elapsed() >= PAUSE {
                    app.show_tab(index);
                }
            }
            _ => self.tab.set(Some((index, Instant::now()))),
        }
        Some(path)
    }
    fn over_list(&self, app: &App, point: POINT) -> Option<String> {
        let list = app.list_of(self.hwnd)?;
        let area = crate::client(self.hwnd);
        let step = area.bottom / 8;
        if point.y > area.bottom - 28 || point.y < 52 {
            let step = if point.y < 52 { -step } else { step };
            unsafe {
                let step = Some(LPARAM(step as isize));
                SendMessageW(self.hwnd, LVM_SCROLL, Some(WPARAM(0)), step);
            }
        }
        let index = list.hit(point);
        let folder = list.folder_at(index);
        list.point_at(if folder.is_some() { index } else { -1 });
        Some(folder.unwrap_or_else(|| list.path()))
    }
    fn over(&self, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) {
        let place = self.place(keys, pt);
        self.shelf
            .set(place.as_deref() == Some(crate::toolbox::SHELF));
        if self.shelf.get() {
            self.leave();
            unsafe {
                *effect &= DROPEFFECT_COPY;
            }
            return;
        }
        unsafe {
            let allowed = *effect;
            *effect = DROPEFFECT_NONE;
            let Some(place) = place else {
                self.leave();
                return;
            };
            let same = self
                .folder
                .borrow()
                .as_ref()
                .is_some_and(|(p, _)| *p == place);
            let mut result = allowed;
            if same {
                let target = self.folder.borrow().as_ref().unwrap().1.clone();
                if target.DragOver(keys, *pt, &mut result).is_ok() {
                    *effect = result;
                }
                return;
            }
            self.leave();
            let data = self.data.borrow().clone();
            if let Ok(target) = shell::background::<IDropTarget>(&place, self.hwnd)
                && target
                    .DragEnter(data.as_ref(), keys, *pt, &mut result)
                    .is_ok()
            {
                *effect = result;
                *self.folder.borrow_mut() = Some((place, target));
            }
        }
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        keys: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        *self.data.borrow_mut() = data.cloned();
        self.over(keys, pt, effect);
        self.last.set((keys.0, unsafe { *effect }));
        if let Some(helper) = &self.helper {
            let point = POINT { x: pt.x, y: pt.y };
            unsafe {
                let _ = helper.DragEnter(self.hwnd, data.as_ref(), &point, *effect);
            }
        }
        Ok(())
    }
    fn DragOver(
        &self,
        keys: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        self.over(keys, pt, effect);
        self.last.set((keys.0, unsafe { *effect }));
        if let Some(helper) = &self.helper {
            let point = POINT { x: pt.x, y: pt.y };
            unsafe {
                let _ = helper.DragOver(&point, *effect);
            }
        }
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        self.leave();
        self.data.take();
        if let Some(helper) = &self.helper {
            unsafe {
                let _ = helper.DragLeave();
            }
        }
        self.unmark();
        Ok(())
    }
    fn Drop(
        &self,
        data: Ref<IDataObject>,
        keys: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let allowed = unsafe { *effect };
        // The buttons are already up, so keep the folder chosen while dragging.
        if let Some(helper) = &self.helper {
            let point = POINT { x: pt.x, y: pt.y };
            unsafe {
                let _ = helper.Drop(data.as_ref(), &point, allowed);
            }
        }
        unsafe {
            *effect = DROPEFFECT_NONE;
        }
        if self.shelf.replace(false) {
            self.data.take();
            self.unmark();
            if let Some(data) = data.as_ref() {
                let paths = files(data);
                if !paths.is_empty() && allowed.contains(DROPEFFECT_COPY) {
                    crate::toolbox::launch(crate::toolbox::SHELF, "", &paths);
                    unsafe {
                        *effect = DROPEFFECT_COPY;
                    }
                }
            }
            return Ok(());
        }
        let target = self.folder.take();
        self.data.take();
        self.unmark();
        let (buttons, chosen) = self.last.get();
        if let Some((place, target)) = target {
            if buttons & MK_RBUTTON.0 == 0
                && let Some(data) = data.as_ref()
                && take(data, &place, chosen)
            {
                unsafe {
                    let _ = target.DragLeave();
                    if chosen == DROPEFFECT_COPY {
                        *effect = chosen;
                    }
                }
                return Ok(());
            }
            unsafe {
                *effect = allowed;
                target.Drop(data.as_ref(), keys, *pt, effect)?;
            }
        }
        if let Some(app) = app() {
            for list in app.lists() {
                list.changed();
            }
        }
        Ok(())
    }
}

#[test]
fn files_stay_out_of_themselves() {
    let paths = [r"C:\a\x", r"C:\a\y"].map(String::from);
    assert!(pointless(&paths, r"C:\a\x", true));
    assert!(pointless(&paths, r"C:\a\x\deep", true));
    assert!(!pointless(&paths, r"C:\a\xy", false));
    assert!(pointless(&paths, r"C:\a", false));
    assert!(!pointless(&paths, r"C:\a", true));
    // Another program: nothing is known yet.
    assert!(!pointless(&[], r"C:\a", false));
}
