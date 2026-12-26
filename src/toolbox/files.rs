use super::*;
use image::{DynamicImage, ImageFormat, ImageReader};
use std::{
    collections::HashSet,
    io::Write,
    os::windows::{fs::MetadataExt, process::CommandExt},
    process::Command,
};
use windows::Win32::{
    Graphics::Gdi::*,
    System::{DataExchange::*, Ole::CF_BITMAP},
};

fn temp(parent: &Path, ext: &str) -> io::Result<PathBuf> {
    let id = unsafe { windows::Win32::System::Com::CoCreateGuid() }.map_err(io::Error::other)?;
    Ok(parent.join(format!("{id:?}.{ext}")))
}
struct Temporary(PathBuf);
impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
// MoveFileEx without REPLACE_EXISTING protects against a destination created during processing.
fn publish(tmp: &Path, target: &Path) -> io::Result<()> {
    if crate::copy::rename(&tmp.to_string_lossy(), &target.to_string_lossy()) {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "Nie można zapisać {}. Sprawdź nazwę i uprawnienia.",
            target.display()
        )))
    }
}
fn write_new(target: &Path, bytes: &[u8]) -> io::Result<()> {
    let temp = Temporary(temp(target.parent().unwrap(), "tmp")?);
    fs::File::create_new(&temp.0)?.write_all(bytes)?;
    publish(&temp.0, target)
}

pub(super) fn paste(target: &Path) -> io::Result<()> {
    // Copy pixels while the clipboard is locked, then release it before encoding.
    let mut opened = false;
    for _ in 0..10 {
        if unsafe { OpenClipboard(None) }.is_ok() {
            opened = true;
            break;
        }
        thread::sleep(std::time::Duration::from_millis(8));
    }
    if !opened {
        return Err(io::Error::other("Schowek jest zajęty"));
    }
    let pixels = (|| unsafe {
        let bitmap = HBITMAP(
            GetClipboardData(CF_BITMAP.0 as u32)
                .map_err(io::Error::other)?
                .0,
        );
        let mut b = BITMAP::default();
        if GetObjectW(
            bitmap.into(),
            size_of::<BITMAP>() as i32,
            Some((&mut b as *mut BITMAP).cast()),
        ) == 0
            || b.bmWidth <= 0
            || b.bmHeight <= 0
            || i64::from(b.bmWidth) * i64::from(b.bmHeight) > 100_000_000
        {
            return Err(io::Error::other("Nieprawidłowy rozmiar obrazu"));
        }
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: b.bmWidth,
                biHeight: -b.bmHeight,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut data = vec![0u8; (b.bmWidth * b.bmHeight * 4) as usize];
        let dc = GetDC(None);
        let lines = GetDIBits(
            dc,
            bitmap,
            0,
            b.bmHeight as u32,
            Some(data.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, dc);
        if lines != b.bmHeight {
            return Err(io::Error::other("Nie udało się odczytać obrazu"));
        }
        Ok((b.bmWidth as u32, b.bmHeight as u32, data))
    })();
    unsafe {
        let _ = CloseClipboard();
    }
    let (w, h, mut data) = pixels?;
    let opaque = data.as_chunks::<4>().0.iter().all(|p| p[3] == 0);
    for p in data.as_chunks_mut::<4>().0 {
        p.swap(0, 2);
        if opaque {
            p[3] = 255;
        }
    }
    let img = DynamicImage::ImageRgba8(image::RgbaImage::from_raw(w, h, data).unwrap());
    write_new(target, &encode(&img, "png", 0)?)
}

fn encode(img: &DynamicImage, format: &str, limit: u64) -> io::Result<Vec<u8>> {
    if format == "webp" {
        for step in 0..7 {
            let smaller;
            let source = if step >= 3 {
                let d = step - 1;
                smaller = img.thumbnail((img.width() / d).max(1), (img.height() / d).max(1));
                &smaller
            } else {
                img
            };
            let rgba = source.to_rgba8();
            let encoder = webp::Encoder::from_rgba(&rgba, rgba.width(), rgba.height());
            let bytes = encoder
                .encode_simple(
                    false,
                    if limit == 0 {
                        95.
                    } else {
                        90. - step as f32 * 12.
                    },
                )
                .map_err(|_| io::Error::other("Błąd kodowania WebP"))?;
            if limit == 0 || bytes.len() as u64 <= limit {
                return Ok(bytes.to_vec());
            }
        }
        return Err(io::Error::other("Nie udało się osiągnąć limitu obrazu"));
    }
    let mut data = io::Cursor::new(Vec::new());
    if format == "jpg" {
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut data, 95)
            .encode_image(&img.to_rgb8())
            .map_err(io::Error::other)?;
    } else {
        img.write_to(&mut data, ImageFormat::Png)
            .map_err(io::Error::other)?;
    }
    Ok(data.into_inner())
}

