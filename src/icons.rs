// Pictures of files and folders, drawn here from a few shapes at any size.
// Nothing is asked of Windows, so they are ready for the first frame.
use crate::{disk::Entry, work::Picture};
use std::{cell::RefCell, collections::HashMap, result::Result::Ok};
use windows::Win32::Graphics::{Gdi::*, GdiPlus::*};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Shape {
    Folder,
    Drive,
    Plain,
    Text,
    Document,
    Sheet,
    Slides,
    Pdf,
    Photo,
    Video,
    Audio,
    Archive,
    Code,
    Web,
    Program,
    Settings,
    Letters,
    // The mark of a shortcut, drawn over another picture.
    Link,
}
use Shape::*;

// The picture and the name of common types.
const TYPES: &[(Shape, &str, &str)] = &[
    (Text, "txt", "Dokument tekstowy"),
    (Text, "log", "Dziennik"),
    (Text, "md markdown", "Dokument Markdown"),
    (Text, "rtf", "Tekst sformatowany"),
    (Document, "doc docx docm", "Dokument Word"),
    (Document, "odt", "Dokument tekstowy ODF"),
    (Sheet, "xls xlsx xlsm", "Arkusz Excel"),
    (Sheet, "ods", "Arkusz ODF"),
    (Sheet, "csv tsv", "Dane rozdzielane znakami"),
    (Slides, "ppt pptx pptm", "Prezentacja PowerPoint"),
    (Slides, "odp", "Prezentacja ODF"),
    (Pdf, "pdf", "Dokument PDF"),
    (Photo, "jpg jpeg jfif", "Zdjęcie JPG"),
    (Photo, "png", "Obraz PNG"),
    (Photo, "gif", "Obraz GIF"),
    (Photo, "webp", "Obraz WebP"),
    (Photo, "svg", "Obraz SVG"),
    (Photo, "bmp", "Mapa bitowa"),
    (Photo, "tif tiff", "Obraz TIFF"),
    (Photo, "heic heif avif", "Zdjęcie HEIF"),
    (Photo, "cr2 cr3 nef arw dng raf orf rw2", "Zdjęcie RAW"),
    (Photo, "psd", "Projekt Photoshop"),
    (Photo, "ai", "Projekt Illustrator"),
    (Photo, "ico cur", "Ikona"),
    (Video, "mp4 m4v", "Film MP4"),
    (Video, "mkv", "Film MKV"),
    (Video, "mov", "Film MOV"),
    (Video, "avi", "Film AVI"),
    (Video, "webm", "Film WebM"),
    (Video, "wmv", "Film WMV"),
    (Audio, "mp3", "Dźwięk MP3"),
    (Audio, "wav", "Dźwięk WAV"),
    (Audio, "flac", "Dźwięk FLAC"),
    (Audio, "m4a aac", "Dźwięk AAC"),
    (Audio, "ogg opus", "Dźwięk OGG"),
    (Archive, "zip", "Archiwum ZIP"),
    (Archive, "rar", "Archiwum RAR"),
    (Archive, "7z", "Archiwum 7Z"),
    (Archive, "gz tgz tar xz bz2 zst", "Archiwum"),
    (Archive, "cab", "Archiwum CAB"),
    (Archive, "iso img", "Obraz dysku"),
    (Archive, "apk", "Aplikacja Android"),
    (Web, "html htm", "Strona HTML"),
    (Web, "url", "Skrót internetowy"),
    (Code, "css scss", "Arkusz stylów"),
    (Code, "js mjs cjs jsx", "Skrypt JavaScript"),
    (Code, "ts tsx", "Skrypt TypeScript"),
    (Code, "php", "Skrypt PHP"),
    (Code, "py", "Skrypt Python"),
    (Code, "rs", "Kod Rust"),
    (Code, "c h", "Kod C"),
    (Code, "cpp hpp cc", "Kod C++"),
    (Code, "cs", "Kod C#"),
    (Code, "java", "Kod Java"),
    (Code, "go", "Kod Go"),
    (Code, "sql", "Skrypt SQL"),
    (Code, "vue", "Komponent Vue"),
    (Code, "json jsonl", "Dane JSON"),
    (Code, "xml", "Dane XML"),
    (Code, "yml yaml", "Dane YAML"),
    (Code, "toml", "Dane TOML"),
    (Code, "ps1 psm1", "Skrypt PowerShell"),
    (Code, "bat cmd", "Skrypt wsadowy"),
    (Code, "sh", "Skrypt powłoki"),
    (Program, "exe", "Aplikacja"),
    (Program, "msi", "Instalator"),
    (Program, "scr", "Wygaszacz ekranu"),
    (Plain, "lnk", "Skrót"),
    (Settings, "ini cfg conf env", "Ustawienia"),
    (Settings, "dll", "Biblioteka DLL"),
    (Settings, "sys", "Plik systemowy"),
    (Settings, "reg", "Wpisy rejestru"),
    (Letters, "ttf otf ttc woff woff2", "Czcionka"),
];

