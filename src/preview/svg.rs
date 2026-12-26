// SVGs are rasterized at the requested size for both preview and tiles.
use crate::work::Picture;
use resvg::{tiny_skia, usvg};
use std::{
    path::Path,
    sync::{Mutex, OnceLock},
};
use windows::Win32::Foundation::SIZE;

const MAX_FILE: u64 = 64 * 1024 * 1024;
const MAX_PIXELS: f32 = 16_000_000.0;

fn fonts() -> &'static Mutex<usvg::FontdbResolver> {
    static FONTS: OnceLock<Mutex<usvg::FontdbResolver>> = OnceLock::new();
    FONTS.get_or_init(|| Mutex::new(usvg::FontdbResolver::system()))
}

// Returns the raster and the intrinsic dimensions for the preview caption.
pub fn read(path: &str, room: SIZE) -> Option<(Picture, u32, u32)> {
    let path = Path::new(path);
    if path.metadata().ok()?.len() > MAX_FILE {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    raster(&bytes, path.parent(), room)
}

fn raster(bytes: &[u8], parent: Option<&Path>, room: SIZE) -> Option<(Picture, u32, u32)> {
    let (pixmap, source_w, source_h) = render(bytes, parent, Some(room))?;
    let (width, height) = (pixmap.width(), pixmap.height());
    let (mut picture, bits) = Picture::blank(width as i32, height as i32).ok()?;
    let pixels = unsafe { std::slice::from_raw_parts_mut(bits, (width * height * 4) as usize) };
    picture.alpha = false;
    for (rgba, bgra) in pixmap
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(pixels.as_chunks_mut::<4>().0.iter_mut())
    {
        bgra.copy_from_slice(&[rgba[2], rgba[1], rgba[0], rgba[3]]);
        picture.alpha |= rgba[3] != 255;
    }
    Some((picture, source_w.round() as u32, source_h.round() as u32))
}

pub fn export(path: &Path) -> std::io::Result<()> {
    use std::io::{Error, Write};
    if path.metadata()?.len() > MAX_FILE {
        return Err(Error::other("Zbyt duży plik SVG"));
    }
    let (map, _, _) = render(&std::fs::read(path)?, path.parent(), None)
        .ok_or_else(|| Error::other("Nie można odczytać SVG"))?;
    let bytes = map.encode_png().map_err(Error::other)?;
    std::fs::File::create_new(path.with_extension("png"))?.write_all(&bytes)
}
fn render(
    bytes: &[u8],
    parent: Option<&Path>,
    room: Option<SIZE>,
) -> Option<(tiny_skia::Pixmap, f32, f32)> {
    let options = usvg::Options {
        resources_dir: parent.map(Path::to_path_buf),
        ..Default::default()
    };
    let font = fonts().lock().ok()?;
    let resolvers = usvg::Resolvers {
        font: &*font,
        ..Default::default()
    };
    let tree = usvg::Tree::from_data(bytes, &options, &resolvers).ok()?;
    drop(resolvers);
    drop(font);
    let original = tree.size();
    let (source_w, source_h) = (original.width(), original.height());
    let scale = room.map_or(1.0, |room| {
        (room.cx.clamp(1, 8192) as f32 / source_w).min(room.cy.clamp(1, 8192) as f32 / source_h)
    });
    let mut width = (source_w * scale).round().max(1.0);
    let mut height = (source_h * scale).round().max(1.0);
    if width * height > MAX_PIXELS {
        let shrink = (MAX_PIXELS / (width * height)).sqrt();
        width = (width * shrink).floor().max(1.0);
        height = (height * shrink).floor().max(1.0);
    }
    let (width, height) = (width as u32, height as u32);
    let mut pixmap = tiny_skia::Pixmap::new(width, height)?;
    let transform =
        tiny_skia::Transform::from_scale(width as f32 / source_w, height as f32 / source_h);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    Some((pixmap, source_w, source_h))
}

#[test]
fn svg_raster_preserves_shape_and_alpha() {
    let data = br##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100" viewBox="0 0 200 100"><rect x="100" width="100" height="100" fill="#245ac8"/></svg>"##;
    let (picture, w, h) = raster(data, None, SIZE { cx: 80, cy: 80 }).unwrap();
    assert_eq!((w, h), (200, 100));
    assert_eq!((picture.width, picture.height), (80, 40));
    assert!(picture.alpha);
}
