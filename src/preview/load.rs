// Turns a file into something to look at. Runs on background threads only.
use super::{image, markdown, svg};
use crate::{
    disk::Entry,
    shell::Com,
    work::{Picture, picture},
};
use std::{fs::File, io::Read};
use windows::{
    Data::Pdf::{PdfDocument, PdfPageRenderOptions},
    Storage::{StorageFile, Streams::InMemoryRandomAccessStream},
    Win32::{
        Foundation::*,
        Globalization::*,
        Graphics::{
            Gdi::HBITMAP,
            GdiPlus::{GdipCreateBitmapFromStream, GdipCreateHBITMAPFromBitmap, GdipDisposeImage},
        },
        Storage::EnhancedStorage::*,
        System::{
            Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize, IStream},
            LibraryLoader::LoadLibraryW,
            WinRT::CreateStreamOverRandomAccessStream,
        },
        UI::Shell::{PropertiesSystem::*, *},
    },
    core::{Error, GUID, HSTRING, Result, w},
};

// Enough to recognise a file. More text would only slow the window down.
const TEXT: usize = 128 * 1024;

pub enum Content {
    // The second value tells what there is besides the picture.
    Picture(Picture, String),
    Text(String, bool),
    // Formatted text, and whether it is only the beginning.
    Rich(String, bool),
    Page(Picture, u32, u32),
    Nothing,
}

const IMAGES: [&str; 16] = [
    "jpg", "jpeg", "jfif", "png", "gif", "bmp", "webp", "tif", "tiff", "ico", "heic", "heif",
    "avif", "psd", "ai", "svg",
];
const TEXTS: [&str; 34] = [
    "md", "markdown", "txt", "log", "csv", "json", "jsonl", "xml", "yaml", "yml", "toml", "ini",
    "cfg", "conf", "srt", "vtt", "html", "htm", "css", "scss", "js", "mjs", "ts", "tsx", "jsx",
    "py", "rs", "php", "sql", "ps1", "sh", "bat", "cmd", "liquid",
];

// The same ending belongs to films and to TypeScript, which is far more common.
pub fn plays(entry: &Entry) -> bool {
    entry.has_length() && entry.extension() != "ts" && !entry.remote()
}

// Only common kinds of files, chosen by the name alone.
pub fn supported(entry: &Entry) -> bool {
    let end = entry.extension();
    let end = end.as_str();
    !entry.folder
        && !entry.remote()
        && (plays(entry) || end == "pdf" || IMAGES.contains(&end) || TEXTS.contains(&end))
}

pub fn load(path: &str, entry: &Entry, room: SIZE, page: u32) -> Content {
    let end = entry.extension();
    let end = end.as_str();
    if !supported(entry) {
        return Content::Nothing;
    }
    if end == "pdf"
        && let Ok(content) = pdf(path, room, page)
    {
        return content;
    }
    if TEXTS.contains(&end) {
        let Some((text, cut)) = text(path) else {
            return Content::Nothing;
        };
        if matches!(end, "md" | "markdown") {
            unsafe {
                // Its first loading takes time, so it happens here.
                let _ = LoadLibraryW(w!("msftedit.dll"));
            }
            return Content::Rich(markdown::rtf(&text), cut);
        }
        return Content::Text(text, cut);
    }
    let _com = Com::new();
    if end == "svg"
        && let Some((picture, w, h)) = svg::read(path, room)
    {
        return Content::Picture(picture, format!("{w} × {h}"));
    }
    if IMAGES.contains(&end)
        && let Ok((picture, w, h)) = image::read(path, room)
    {
        return Content::Picture(picture, format!("{w} × {h}"));
    }
    // A frame of a film, or a format that only another program understands.
    thumbnail(
        path,
        room,
        if plays(entry) {
            SIIGBF_RESIZETOFIT
        } else {
            SIIGBF_THUMBNAILONLY
        },
    )
}

fn thumbnail(path: &str, room: SIZE, kind: SIIGBF) -> Content {
    let wide = HSTRING::from(path);
    let result = unsafe {
        SHCreateItemFromParsingName::<_, _, IShellItemImageFactory>(&wide, None)
            .and_then(|item| item.GetImage(room, kind))
    };
    match result {
        Ok(bitmap) => match image::fitted(picture(bitmap, false), room) {
            Ok(picture) => Content::Picture(picture, size_in_pixels(&wide)),
            Err(_) => Content::Nothing,
        },
        Err(_) => Content::Nothing,
    }
}