// The type of a common extension.
pub fn known(extension: &str) -> Option<(Shape, &'static str)> {
    thread_local! {
        static ALL: HashMap<&'static str, (Shape, &'static str)> = TYPES
            .iter()
            .flat_map(|(shape, ends, name)| ends.split(' ').map(move |end| (end, (*shape, *name))))
            .collect();
    }
    ALL.with(|all| all.get(extension).copied())
}
pub fn shape(entry: &Entry) -> Shape {
    if entry.folder {
        return Folder;
    }
    known(&entry.extension()).map_or(Plain, |(shape, _)| shape)
}
impl Shape {
    // Whether a file of this type can have a picture of its contents.
    pub fn has_thumbnail(self) -> bool {
        !matches!(
            self,
            Folder | Drive | Text | Archive | Code | Web | Program | Settings
        )
    }
    fn color(self) -> u32 {
        match self {
            Folder => 0x5b7fdc,
            Drive => 0x7d8aa3,
            Plain => 0x9aa6bb,
            Text => 0x7d8aa3,
            Document => 0x2f5bd0,
            Sheet => 0x2f8a5b,
            Slides => 0xcf6a2c,
            Pdf => 0xc7392f,
            Photo => 0x2590a6,
            Video => 0x7650c8,
            Audio => 0xbd4488,
            Archive => 0xb07f24,
            Code => 0x43557a,
            Web => 0x2b84c6,
            Program => 0x2f5bd0,
            Settings => 0x7d8aa3,
            Letters => 0x43557a,
            Link => 0x2f5bd0,
        }
    }
}

thread_local! {
    static READY: RefCell<HashMap<(Shape, i32), Picture>> = RefCell::default();
}

// The top left corner and the side are in pixels.
pub fn draw(dc: HDC, shape: Shape, (x, y): (i32, i32), size: i32, faint: bool) {
    READY.with_borrow_mut(|all| {
        let ready = all.entry((shape, size));
        let picture = ready.or_insert_with(|| make(shape, size));
        crate::list::blit(dc, picture, x, y, faint);
    });
}

