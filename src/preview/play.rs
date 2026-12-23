// Plays a film or a sound on its own thread, so that a slow file cannot stop
// the window. The two sides only share a few numbers.
use crate::shell::Com;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicI64, Ordering::*},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        Media::MediaFoundation::*,
        System::{
            Com::StructuredStorage::{PROPVARIANT, PropVariantToUInt64},
            LibraryLoader::*,
        },
        UI::WindowsAndMessaging::*,
    },
    core::{BOOL, HRESULT, HSTRING, Interface, PCWSTR, Result, implement, s, w},
};

#[derive(Default)]
pub struct State {
    stop: AtomicBool,
    pub paused: AtomicBool,
    pub repaint: AtomicBool,
    // Where to go, in units of 100 ns, or -1.
    seek: AtomicI64,
    pub position: AtomicI64,
    pub length: AtomicI64,
    pub film: AtomicBool,
    pub ended: AtomicBool,
    pub failed: AtomicBool,
}

pub struct Player {
    pub state: Arc<State>,
    thread: Option<JoinHandle<()>>,
}
impl Player {
    // The earlier players use the same screen, so they have to end first.
    pub fn new(path: &str, screen: HWND, earlier: Vec<JoinHandle<()>>) -> Self {
        let state = Arc::new(State::default());
        state.seek.store(-1, Relaxed);
        let (shared, path, screen) = (state.clone(), path.to_string(), screen.0 as usize);
        let thread = std::thread::spawn(move || {
            for player in earlier {
                let _ = player.join();
            }
            // Holding an arrow key passes many films in a moment.
            if shared.stop.load(Relaxed) {
                return;
            }
            let _com = Com::new();
            if run(&path, HWND(screen as *mut _), &shared).is_err() {
                shared.failed.store(true, Relaxed);
            }
        });
        Self {
            state,
            thread: Some(thread),
        }
    }
    pub fn toggle(&self) {
        if self.state.ended.swap(false, Relaxed) {
            self.state.paused.store(false, Relaxed);
            self.seek(0.);
        } else {
            self.state.paused.fetch_xor(true, Relaxed);
        }
    }
    // A part of the whole length, from 0 to 1.
    pub fn seek(&self, part: f64) {
        let length = self.state.length.load(Relaxed) as f64;
        let place = (length * part.clamp(0., 1.)) as i64;
        self.state.position.store(place, Relaxed);
        self.state.ended.store(false, Relaxed);
        self.state.seek.store(place, Relaxed);
    }
    // Windows needs a third of a second to let a film go, so nobody waits here.
    pub fn stop(mut self) -> Option<JoinHandle<()>> {
        self.state.stop.store(true, Relaxed);
        self.thread.take()
    }
}
// Waits a moment for the files to be free, which matters before deleting them.
pub fn wait(players: Vec<JoinHandle<()>>) {
    let start = Instant::now();
    while players.iter().any(|player| !player.is_finished())
        && start.elapsed() < Duration::from_millis(600)
    {
        std::thread::sleep(Duration::from_millis(2));
    }
}
impl Drop for Player {
    fn drop(&mut self) {
        self.state.stop.store(true, Relaxed);
    }
}

#[implement(IMFPMediaPlayerCallback)]
struct Events(Arc<State>);
impl IMFPMediaPlayerCallback_Impl for Events_Impl {
    fn OnMediaPlayerEvent(&self, event: *const MFP_EVENT_HEADER) {
        let event = unsafe { &*event };
        if event.hrEvent.is_err() {
            self.0.failed.store(true, Relaxed);
        }
        if event.eEventType == MFP_EVENT_TYPE_PLAYBACK_ENDED {
            self.0.ended.store(true, Relaxed);
        }
    }
}

type Create = unsafe extern "system" fn(
    PCWSTR,
    BOOL,
    i32,
    *mut std::ffi::c_void,
    HWND,
    *mut Option<IMFPMediaPlayer>,
) -> HRESULT;

fn run(path: &str, screen: HWND, state: &Arc<State>) -> Result<()> {
    unsafe {
        // Loaded only here: starting the program must not pay for it.
        let library = LoadLibraryExW(w!("mfplay.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
        let create = GetProcAddress(library, s!("MFPCreateMediaPlayer"));
        let create = create.ok_or_else(windows::core::Error::from_thread)?;
        let create = std::mem::transmute::<unsafe extern "system" fn() -> isize, Create>(create);
        let events: IMFPMediaPlayerCallback = Events(state.clone()).into();
        let mut player = None;
        let path = HSTRING::from(path);
        let place = PCWSTR(path.as_ptr());
        create(place, true.into(), 0, events.as_raw(), screen, &mut player).ok()?;
        let Some(player) = player else {
            return Ok(());
        };
        let unit = MFP_POSITIONTYPE_100NS;
        let number =
            |value: Result<PROPVARIANT>| value.and_then(|value| PropVariantToUInt64(&value)).ok();
        let mut paused = false;
        while !state.stop.load(Relaxed) && !state.failed.load(Relaxed) {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&msg);
            }
            let ready = player
                .GetState()
                .is_ok_and(|s| s != MFP_MEDIAPLAYER_STATE_EMPTY);
            if ready {
                if state.length.load(Relaxed) == 0
                    && let Some(length) = number(player.GetDuration(&unit))
                {
                    state.length.store(length as i64, Relaxed);
                    let mut size = SIZE::default();
                    let film = player.GetNativeVideoSize(Some(&mut size), None).is_ok();
                    let _ = player.SetBorderColor(crate::theme::FROST);
                    state.film.store(film && size.cx > 0, Relaxed);
                }
                let seek = state.seek.swap(-1, Relaxed);
                if seek >= 0 {
                    let _ = player.SetPosition(&unit, &PROPVARIANT::from(seek));
                    if !state.paused.load(Relaxed) {
                        let _ = player.Play();
                        paused = false;
                    }
                } else if !state.ended.load(Relaxed)
                    && let Some(position) = number(player.GetPosition(&unit))
                {
                    state.position.store(position as i64, Relaxed);
                }
                let wanted = state.paused.load(Relaxed);
                if wanted != paused {
                    let _ = if wanted {
                        player.Pause()
                    } else {
                        player.Play()
                    };
                    paused = wanted;
                }
                if state.repaint.swap(false, Relaxed) {
                    let _ = player.UpdateVideo();
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        player.Shutdown()
    }
}
