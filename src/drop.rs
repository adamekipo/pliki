// Accepts files dragged onto the list. The Shell object of the pointed folder
// decides between copying and moving. Plain files are then handled by us, so
// that they can be undone, and everything else by the Shell.
use crate::{
    app,
    jobs::{self, Job},
    shell,
};
use std::{
    cell::{Cell, RefCell},
    path::Path,
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::ScreenToClient,
        System::{Com::*, Ole::*, SystemServices::*},
        UI::{Controls::LVM_SCROLL, Shell::*, WindowsAndMessaging::SendMessageW},
    },
    core::{Interface, Ref, Result, implement},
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

fn files(data: &IDataObject) -> Vec<String> {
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
    if !app.list.dragged.borrow().is_empty() {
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
    // This program may delete its files as soon as the drop returns.
    let done = jobs::perform(app.hwnd, job, 0);
    app.finished(done);
    true
}

#[implement(IDropTarget)]
pub struct Target {
    hwnd: HWND,
    helper: Option<IDropTargetHelper>,
    data: RefCell<Option<IDataObject>>,
    folder: RefCell<Option<(String, IDropTarget)>>,
    // Buttons and the effect shown last, both gone when the drop comes.
    last: Cell<(u32, DROPEFFECT)>,
}

impl Target {
    pub fn register(hwnd: HWND) -> Result<()> {
        unsafe {
            let target: IDropTarget = Self {
                hwnd,
                helper: CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER).ok(),
                data: RefCell::default(),
                folder: RefCell::default(),
                last: Cell::default(),
            }
            .into();
            RegisterDragDrop(hwnd, &target)
        }
    }
    fn leave(&self) {
        if let Some((_, target)) = self.folder.take() {
            unsafe {
                let _ = target.DragLeave();
            }
        }
    }
    fn place(&self, keys: MODIFIERKEYS_FLAGS, pt: &POINTL) -> Option<String> {
        let app = app()?;
        let list = &app.list;
        let mut point = POINT { x: pt.x, y: pt.y };
        unsafe {
            let _ = ScreenToClient(self.hwnd, &mut point);
        }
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
        let current = list.path();
        let own = !list.dragged.borrow().is_empty();
        let target = folder.unwrap_or_else(|| current.clone());
        let choice = MODIFIERKEYS_FLAGS(MK_CONTROL.0 | MK_RBUTTON.0);
        if !Path::new(&target).is_absolute()
            || list.dragged.borrow().contains(&target)
            // Moving files to where they already are does nothing.
            || own && target == current && keys.0 & choice.0 == 0
        {
            return None;
        }
        Some(target)
    }
    fn over(&self, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) {
        let place = self.place(keys, pt);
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
        if let Some(app) = app() {
            app.list.point_at(-1);
        }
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
        let target = self.folder.take();
        self.data.take();
        if let Some(app) = app() {
            app.list.point_at(-1);
        }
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
            app.list.changed();
        }
        Ok(())
    }
}