// Everything below is counted on a sheet of 16 by 16.
struct Pencil(*mut GpGraphics);
impl Pencil {
    fn brush(&self, color: u32, draw: impl Fn(*mut GpBrush)) {
        unsafe {
            let mut brush = std::ptr::null_mut();
            GdipCreateSolidFill(color, &mut brush);
            draw(brush.cast());
            GdipDeleteBrush(brush.cast());
        }
    }
    fn area(&self, color: u32, points: &[(f32, f32)]) {
        let points: Vec<_> = points.iter().map(|&(x, y)| PointF { X: x, Y: y }).collect();
        self.brush(color, |brush| unsafe {
            let count = points.len() as i32;
            GdipFillPolygon(self.0, brush, points.as_ptr(), count, FillModeAlternate);
        });
    }
    fn bar(&self, color: u32, x: f32, y: f32, w: f32, h: f32) {
        self.brush(color, |brush| unsafe {
            GdipFillRectangle(self.0, brush, x, y, w, h);
        });
    }
    fn disc(&self, color: u32, x: f32, y: f32, r: f32) {
        self.brush(color, |brush| unsafe {
            GdipFillEllipse(self.0, brush, x - r, y - r, 2. * r, 2. * r);
        });
    }
    fn line(&self, color: u32, width: f32, points: &[(f32, f32)]) {
        let points: Vec<_> = points.iter().map(|&(x, y)| PointF { X: x, Y: y }).collect();
        unsafe {
            let mut pen = std::ptr::null_mut();
            GdipCreatePen1(color, width, UnitWorld, &mut pen);
            GdipSetPenLineJoin(pen, LineJoinRound);
            GdipSetPenStartCap(pen, LineCapRound);
            GdipSetPenEndCap(pen, LineCapRound);
            GdipDrawLines(self.0, pen, points.as_ptr(), points.len() as i32);
            GdipDeletePen(pen);
        }
    }
    // A rectangle with rounded corners. The top right one can be cut off.
    fn plate(&self, color: u32, (x, y, w, h): (f32, f32, f32, f32), r: f32, cut: f32) {
        self.brush(color, |brush| unsafe {
            let mut path = std::ptr::null_mut();
            GdipCreatePath(FillModeAlternate, &mut path);
            let d = 2. * r;
            GdipAddPathArc(path, x, y, d, d, 180., 90.);
            if cut > 0. {
                GdipAddPathLine(path, x + w - cut, y, x + w, y + cut);
            } else {
                GdipAddPathArc(path, x + w - d, y, d, d, 270., 90.);
            }
            GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0., 90.);
            GdipAddPathArc(path, x, y + h - d, d, d, 90., 90.);
            GdipClosePathFigure(path);
            GdipFillPath(self.0, brush, path);
            GdipDeletePath(path);
        });
    }
}

const WHITE: u32 = 0xffffffff;

