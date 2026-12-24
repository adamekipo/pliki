// The graphics card falls asleep after a tenth of a second without drawing and
// needs a third of a second to wake up. Everything drawn in that time waits.
// While somebody uses the window, one pixel drawn now and then keeps it awake.
use std::cell::Cell;
use windows::Win32::{
    Foundation::HWND,
    Graphics::Gdi::*,
    System::{
        Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS},
        SystemInformation::GetTickCount64,
    },
    UI::WindowsAndMessaging::*,
};

pub const TIMER: usize = 0xa3a;
// The card falls asleep after 50 ms, and a timer of 40 ms is late now and then.
const PAUSE: u32 = 15;
const AFTER_USE: u64 = 30_000;

thread_local! {
    static UNTIL: Cell<u64> = const { Cell::new(0) };
}

pub fn input(message: u32) -> bool {
    matches!(
        message,
        WM_KEYFIRST..=WM_KEYLAST | WM_MOUSEFIRST..=WM_MOUSELAST | WM_NCMOUSEMOVE..=WM_NCMBUTTONDBLCLK
    )
}
// Somebody uses the window now.
pub fn poke(hwnd: HWND) {
    let now = unsafe { GetTickCount64() };
    if UNTIL.replace(now + AFTER_USE) <= now {
        tick(hwnd);
        unsafe {
            SetTimer(Some(hwnd), TIMER, PAUSE, None);
        }
    }
}
pub fn tick(hwnd: HWND) {
    if unsafe { GetTickCount64() } < UNTIL.get() && !on_battery() {
        touch(hwnd);
        return;
    }
    UNTIL.set(0);
    unsafe {
        let _ = KillTimer(Some(hwnd), TIMER);
    }
}
fn on_battery() -> bool {
    let mut power = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut power) }.is_ok() && power.ACLineStatus == 0
}
// Copies the corner pixel onto itself. Only the thread of the window may do
// it: from another one the window now and then lost its own painting.
fn touch(window: HWND) {
    unsafe {
        let screen = GetDC(Some(window));
        if screen.is_invalid() {
            return;
        }
        let dc = CreateCompatibleDC(Some(screen));
        let pixel = CreateCompatibleBitmap(screen, 1, 1);
        let old = SelectObject(dc, pixel.into());
        let _ = BitBlt(dc, 0, 0, 1, 1, Some(screen), 0, 0, SRCCOPY);
        let _ = BitBlt(screen, 0, 0, 1, 1, Some(dc), 0, 0, SRCCOPY);
        SelectObject(dc, old);
        let _ = DeleteObject(pixel.into());
        let _ = DeleteDC(dc);
        ReleaseDC(Some(window), screen);
        let _ = GdiFlush();
    }
}
