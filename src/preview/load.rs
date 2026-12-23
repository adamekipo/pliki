// Turns a file into something to look at. Runs on background threads only.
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
            WinRT::CreateStreamOverRandomAccessStream,
        },
        UI::Shell::{PropertiesSystem::*, *},
    },
    core::{Error, HSTRING, Result},
};

// Enough to recognise a file. More text would only slow the window down.
const TEXT: usize = 128 * 1024;

pub enum Content {
    // The second value tells what there is besides the picture.
    Picture(Picture, String),
    Text(String, bool),
    Page(Picture, u32, u32),
    Nothing,
}

pub fn load(path: &str, entry: &Entry, room: SIZE, page: u32) -> Content {
    // Reading such a file would download it.
    if entry.remote() {
        return image(path, room, true);
    }
    if entry.folder {
        return image(path, room, false);
    }
    if entry.extension() == "pdf"
        && let Ok(content) = pdf(path, room, page)
    {
        return content;
    }
    if !entry.has_length()
        && entry.size > 0
        && let Some((text, cut)) = text(path)
    {
        return Content::Text(text, cut);
    }
    image(path, room, false)
}

fn image(path: &str, room: SIZE, icon: bool) -> Content {
    let _com = Com::new();
    let wide = HSTRING::from(path);
    let kind = if icon {
        SIIGBF_ICONONLY
    } else {
        SIIGBF_RESIZETOFIT
    };
    let result = unsafe {
        SHCreateItemFromParsingName::<_, _, IShellItemImageFactory>(&wide, None)
            .and_then(|item| item.GetImage(room, kind))
    };
    match result {
        Ok(bitmap) if icon => Content::Picture(picture(bitmap), "Tylko w chmurze".into()),
        Ok(bitmap) => Content::Picture(picture(bitmap), size_in_pixels(&wide)),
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
        Ok(Content::Page(picture(bitmap), page, count))
    }
}

#[test]
fn texts_are_recognised() {
    assert_eq!(decode("Zażółć\n".as_bytes()).unwrap(), "Zażółć\n");
    assert_eq!(decode(&"Zaż".as_bytes()[..3]).unwrap(), "Za");
    assert_eq!(decode(&[0xff, 0xfe, 0x7c, 0x01]).unwrap(), "ż");
    assert_eq!(decode(b"PK\x03\x04\0"), None);
}
