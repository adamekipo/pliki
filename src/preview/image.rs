// Reads pictures straight at the size of the window. A photo of 24 megapixels
// is never unpacked whole, which is what makes ordinary viewers slow.
use crate::work::Picture;
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Gdi::*, Imaging::*},
        System::Com::{
            CLSCTX_INPROC_SERVER, CoCreateInstance,
            StructuredStorage::{PROPVARIANT, PropVariantToUInt16},
        },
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
        let mut source: IWICBitmapSource = frame.cast()?;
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
        let (mut width, mut height) = (0, 0);
        source.GetSize(&mut width, &mut height)?;
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: -(height as i32),
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
        let picture = Picture {
            bitmap,
            width: width as i32,
            height: height as i32,
            alpha: true,
        };
        let stride = width * 4;
        let pixels = std::slice::from_raw_parts_mut(bits.cast::<u8>(), (stride * height) as usize);
        source.CopyPixels(std::ptr::null(), stride, pixels)?;
        let (w, h) = if aside { (h, w) } else { (w, h) };
        Ok((picture, w, h))
    }
}
