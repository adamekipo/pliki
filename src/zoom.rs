// The size of icons: Ctrl with the wheel and the shortcuts known from Windows.
use crate::{App, RECENT, list::List, looks};
use std::{cell::Cell, rc::Rc};
use windows::Win32::{UI::Input::KeyboardAndMouse::*, UI::WindowsAndMessaging::*};

// Zero stands for the details.
const STEPS: [i32; 9] = [0, 32, 48, 64, 96, 128, 160, 192, 256];
const CONTROL: usize = 8;

thread_local! {
    // A touchpad sends small parts of a step.
    static TURNED: Cell<i32> = const { Cell::new(0) };
    // What the button for icons brings back.
    static TILES: Cell<i32> = const { Cell::new(96) };
}

pub fn known(size: i32) -> bool {
    STEPS.contains(&size)
}
pub fn tiles() -> i32 {
    TILES.get()
}

fn next(size: i32, steps: i32) -> i32 {
    let now = STEPS.partition_point(|step| *step < size) as i32;
    STEPS[(now + steps).clamp(0, STEPS.len() as i32 - 1) as usize]
}

impl App {
    pub fn zoom_list(&self, list: &Rc<List>, size: i32) {
        // The page of recent places has one look.
        if list.path() == RECENT || list.editing() || list.zoom() == size {
            return;
        }
        list.set_zoom(size);
        looks::set_zoom(&list.path(), size);
        if size > 0 {
            TILES.set(size);
        }
        self.repaint_views();
    }
    // Whether the turn of the wheel was used up.
    pub fn zoom_wheel(&self, msg: &MSG) -> bool {
        if msg.message != WM_MOUSEWHEEL || msg.wParam.0 & CONTROL == 0 {
            return false;
        }
        let Some(list) = self.list_of(msg.hwnd) else {
            return false;
        };
        let one = WHEEL_DELTA as i32;
        let all = TURNED.get() + (msg.wParam.0 >> 16) as i16 as i32;
        TURNED.set(all % one);
        if all / one != 0 {
            self.zoom_list(&list, next(list.zoom(), all / one));
        }
        true
    }
    // Ctrl+Shift with a digit, as in Windows Explorer.
    pub fn zoom_key(&self, key: VIRTUAL_KEY) -> Option<bool> {
        let size = match key {
            VK_1 => 256,
            VK_2 => 96,
            VK_3 => 48,
            VK_4 => 32,
            VK_6 => 0,
            _ => return None,
        };
        self.zoom_list(&self.list(), size);
        Some(true)
    }
}

#[test]
fn steps_stop_at_both_ends() {
    assert_eq!((next(0, 1), next(0, -1), next(256, 1)), (32, 0, 256));
    assert_eq!((next(96, 1), next(96, -1), next(96, 9)), (128, 64, 256));
}