fn external(name: &str, args: &[&str]) -> io::Result<String> {
    let file = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .filter(|p| p.is_absolute())
        .map(|p| p.join(name))
        .find(|p| p.is_file())
        .ok_or_else(|| io::Error::other(format!("Brak {name} w PATH")))?;
    let output = Command::new(file)
        .args(args)
        .creation_flags(0x08000000)
        .output()?;
    if !output.status.success() {
        return Err(io::Error::other(
            String::from_utf8_lossy(&output.stderr).into_owned(),
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}
pub(super) fn movie(p: &str) -> bool {
    matches!(
        p.rsplit('.')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str(),
        "mp4" | "avi" | "m4v" | "mov" | "mkv" | "wmv" | "webm"
    )
}
fn transcode(p: &str, target: &Path, format: &str, limit: u64) -> io::Result<()> {
    let duration = if format == "mp4" {
        external(
            "ffprobe.exe",
            &[
                "-v",
                "error",
                "-show_entries",
                "format=duration",
                "-of",
                "csv=p=0",
                p,
            ],
        )?
        .parse::<f64>()
        .map_err(io::Error::other)?
    } else {
        1.
    };
    if !duration.is_finite() || duration <= 0. {
        return Err(io::Error::other("Brak długości filmu"));
    }
    for step in 0..7 {
        let tmp = Temporary(temp(target.parent().unwrap(), format)?);
        let mut args = vec![
            "-v",
            "error",
            "-nostdin",
            "-n",
            "-protocol_whitelist",
            "file",
            "-i",
            p,
            "-map_metadata",
            "-1",
        ];
        let rate;
        if format == "mp4" {
            let bitrate = limit as f64 * 8. / duration * 0.82f64.powi(step) * 0.93 - 96000.;
            if bitrate < 30000. {
                break;
            }
            rate = (bitrate as u64).to_string();
            args.extend([
                "-vf",
                "scale=trunc(iw/2)*2:trunc(ih/2)*2",
                "-pix_fmt",
                "yuv420p",
                "-c:v",
                "libx264",
                "-preset",
                "fast",
                "-b:v",
                &rate,
                "-c:a",
                "aac",
                "-b:a",
                "96k",
            ]);
        } else {
            args.extend([
                "-frames:v",
                "1",
                "-c:v",
                "libaom-av1",
                "-still-picture",
                "1",
                "-cpu-used",
                "6",
            ]);
        }
        let path = tmp.0.to_string_lossy();
        args.push(&path);
        external("ffmpeg.exe", &args)?;
        let size = fs::metadata(&tmp.0)?.len();
        if size > 0 && (limit == 0 || size <= limit) {
            return publish(&tmp.0, target);
        }
    }
    Err(io::Error::other(format!(
        "Nie udało się osiągnąć limitu dla {p}"
    )))
}
pub(super) fn convert(paths: &[String], format: &str, limit: u64) -> io::Result<()> {
    for p in paths {
        let path = Path::new(p);
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let label = if limit > 0 { "mniejszy" } else { "kopia" };
        let out = path.with_file_name(format!("{stem} - {label}.{format}"));
        if out.try_exists()? {
            return Err(io::Error::other(format!(
                "Plik już istnieje: {}",
                out.display()
            )));
        }
        if matches!(format, "avif" | "mp4") {
            transcode(p, &out, format, limit)?;
            continue;
        }
        let decoded = if p.to_ascii_lowercase().ends_with(".avif") {
            let temp = Temporary(temp(out.parent().unwrap(), "png")?);
            external(
                "ffmpeg.exe",
                &[
                    "-v",
                    "error",
                    "-nostdin",
                    "-n",
                    "-protocol_whitelist",
                    "file",
                    "-i",
                    p,
                    "-frames:v",
                    "1",
                    &temp.0.to_string_lossy(),
                ],
            )?;
            image::open(&temp.0).map_err(io::Error::other)?
        } else {
            use image::ImageDecoder;
            let mut decoder = ImageReader::open(path)?
                .with_guessed_format()?
                .into_decoder()
                .map_err(io::Error::other)?;
            let orientation = decoder.orientation().ok();
            let mut img = DynamicImage::from_decoder(decoder).map_err(io::Error::other)?;
            if let Some(o) = orientation {
                img.apply_orientation(o);
            }
            img
        };
        write_new(&out, &encode(&decoded, format, limit)?)?;
    }
    Ok(())
}

pub(super) fn seven_zip() -> Option<PathBuf> {
    ["ProgramFiles", "ProgramFiles(x86)"]
        .into_iter()
        .filter_map(std::env::var_os)
        .map(|r| PathBuf::from(r).join(r"7-Zip\7z.exe"))
        .find(|p| p.is_file())
}

pub(super) fn zip(paths: &[String], out: &Path, flat: bool) -> io::Result<()> {
    let program = seven_zip().ok_or_else(|| io::Error::other("Brak 7-Zip"))?;
    if out.try_exists()? {
        return Err(io::Error::other("Archiwum już istnieje"));
    }
    let manifest = Temporary(temp(&std::env::temp_dir(), "txt")?);
    let archive = Temporary(temp(
        out.parent()
            .ok_or_else(|| io::Error::other("Nieprawidłowy cel"))?,
        "zip",
    )?);
    let mut seen = HashSet::new();
    let mut lines = String::new();
    for path in paths {
        let root = PathBuf::from(path);
        if !root.is_absolute() || root.file_name().is_none() {
            return Err(io::Error::other("Wybierz folder zamiast dysku"));
        }
        if !flat && root.is_dir() {
            let prefix = format!("{}\\", path.trim_end_matches('\\').to_lowercase());
            if [&manifest.0, &archive.0]
                .iter()
                .any(|f| f.to_string_lossy().to_lowercase().starts_with(&prefix))
            {
                return Err(io::Error::other(
                    "Katalog docelowy lub tymczasowy znajduje się w pakowanym folderze",
                ));
            }
        }
        let mut stack = vec![root.clone()];
        while let Some(p) = stack.pop() {
            let m = fs::symlink_metadata(&p)?;
            if m.file_attributes() & 0x400 != 0 {
                return Err(io::Error::other(format!("Dowiązanie: {}", p.display())));
            }
            if m.is_dir() {
                for child in fs::read_dir(&p)? {
                    stack.push(child?.path());
                }
            }
            if if flat { m.is_dir() } else { p != root } {
                continue;
            }
            let name = p.file_name().unwrap_or_default().to_string_lossy();
            if !seen.insert(name.to_lowercase()) {
                return Err(io::Error::other(format!("Powtórzona nazwa w ZIP: {name}")));
            }
            lines.push_str(&p.to_string_lossy());
            lines.push('\n');
        }
    }
    if lines.is_empty() {
        return Err(io::Error::other("Brak plików do spakowania"));
    }
    fs::File::create_new(&manifest.0)?.write_all(lines.as_bytes())?;
    let output = Command::new(program)
        .args([
            "a",
            "-tzip",
            "-mcu=on",
            "-bso0",
            "-scsUTF-8",
            "-spd",
            "-sccUTF-8",
        ])
        .arg(&archive.0)
        .arg(format!("@{}", manifest.0.display()))
        .creation_flags(0x08000000)
        .output()?;
    if !output.status.success() {
        return Err(io::Error::other(format!(
            "7-Zip: {}",
            String::from_utf8_lossy(&output.stderr)
        )));
    }
    publish(&archive.0, out)
}
