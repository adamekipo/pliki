// Slow per-file work: thumbnails, own icons of programs and media lengths.
// One thread per logical processor, newest request first, so visible items win.
use crate::{
    icons::{self, Shape},
    places,
    preview::image,
    shell::Com,
};
use std::{
    collections::VecDeque,
    path::Path,
    sync::{Arc, Condvar, Mutex, mpsc::Sender},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        Storage::EnhancedStorage::PKEY_Media_Duration,
        System::{
            Com::StructuredStorage::PropVariantToUInt64,
            Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL},
        },
        UI::{Shell::PropertiesSystem::*, Shell::*, WindowsAndMessaging::PostMessageW},
    },
    core::{HSTRING, Result},
};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Need {
    Thumbnail(i32),
    Icon(i32),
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
impl Picture {
    // An empty picture, and its pixels from the top.
    pub fn blank(width: i32, height: i32) -> Result<(Self, *mut u8)> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let bitmap = unsafe { CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)? };
        let picture = Self {
            bitmap,
            width,
            height,
            alpha: true,
        };
        Ok((picture, bits.cast()))
    }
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
    Shape(Shape),
    Length(u64),
    Nothing,
}

#[derive(Default)]
struct Asked {
    now: VecDeque<Key>,
    // Photos shown without Windows, for its own store of thumbnails.
    later: VecDeque<Key>,
    over: bool,
}
type Queue = Arc<(Mutex<Asked>, Condvar)>;
pub struct Pool(Queue);