fn size_in_pixels(path: &HSTRING) -> String {
    let read = |x: &PROPERTYKEY, y: &PROPERTYKEY| -> Result<(u32, u32)> {
        unsafe {
            let store: IPropertyStore = SHGetPropertyStoreFromParsingName(path, None, GPS_DEFAULT)?;
            let get = |key| PropVariantToUInt32(&store.GetValue(key)?);
            match (get(x)?, get(y)?) {
                // Some handlers answer with an empty value.
                (0, _) | (_, 0) => Err(Error::from(E_FAIL)),
                size => Ok(size),
            }
        }
    };
    use windows::Win32::System::Com::StructuredStorage::PropVariantToUInt32;
    read(&PKEY_Image_HorizontalSize, &PKEY_Image_VerticalSize)
        .or_else(|_| read(&PKEY_Video_FrameWidth, &PKEY_Video_FrameHeight))
        .map_or(String::new(), |(x, y)| format!("{x} × {y}"))
}

fn text(path: &str) -> Option<(String, bool)> {
    let mut bytes = Vec::new();
    let file = File::open(path).ok()?;
    file.take(TEXT as u64 + 1).read_to_end(&mut bytes).ok()?;
    let cut = bytes.len() > TEXT;
    bytes.truncate(TEXT);
    let text = decode(&bytes)?;
    // The text field needs both characters at the end of a line.
    Some((text.replace("\r\n", "\n").replace('\n', "\r\n"), cut))
}

// Nothing means that these bytes are not a text.
fn decode(bytes: &[u8]) -> Option<String> {
    let wide = |unit: fn([u8; 2]) -> u16| {
        let units = bytes[2..].as_chunks::<2>().0.iter().map(|b| unit(*b));
        Some(String::from_utf16_lossy(&units.collect::<Vec<_>>()))
    };
    if bytes.starts_with(&[0xff, 0xfe]) {
        return wide(u16::from_le_bytes);
    }
    if bytes.starts_with(&[0xfe, 0xff]) {
        return wide(u16::from_be_bytes);
    }
    let odd = |b: &&u8| **b < 32 && !matches!(**b, b'\t' | b'\n' | b'\r' | 12 | 27);
    if bytes.iter().any(|b| odd(&b)) {
        return None;
    }
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(text) => Some(text.into()),
        // The last letter was cut in half.
        Err(e) if e.error_len().is_none() => {
            Some(String::from_utf8_lossy(&bytes[..e.valid_up_to()]).into())
        }
        Err(_) => unsafe {
            let size = MultiByteToWideChar(CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), bytes, None);
            let mut units = vec![0; size as usize];
            let flags = MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0);
            MultiByteToWideChar(CP_ACP, flags, bytes, Some(&mut units));
            Some(String::from_utf16_lossy(&units))
        },
    }
}

fn pdf(path: &str, room: SIZE, page: u32) -> Result<Content> {
    // Waiting for the results is allowed only outside a window thread.
    struct Threads(bool);
    impl Drop for Threads {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() }
            }
        }
    }
    let _com = Threads(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok());
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path))?.join()?;
    let document = PdfDocument::LoadFromFileAsync(&file)?.join()?;
    let count = document.PageCount()?;
    let page = page.min(count.saturating_sub(1));
    let sheet = document.GetPage(page)?;
    let size = sheet.Size()?;
    let scale = (room.cx as f32 / size.Width).min(room.cy as f32 / size.Height);
    let options = PdfPageRenderOptions::new()?;
    options.SetDestinationWidth((size.Width * scale).max(1.) as u32)?;
    options.SetDestinationHeight((size.Height * scale).max(1.) as u32)?;
    // Plain pixels: packing them into PNG would take longer than the drawing.
    let plain = GUID::from_u128(0x69be8bb4_d66d_47c8_865a_ed1589433782);
    options.SetBitmapEncoderId(plain)?;
    let memory = InMemoryRandomAccessStream::new()?;
    sheet
        .RenderWithOptionsToStreamAsync(&memory, &options)?
        .join()?;
    unsafe {
        let stream: IStream = CreateStreamOverRandomAccessStream(&memory)?;
        let mut image = std::ptr::null_mut();
        let mut bitmap = HBITMAP::default();
        GdipCreateBitmapFromStream(&stream, &mut image);
        if !image.is_null() {
            GdipCreateHBITMAPFromBitmap(image, &mut bitmap, 0xffffffff);
            GdipDisposeImage(image.cast());
        }
        if bitmap.is_invalid() {
            return Err(Error::from(E_FAIL));
        }
        Ok(Content::Page(picture(bitmap, false), page, count))
    }
}

#[test]
fn texts_are_recognised() {
    assert_eq!(decode("Zażółć\n".as_bytes()).unwrap(), "Zażółć\n");
    assert_eq!(decode(&"Zaż".as_bytes()[..3]).unwrap(), "Za");
    assert_eq!(decode(&[0xff, 0xfe, 0x7c, 0x01]).unwrap(), "ż");
    assert_eq!(decode(b"PK\x03\x04\0"), None);
}