fn sketch(pen: &Pencil, shape: Shape) {
    let color = 0xff000000 | shape.color();
    match shape {
        Folder => {
            pen.plate(color, (0., 2., 8., 7.), 1.5, 0.);
            pen.plate(color, (0., 4., 16., 10.), 1.75, 0.);
            pen.bar(0x38ffffff, 1., 5., 14., 1.);
            return;
        }
        Drive => {
            pen.plate(color, (0., 4., 16., 8.), 2., 0.);
            pen.bar(0x60ffffff, 2., 9., 7., 1.);
            pen.disc(WHITE, 13., 9.5, 1.);
            return;
        }
        Program => {
            pen.plate(color, (1., 2., 14., 12.), 2., 0.);
            pen.bar(WHITE, 2., 5., 12., 8.);
            pen.bar(color, 4., 7., 4., 4.);
            pen.bar(0x702f5bd0, 9., 7., 3., 1.);
            pen.bar(0x702f5bd0, 9., 10., 3., 1.);
            return;
        }
        Link => {
            pen.plate(WHITE, (0., 9., 7., 7.), 1.5, 0.);
            pen.line(color, 1.2, &[(1.8, 14.2), (5., 11.)]);
            pen.line(color, 1.2, &[(2.4, 10.8), (5.2, 10.8), (5.2, 13.6)]);
            return;
        }
        _ => {}
    }
    pen.plate(color, (2., 0., 12., 16.), 1.5, 4.);
    pen.area(0x80ffffff, &[(10., 0.), (10., 4.), (14., 4.)]);
    match shape {
        Text => {
            for (y, w) in [(6., 8.), (8., 8.), (10., 8.), (12., 5.)] {
                pen.bar(WHITE, 4., y, w, 1.);
            }
        }
        Document => {
            let w = [(4.5, 7.), (6.2, 12.5), (8., 8.5), (9.8, 12.5), (11.5, 7.)];
            pen.line(WHITE, 1.3, &w);
        }
        Sheet => {
            pen.bar(WHITE, 4., 6., 8., 7.);
            for y in [8., 10.] {
                pen.bar(color, 5., y, 6., 1.);
            }
            pen.bar(color, 7., 7., 1., 5.);
        }
        Slides => {
            pen.bar(WHITE, 4., 6., 8., 5.);
            pen.bar(color, 5., 8., 1., 2.);
            pen.bar(color, 7., 7., 1., 3.);
            pen.line(WHITE, 1., &[(6., 13.), (8., 11.), (10., 13.)]);
        }
        Pdf => {
            // Lines of a page under a thick heading.
            pen.bar(WHITE, 4., 6., 8., 3.);
            pen.bar(0xb0ffffff, 4., 10., 8., 1.);
            pen.bar(0xb0ffffff, 4., 12., 5., 1.);
        }
        Photo => {
            pen.disc(WHITE, 5.5, 6.5, 1.4);
            let hills = [
                (3., 13.),
                (6., 9.5),
                (7.5, 11.),
                (10., 7.5),
                (13., 11.5),
                (13., 13.),
            ];
            pen.area(WHITE, &hills);
        }
        Video => pen.area(WHITE, &[(6., 6.), (6., 13.), (11.5, 9.5)]),
        Audio => {
            pen.disc(WHITE, 6.2, 12., 1.7);
            pen.line(WHITE, 1.1, &[(7.4, 12.), (7.4, 6.), (10.6, 7.6)]);
        }
        Archive => {
            for (x, y) in [(7., 1.), (8., 3.), (7., 5.), (8., 7.)] {
                pen.bar(WHITE, x, y, 1., 1.);
            }
            pen.bar(WHITE, 6.5, 9., 3., 4.);
            pen.bar(color, 7.5, 11., 1., 1.);
        }
        Code => {
            pen.line(WHITE, 1.3, &[(6.4, 7.), (4.2, 9.5), (6.4, 12.)]);
            pen.line(WHITE, 1.3, &[(9.6, 7.), (11.8, 9.5), (9.6, 12.)]);
        }
        Web => {
            pen.disc(WHITE, 8., 9.5, 4.);
            pen.bar(color, 4., 9., 8., 1.);
            pen.bar(color, 7.5, 5.5, 1., 8.);
        }
        Settings => {
            for (y, x) in [(6.5, 9.5), (9., 5.5), (11.5, 8.)] {
                pen.bar(0xb0ffffff, 4., y, 8., 1.);
                pen.disc(WHITE, x, y + 0.5, 1.3);
            }
        }
        Letters => {
            pen.line(WHITE, 1.3, &[(4.8, 13.), (8., 5.8), (11.2, 13.)]);
            pen.line(WHITE, 1.1, &[(6., 10.8), (10., 10.8)]);
        }
        _ => {}
    }
}

fn make(shape: Shape, size: i32) -> Picture {
    let empty = Picture {
        info: String::new(),
        bitmap: HBITMAP::default(),
        width: 0,
        height: 0,
        alpha: true,
    };
    const PREMULTIPLIED: i32 = 0xe200b;
    unsafe {
        let Ok((picture, bits)) = Picture::blank(size, size) else {
            return empty;
        };
        let (mut image, mut graphics) = (std::ptr::null_mut(), std::ptr::null_mut());
        let stride = size * 4;
        let start = Some(bits.cast_const());
        GdipCreateBitmapFromScan0(size, size, stride, PREMULTIPLIED, start, &mut image);
        GdipGetImageGraphicsContext(image.cast(), &mut graphics);
        if !graphics.is_null() {
            GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
            GdipSetPixelOffsetMode(graphics, PixelOffsetModeHalf);
            let scale = size as f32 / 16.;
            GdipScaleWorldTransform(graphics, scale, scale, MatrixOrderPrepend);
            let pen = Pencil(graphics);
            sketch(&pen, shape);
        }
        GdipDeleteGraphics(graphics);
        GdipDisposeImage(image.cast());
        picture
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_type_is_listed_once() {
        let mut ends: Vec<_> = TYPES.iter().flat_map(|t| t.1.split(' ')).collect();
        let all = ends.len();
        ends.sort();
        ends.dedup();
        assert_eq!(ends.len(), all);
        assert_eq!(known("pdf"), Some((Pdf, "Dokument PDF")));
        assert_eq!(known("nieznany"), None);
    }
}