impl Pool {
    pub fn new(window: HWND, message: u32, done: Sender<(Key, Found)>) -> Self {
        let queue = Queue::default();
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
        for thread in 0..threads.clamp(2, 16) {
            let (queue, done, window) = (queue.clone(), done.clone(), window.0 as usize);
            std::thread::spawn(move || {
                let _com = Com::new();
                unsafe {
                    // All of them together must not slow down the window.
                    let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
                }
                while let Some((key, shown)) = next(&queue, thread == 0) {
                    if shown {
                        let _ = stored(&key, SIIGBF_RESIZETOFIT);
                        continue;
                    }
                    let (found, own) = find(&key);
                    if own {
                        queue.0.lock().unwrap().later.push_back(key.clone());
                        queue.1.notify_all();
                    }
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
        self.0.0.lock().unwrap().now.push_back(key);
        // The one that wakes up could be busy with work for later.
        self.0.1.notify_all();
    }
    pub fn forget(&self) {
        let mut asked = self.0.0.lock().unwrap();
        asked.now.clear();
        asked.later.clear();
    }
}
impl Drop for Pool {
    fn drop(&mut self) {
        self.0.0.lock().unwrap().over = true;
        self.0.1.notify_all();
    }
}

// Only one thread works for later, so the others can answer at once.
fn next((lock, signal): &(Mutex<Asked>, Condvar), patient: bool) -> Option<(Key, bool)> {
    let mut asked = lock.lock().unwrap();
    loop {
        if asked.over {
            return None;
        }
        if let Some(key) = asked.now.pop_back() {
            return Some((key, false));
        }
        if patient && let Some(key) = asked.later.pop_front() {
            return Some((key, true));
        }
        asked = signal.wait(asked).unwrap();
    }
}

fn stored((path, _, need): &Key, how: SIIGBF) -> Result<HBITMAP> {
    let &Need::Thumbnail(size) = need else {
        return Err(E_INVALIDARG.into());
    };
    unsafe {
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(path), None)?;
        item.GetImage(SIZE { cx: size, cy: size }, how)
    }
}

fn photo(path: &str) -> bool {
    let end = path.rsplit('.').next().unwrap_or_default();
    ["jpg", "jpeg", "png"]
        .iter()
        .any(|kind| end.eq_ignore_ascii_case(kind))
}

// The answer, and whether Windows still has to store this thumbnail.
fn find(key: &Key) -> (Found, bool) {
    let Need::Thumbnail(size) = key.2 else {
        return (detail(key), false);
    };
    if photo(&key.0) {
        // Windows unpacks a whole photo first. Ours is read small from the start.
        let ready = stored(
            key,
            SIIGBF_RESIZETOFIT | SIIGBF_INCACHEONLY | SIIGBF_THUMBNAILONLY,
        )
        .map(|bitmap| picture(bitmap, true))
        .ok();
        let known = ready.is_some();
        // Its store also answers with a copy made for smaller icons.
        if let Some(picture) = ready.filter(|p| p.width.max(p.height) >= size) {
            return (Found::Picture(picture), false);
        }
        if let Ok((picture, w, h)) = image::small(&key.0, SIZE { cx: size, cy: size }) {
            let larger = w.max(h) > size as u32;
            return (Found::Picture(picture), larger || !known);
        }
    }
    (
        stored(key, SIIGBF_RESIZETOFIT | SIIGBF_THUMBNAILONLY).map_or(Found::Nothing, |bitmap| {
            Found::Picture(picture(bitmap, false))
        }),
        false,
    )
}

fn detail((path, _, need): &Key) -> Found {
    let wide = HSTRING::from(path);
    unsafe {
        match *need {
            Need::Icon(size) => {
                let link = path.to_lowercase().ends_with(".lnk");
                let target = link.then(|| places::target(Path::new(path))).flatten();
                let real = target.as_deref().unwrap_or(path);
                if link && Path::new(real).is_dir() {
                    return Found::Shape(Shape::Folder);
                }
                if let Ok(picture) = image::program(real, size) {
                    return Found::Picture(picture);
                }
                let end = real.rsplit('.').next().unwrap_or_default().to_lowercase();
                icons::known(&end).map_or(Found::Nothing, |(shape, _)| Found::Shape(shape))
            }
            Need::Length => {
                SHGetPropertyStoreFromParsingName::<_, _, IPropertyStore>(&wide, None, GPS_DEFAULT)
                    .and_then(|store| store.GetValue(&PKEY_Media_Duration))
                    .and_then(|value| PropVariantToUInt64(&value))
                    .map_or(Found::Nothing, Found::Length)
            }
            Need::Thumbnail(_) => Found::Nothing,
        }
    }
}

// Windows stores photos with colours that alpha hasn't been applied to yet.
pub fn picture(bitmap: HBITMAP, straight: bool) -> Picture {
    let mut info = BITMAP::default();
    unsafe {
        GetObjectW(
            bitmap.into(),
            size_of::<BITMAP>() as i32,
            Some((&mut info as *mut BITMAP).cast()),
        );
    }
    let mut alpha = false;
    if info.bmBitsPixel == 32 && !info.bmBits.is_null() {
        let bytes = info.bmWidthBytes as usize * info.bmHeight as usize;
        let pixels =
            unsafe { std::slice::from_raw_parts_mut(info.bmBits.cast::<[u8; 4]>(), bytes / 4) };
        // Some handlers leave alpha empty in opaque pictures.
        let first = pixels.first().map_or(0, |p| p[3]);
        alpha = first != 0 && first != 255 || pixels.iter().any(|p| p[3] != first);
        let applied = |p: &[u8; 4]| p[..3].iter().all(|colour| *colour <= p[3]);
        if alpha && (straight || !pixels.iter().all(applied)) {
            for [b, g, r, a] in pixels {
                for colour in [b, g, r] {
                    *colour = ((*colour as u32 * *a as u32 + 127) / 255) as u8;
                }
            }
        }
    }
    Picture {
        bitmap,
        width: info.bmWidth,
        height: info.bmHeight,
        alpha,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::{Foundation::GENERIC_WRITE, Graphics::Imaging::*, System::Com::*};

    // A blue wash, from clear on the left to solid on the right.
    fn png(path: &str, w: u32, h: u32) -> Result<()> {
        let pixels: Vec<u8> = (0..w * h)
            .flat_map(|n| [210, 90, 47, (n % w * 255 / (w - 1)) as u8])
            .collect();
        unsafe {
            let factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let stream = factory.CreateStream()?;
            stream.InitializeFromFilename(&HSTRING::from(path), GENERIC_WRITE.0)?;
            let encoder = factory.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
            encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
            let mut frame = None;
            encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
            let frame = frame.unwrap();
            frame.Initialize(None)?;
            frame.SetSize(w, h)?;
            frame.SetPixelFormat(&mut GUID_WICPixelFormat32bppBGRA.clone())?;
            frame.WritePixels(h, w * 4, &pixels)?;
            frame.Commit()?;
            encoder.Commit()
        }
    }
    fn pixels(picture: &Picture) -> &[[u8; 4]] {
        let mut info = BITMAP::default();
        unsafe {
            GetObjectW(
                picture.bitmap.into(),
                size_of::<BITMAP>() as i32,
                Some((&mut info as *mut BITMAP).cast()),
            );
            let count = (picture.width * picture.height) as usize;
            std::slice::from_raw_parts(info.bmBits.cast(), count)
        }
    }

    #[test]
    fn thumbnails_from_windows() {
        let _com = Com::new();
        let folder = std::env::temp_dir().join(format!("pliki-miniatury-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("Logo.png").display().to_string();
        png(&path, 600, 300).unwrap();
        let ask = |size| (path.clone(), 0, Need::Thumbnail(size));
        // Windows keeps a copy for 96 pixels, then larger icons are shown.
        drop(picture(stored(&ask(96), SIIGBF_RESIZETOFIT).unwrap(), true));
        for size in [96, 144, 200] {
            let (Found::Picture(found), _) = find(&ask(size)) else {
                panic!("no thumbnail for {size}");
            };
            assert_eq!((found.width, found.height), (size, size / 2));
            assert!(found.alpha);
            let wrong = pixels(&found)
                .iter()
                .filter(|p| p[..3].iter().any(|colour| *colour > p[3]))
                .count();
            assert_eq!(wrong, 0, "colours brighter than alpha at {size}");
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
