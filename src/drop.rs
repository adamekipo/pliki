// Accepts files dragged onto the list. The Shell object of the pointed folder
// decides between copying and moving and does the work.
use crate::{app, shell};
use std::{cell::RefCell, path::Path};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::ScreenToClient,
        System::{Com::*, Ole::*, SystemServices::*},
        UI::{Controls::LVM_SCROLL, Shell::*, WindowsAndMessaging::SendMessageW},
    },
    core::{Ref, Result, implement},
};

#[implement(IDropTarget)]
pub struct Target {
    hwnd: HWND,
    helper: Option<IDropTargetHelper>,
    data: RefCell<Option<IDataObject>>,
    folder: RefCell<Option<(String, IDropTarget)>>,
}

impl Target {
    pub fn register(hwnd: HWND) -> Result<()> {
        unsafe {
            let target: IDropTarget = Self {
                hwnd,
                helper: CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER).ok(),
                data: RefCell::default(),
                folder: RefCell::default(),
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
        if let Some((_, target)) = target {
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
