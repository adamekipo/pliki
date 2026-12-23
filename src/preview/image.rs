// Reads pictures straight at the size of the window. A photo of 24 megapixels
// is never unpacked whole, which is what makes ordinary viewers slow.
use crate::work::Picture;
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Gdi::HPALETTE, Imaging::*},
        System::Com::{
            CLSCTX_INPROC_SERVER, CoCreateInstance,
            StructuredStorage::{PROPVARIANT, PropVariantToUInt16},
        },
        UI::WindowsAndMessaging::*,
    },
    core::{HSTRING, Interface, Result, w},
};

fn turned(frame: &IWICBitmapFrameDecode) -> WICBitmapTransformOptions {
    let read = || unsafe {
        let mut value = PROPVARIANT::default();
        frame
            .GetMetadataQueryReader()?
            .GetMetadataByName(w!("System.Photo.Orientation"), &mut value)?;
        PropVariantToUInt16(&value)
    };
    let mirror = WICBitmapTransformFlipHorizontal.0;
    WICBitmapTransformOptions(match read().unwrap_or(1) {
        2 => mirror,
        3 => WICBitmapTransformRotate180.0,
        4 => WICBitmapTransformFlipVertical.0,
        5 => WICBitmapTransformRotate270.0 | mirror,
        6 => WICBitmapTransformRotate90.0,
        7 => WICBitmapTransformRotate90.0 | mirror,
        8 => WICBitmapTransformRotate270.0,
        _ => 0,
    })
}

// The picture and its real size.
pub fn read(path: &str, room: SIZE) -> Result<(Picture, u32, u32)> {
    load(path, room, false)
}
// For thumbnails: cameras keep a tiny copy inside a photo, ready to show.
pub fn small(path: &str, room: SIZE) -> Result<(Picture, u32, u32)> {
    load(path, room, true)
}
// Only a copy that is big enough and has the same shape. Some have black bars.
fn copy_inside(
    frame: &IWICBitmapFrameDecode,
    w: u32,
    h: u32,
    need: u32,
) -> Option<IWICBitmapSource> {
    unsafe {
        let copy = frame.GetThumbnail().ok()?;
        let (mut cw, mut ch) = (0, 0);
        copy.GetSize(&mut cw, &mut ch).ok()?;
        let (across, down) = (cw as f64 * h as f64, ch as f64 * w as f64);
        (cw.max(ch) >= need && (across / down - 1.).abs() < 0.02).then_some(copy)
    }
}

fn load(path: &str, room: SIZE, small: bool) -> Result<(Picture, u32, u32)> {
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let decoder = factory.CreateDecoderFromFilename(
            &HSTRING::from(path),
            None,
            GENERIC_READ,
            WICDecodeMetadataCacheOnDemand,
        )?;
        let frame = decoder.GetFrame(0)?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h)?;
        let turn = turned(&frame);
        let aside = matches!(turn.0 & 3, 1 | 3);
        let (rx, ry) = if aside {
            (room.cy, room.cx)
        } else {
            (room.cx, room.cy)
        };
        let scale = (rx as f64 / w as f64).min(ry as f64 / h as f64).min(1.);
        let fit = |n: u32| ((n as f64 * scale).round() as u32).max(1);
        let need = fit(w).max(fit(h));
        let inside = small.then(|| copy_inside(&frame, w, h, need)).flatten();
        let mut source: IWICBitmapSource = match inside {
            Some(copy) => copy,
            None => frame.cast()?,
        };
        if scale < 1. {
            let scaler = factory.CreateBitmapScaler()?;
            // The decoder of photos does most of the shrinking by itself.
            scaler.Initialize(&source, fit(w), fit(h), WICBitmapInterpolationModeFant)?;
            source = scaler.cast()?;
        }
        let colors = factory.CreateFormatConverter()?;
        colors.Initialize(
            &source,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.,
            WICBitmapPaletteTypeCustom,
        )?;
        source = colors.cast()?;
        if turn.0 != 0 {
            // Turning asks for pixels in a bad order, so they have to be ready.
            let ready = factory.CreateBitmapFromSource(&source, WICBitmapCacheOnLoad)?;
            let rotator = factory.CreateBitmapFlipRotator()?;
            rotator.Initialize(&ready, turn)?;
            source = rotator.cast()?;
        }
        let picture = pixels(&source)?;
        let (w, h) = if aside { (h, w) } else { (w, h) };
        Ok((picture, w, h))
    }
}

// Windows fits a frame of a film only to the longer side of the place.
pub fn fitted(picture: Picture, room: SIZE) -> Result<Picture> {
    let (w, h) = (picture.width as f64, picture.height as f64);
    let scale = (room.cx as f64 / w).min(room.cy as f64 / h);
    if scale >= 1. {
        return Ok(picture);
    }
    let fit = |n: f64| ((n * scale).round() as u32).max(1);
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let alpha = if picture.alpha {
            WICBitmapUsePremultipliedAlpha
        } else {
            WICBitmapIgnoreAlpha
        };
        let whole = factory.CreateBitmapFromHBITMAP(picture.bitmap, HPALETTE::default(), alpha)?;
        let scaler = factory.CreateBitmapScaler()?;
        scaler.Initialize(&whole, fit(w), fit(h), WICBitmapInterpolationModeFant)?;
        let colors = factory.CreateFormatConverter()?;
        colors.Initialize(
            &scaler,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.,
            WICBitmapPaletteTypeCustom,
        )?;
        pixels(&colors.cast()?)
    }
}

fn pixels(source: &IWICBitmapSource) -> Result<Picture> {
    unsafe {
        let (mut width, mut height) = (0, 0);
        source.GetSize(&mut width, &mut height)?;
        let (picture, bits) = Picture::blank(width as i32, height as i32)?;
        let stride = width * 4;
        let pixels = std::slice::from_raw_parts_mut(bits, (stride * height) as usize);
        source.CopyPixels(std::ptr::null(), stride, pixels)?;
        Ok(picture)
    }
}

// The picture a program carries inside, read straight from its file.
pub fn program(path: &str, size: i32) -> Result<Picture> {
    let mut name = [0; 260];
    let units: Vec<u16> = path.encode_utf16().collect();
    if units.len() >= name.len() {
        return Err(E_INVALIDARG.into());
    }
    name[..units.len()].copy_from_slice(&units);
    unsafe {
        let mut found = [HICON::default()];
        PrivateExtractIconsW(&name, 0, size, size, Some(&mut found), None, 0);
        if found[0].is_invalid() {
            return Err(E_FAIL.into());
        }
        let read = || {
            let factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let icon = factory.CreateBitmapFromHICON(found[0])?;
            let colors = factory.CreateFormatConverter()?;
            colors.Initialize(
                &icon,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.,
                WICBitmapPaletteTypeCustom,
            )?;
            pixels(&colors.cast()?)
        };
        let picture = read();
        let _ = DestroyIcon(found[0]);
        picture
    }
}
