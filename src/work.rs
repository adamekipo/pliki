// Slow per-file work: thumbnails, own icons of programs and media lengths.
// One thread per logical processor, newest request first, so visible items win.
use crate::{
    icons::{self, Shape},
    places,
    preview::{image, svg},
    shell::Com,
};
use std::{
    collections::VecDeque,
    path::Path,
    sync::{Condvar, Mutex, mpsc::Sender},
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
    Metadata,
}
// The time of the last change makes an edited file a different key.
pub type Key = (String, u64, Need);

pub struct Picture {
    pub info: String,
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
            info: String::new(),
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
    Metadata(String),
    Nothing,
}

// A single bounded worker count for all panels. Cancelling one panel never drops
// requests belonging to a neighbour.
#[derive(Clone)]
struct Destination {
    window: usize,
    message: u32,
    done: Sender<(Key, Found)>,
}
type Request = (Key, Destination);
#[derive(Default)]
struct Asked {
    now: VecDeque<Request>,
    later: VecDeque<Request>,
}
type Queue = (Mutex<Asked>, Condvar);
static QUEUE: std::sync::LazyLock<Queue> = std::sync::LazyLock::new(Default::default);
static START: std::sync::Once = std::sync::Once::new();
pub struct Pool(Destination);

fn worker(background: bool) {
    let _com = Com::new();
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
    loop {
        let ((key, dest), later) = {
            let mut jobs = QUEUE.0.lock().unwrap();
            loop {
                if let Some(job) = jobs.now.pop_back() {
                    break (job, false);
                }
                if background && let Some(job) = jobs.later.pop_front() {
                    break (job, true);
                }
                jobs = QUEUE.1.wait(jobs).unwrap();
            }
        };
        if later {
            let _ = stored(&key, SIIGBF_RESIZETOFIT);
            continue;
        }
        let (found, own) = find(&key);
        if own {
            QUEUE
                .0
                .lock()
                .unwrap()
                .later
                .push_back((key.clone(), dest.clone()));
            QUEUE.1.notify_all();
        }
        if dest.done.send((key, found)).is_ok() {
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(dest.window as *mut _)),
                    dest.message,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }
}
impl Pool {
    pub fn new(window: HWND, message: u32, done: Sender<(Key, Found)>) -> Self {
        Self(Destination {
            window: window.0 as usize,
            message,
            done,
        })
    }
    pub fn ask(&self, key: Key) {
        START.call_once(|| {
            let count = std::thread::available_parallelism().map_or(4, |n| n.get());
            for i in 0..count.clamp(2, 16) {
                std::thread::spawn(move || worker(i == 0));
            }
        });
        QUEUE.0.lock().unwrap().now.push_back((key, self.0.clone()));
        QUEUE.1.notify_one();
    }
    pub fn forget(&self) {
        let mut jobs = QUEUE.0.lock().unwrap();
        jobs.now.retain(|(_, dest)| dest.window != self.0.window);
        jobs.later.retain(|(_, dest)| dest.window != self.0.window);
    }
}
impl Drop for Pool {
    fn drop(&mut self) {
        self.forget();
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

pub(crate) fn metadata(path: &str) -> Result<String> {
    if photo(path)
        && let Ok(size) = imagesize::size(path)
    {
        return Ok(format!("{}×{}", size.width, size.height));
    }
    use windows::Win32::Storage::EnhancedStorage::*;
    unsafe {
        let store = SHGetPropertyStoreFromParsingName::<_, _, IPropertyStore>(
            &HSTRING::from(path),
            None,
            GPS_DEFAULT,
        )?;
        let value = |k: &PROPERTYKEY| PropVariantToUInt64(&store.GetValue(k)?);
        let video = matches!(
            path.rsplit('.')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase()
                .as_str(),
            "mp4" | "m4v" | "avi" | "mov" | "wmv" | "webm" | "mkv"
        );
        let (x, y) = if video {
            (PKEY_Video_FrameWidth, PKEY_Video_FrameHeight)
        } else {
            (PKEY_Image_HorizontalSize, PKEY_Image_VerticalSize)
        };
        let mut label = format!("{}×{}", value(&x)?, value(&y)?);
        if video && let Ok(t) = value(&PKEY_Media_Duration) {
            label.push_str(&format!(" · {}", crate::disk::length(t)));
        }
        Ok(label)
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
    if Path::new(&key.0)
        .extension()
        .is_some_and(|end| end.eq_ignore_ascii_case("svg"))
    {
        return (
            svg::read(&key.0, SIZE { cx: size, cy: size }).map_or(
                Found::Nothing,
                |(mut picture, w, h)| {
                    picture.info = format!("{w}×{h}");
                    Found::Picture(picture)
                },
            ),
            false,
        );
    }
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
        if let Ok((mut picture, w, h)) = image::small(&key.0, SIZE { cx: size, cy: size }) {
            picture.info = format!("{w}×{h}");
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
            Need::Metadata => metadata(path).map_or(Found::Nothing, Found::Metadata),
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
        info: String::new(),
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
        let start = std::time::Instant::now();
        for _ in 0..50 {
            assert_eq!(metadata(&path).unwrap(), "600×300");
        }
        println!("50 PNG metadata reads: {:?}", start.elapsed());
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

    #[test]
    #[ignore = "wymaga EXPLORER_TEST_ROOT z test_workspace.ps1"]
    fn svg_thumbnail() {
        let root = std::env::var("EXPLORER_TEST_ROOT").unwrap();
        let path = Path::new(&root).join("Miniatura.svg");
        std::fs::write(&path, br##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100" viewBox="0 0 200 100"><rect x="100" width="100" height="100" fill="#245ac8"/></svg>"##).unwrap();
        let key = (path.display().to_string(), 0, Need::Thumbnail(144));
        let (Found::Picture(found), _) = find(&key) else {
            panic!("brak miniatury SVG");
        };
        assert_eq!((found.width, found.height), (144, 72));
        assert!(found.alpha);
        let dots = pixels(&found);
        assert_eq!(dots[0][3], 0);
        assert_eq!(dots[143][3], 255);
    }
}
