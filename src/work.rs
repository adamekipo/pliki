// Slow per-file work: thumbnails, own icons of programs and media lengths.
// One thread per physical core, newest request first, so visible items win.
use crate::shell::Com;
use std::{
    collections::VecDeque,
    sync::{Arc, Condvar, Mutex, mpsc::Sender},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        Storage::{EnhancedStorage::PKEY_Media_Duration, FileSystem::FILE_FLAGS_AND_ATTRIBUTES},
        System::Com::StructuredStorage::PropVariantToUInt64,
        UI::{Shell::PropertiesSystem::*, Shell::*, WindowsAndMessaging::PostMessageW},
    },
    core::HSTRING,
};

const THREADS: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Need {
    Thumbnail(i32),
    Icon,
    Length,
}
// The time of the last change makes an edited file a different key.
pub type Key = (String, u64, Need);

pub struct Picture {
    pub bitmap: HBITMAP,
    pub width: i32,
    pub height: i32,
    pub alpha: bool,
}
impl Drop for Picture {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(self.bitmap.into());
        }
    }
}
// A bitmap has no thread affinity while it is not selected into a DC.
unsafe impl Send for Picture {}

pub enum Found {
    Picture(Picture),
    Icon(i32),
    Length(u64),
    Nothing,
}

type Queue = Arc<(Mutex<(VecDeque<Key>, bool)>, Condvar)>;
pub struct Pool(Queue);

impl Pool {
    pub fn new(window: HWND, message: u32, done: Sender<(Key, Found)>) -> Self {
        let queue = Queue::default();
        for _ in 0..THREADS {
            let (queue, done, window) = (queue.clone(), done.clone(), window.0 as usize);
            std::thread::spawn(move || {
                let _com = Com::new();
                while let Some(key) = next(&queue) {
                    let found = find(&key);
                    if done.send((key, found)).is_err() {
                        break;
                    }
                    unsafe {
                        let window = Some(HWND(window as *mut _));
                        let _ = PostMessageW(window, message, WPARAM(0), LPARAM(0));
                    }
                }
            });
        }
        Self(queue)
    }
    pub fn ask(&self, key: Key) {
        self.0.0.lock().unwrap().0.push_back(key);
        self.0.1.notify_one();
    }
    pub fn forget(&self) {
        self.0.0.lock().unwrap().0.clear();
    }
}
impl Drop for Pool {
    fn drop(&mut self) {
        self.0.0.lock().unwrap().1 = true;
        self.0.1.notify_all();
    }
}

fn next((lock, signal): &(Mutex<(VecDeque<Key>, bool)>, Condvar)) -> Option<Key> {
    let mut queue = lock.lock().unwrap();
    loop {
        if queue.1 {
            return None;
        }
        if let Some(key) = queue.0.pop_back() {
            return Some(key);
        }
        queue = signal.wait(queue).unwrap();
    }
}

fn find((path, _, need): &Key) -> Found {
    let wide = HSTRING::from(path);
    unsafe {
        match *need {
            Need::Icon => {
                let mut info = SHFILEINFOW::default();
                let ok = SHGetFileInfoW(
                    &wide,
                    FILE_FLAGS_AND_ATTRIBUTES(0),
                    Some(&mut info),
                    size_of::<SHFILEINFOW>() as u32,
                    SHGFI_SYSICONINDEX | SHGFI_SMALLICON,
                );
                if ok == 0 {
                    Found::Nothing
                } else {
                    crate::list::load_icon(info.iIcon);
                    Found::Icon(info.iIcon)
                }
            }
            Need::Length => {
                SHGetPropertyStoreFromParsingName::<_, _, IPropertyStore>(&wide, None, GPS_DEFAULT)
                    .and_then(|store| store.GetValue(&PKEY_Media_Duration))
                    .and_then(|value| PropVariantToUInt64(&value))
                    .map_or(Found::Nothing, Found::Length)
            }
            Need::Thumbnail(size) => {
                SHCreateItemFromParsingName::<_, _, IShellItemImageFactory>(&wide, None)
                    .and_then(|item| item.GetImage(SIZE { cx: size, cy: size }, SIIGBF_RESIZETOFIT))
                    .map_or(Found::Nothing, |bitmap| Found::Picture(picture(bitmap)))
            }
        }
    }
}

pub fn picture(bitmap: HBITMAP) -> Picture {
    let mut info = BITMAP::default();
    unsafe {
        GetObjectW(
            bitmap.into(),
            size_of::<BITMAP>() as i32,
            Some((&mut info as *mut BITMAP).cast()),
        );
    }
    // Some handlers leave alpha empty in opaque pictures.
    let alpha = info.bmBitsPixel == 32 && !info.bmBits.is_null() && {
        let bytes = info.bmWidthBytes as usize * info.bmHeight as usize;
        let pixels = unsafe { std::slice::from_raw_parts(info.bmBits.cast::<u32>(), bytes / 4) };
        let first = pixels.first().map_or(0, |p| p >> 24);
        first != 0 && first != 255 || pixels.iter().any(|p| p >> 24 != first)
    };
    Picture {
        bitmap,
        width: info.bmWidth,
        height: info.bmHeight,
        alpha,
    }
}
