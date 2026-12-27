// Programs with AI agents that can open the current folder.
mod antigravity;
mod chooser;

use crate::{App, shell};
pub use chooser::Chooser;
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        Storage::Packaging::Appx::*,
        System::Registry::*,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::{HSTRING, PCWSTR, PWSTR, w},
};

enum Way {
    // The folder goes at the end of a link.
    Link(&'static str),
    // The folder is an argument of the program that opens links of this kind.
    Program,
    Project,
}
struct Agent {
    name: &'static str,
    note: &'static str,
    // The kind of links the program registers when it is installed.
    scheme: &'static str,
    way: Way,
}
const AGENTS: [Agent; 5] = [
    Agent {
        name: "Claude",
        note: "Code",
        scheme: "claude",
        way: Way::Link("claude://code/new?folder="),
    },
    Agent {
        name: "Claude",
        note: "Cowork",
        scheme: "claude",
        way: Way::Link("claude://cowork/new?folder="),
    },
    Agent {
        name: "ChatGPT",
        note: "Work",
        scheme: "codex",
        way: Way::Link("codex://threads/new?mode=work&path="),
    },
    Agent {
        name: "Antigravity",
        note: "",
        scheme: "antigravity",
        way: Way::Project,
    },
    Agent {
        name: "Antigravity IDE",
        note: "edytor",
        scheme: "antigravity-ide",
        way: Way::Program,
    },
];

fn value(key: &str, name: PCWSTR) -> Option<String> {
    let mut data = [0u16; 1024];
    let mut size = size_of_val(&data) as u32;
    unsafe {
        RegGetValueW(
            HKEY_CLASSES_ROOT,
            &HSTRING::from(key),
            name,
            RRF_RT_REG_SZ,
            None,
            Some(data.as_mut_ptr().cast()),
            Some(&mut size),
        )
        .ok()
        .ok()?;
    }
    let end = data.iter().position(|c| *c == 0)?;
    Some(String::from_utf16_lossy(&data[..end]))
}
// "C:\Programs\Name.exe" "%1"
fn program_of(command: &str) -> Option<&str> {
    command.strip_prefix('"')?.split('"').next()
}
// A folder like C:\ ends with a backslash, which would swallow the quote.
fn quoted(dir: &str) -> String {
    let end = if dir.ends_with('\\') { "\\" } else { "" };
    format!("\"{dir}{end}\"")
}
fn link(start: &str, dir: &str) -> String {
    let mut link = String::from(start);
    for byte in dir.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            link.push(byte as char);
        } else {
            link.push_str(&format!("%{byte:02X}"));
        }
    }
    link
}
#[derive(Clone, Debug)]
enum Target {
    Launch(String, String),
    Antigravity(String),
}

impl Target {
    fn resolve(self) -> Option<(String, String)> {
        match self {
            Self::Launch(file, args) => Some((file, args)),
            Self::Antigravity(dir) => Some((antigravity::open(&dir)?, String::new())),
        }
    }
}

impl Agent {
    // The file to start and its arguments, when the program is installed.
    fn command(&self, dir: &str) -> Option<Target> {
        value(self.scheme, w!("URL Protocol"))?;
        match self.way {
            Way::Link(start) => Some(Target::Launch(link(start, dir), String::new())),
            Way::Project => Some(Target::Antigravity(dir.into())),
            Way::Program => {
                let command = value(&format!(r"{}\shell\open\command", self.scheme), w!(""))?;
                let program = program_of(&command)?;
                std::path::Path::new(program)
                    .is_file()
                    .then(|| Target::Launch(program.into(), quoted(dir)))
            }
        }
    }
}

// What a program gets, and where its icon is.
#[derive(Clone)]
pub struct Found {
    pub name: &'static str,
    pub note: &'static str,
    pub scheme: &'static str,
    target: Target,
}
fn installed(dir: &str) -> Vec<Found> {
    let found = |agent: &Agent| {
        Some(Found {
            name: agent.name,
            note: agent.note,
            scheme: agent.scheme,
            target: agent.command(dir)?,
        })
    };
    AGENTS.iter().filter_map(found).collect()
}
// What Windows knows about the program that opens links of this kind.
fn about(scheme: &str, what: ASSOCSTR) -> Option<String> {
    let mut data = [0u16; 1024];
    let mut size = data.len() as u32;
    unsafe {
        AssocQueryStringW(
            ASSOCF_IS_PROTOCOL,
            what,
            &HSTRING::from(scheme),
            None,
            Some(PWSTR(data.as_mut_ptr())),
            &mut size,
        )
        .ok()
        .ok()?;
    }
    let end = data.iter().position(|c| *c == 0)?;
    Some(String::from_utf16_lossy(&data[..end]))
}
// The file of the program comes first: for programs from the Store, Windows
// draws a tiny icon on a large plate of its own color.
fn icon_place(scheme: &str) -> Option<String> {
    let file = about(scheme, ASSOCSTR_EXECUTABLE);
    if let Some(file) = file.filter(|file| std::path::Path::new(file).is_file()) {
        return Some(file);
    }
    let id = about(scheme, ASSOCSTR_APPID)?;
    store_file(&id).or_else(|| Some(format!(r"shell:AppsFolder\{id}")))
}
// The program behind an identifier like Family!Application.
fn store_file(id: &str) -> Option<String> {
    let (family, name) = id.split_once('!')?;
    let family = HSTRING::from(family);
    let (mut count, mut length) = (0, 0);
    let mut path = [0u16; 1024];
    let mut size = path.len() as u32;
    unsafe {
        let _ = GetPackagesByPackageFamily(&family, &mut count, None, &mut length, None);
        let mut names = vec![PWSTR::null(); count as usize];
        let mut text = vec![0u16; length as usize];
        GetPackagesByPackageFamily(
            &family,
            &mut count,
            Some(names.as_mut_ptr()),
            &mut length,
            Some(PWSTR(text.as_mut_ptr())),
        )
        .ok()
        .ok()?;
        let full = PCWSTR(names.first()?.0);
        GetPackagePathByFullName(full, &mut size, Some(PWSTR(path.as_mut_ptr())))
            .ok()
            .ok()?;
    }
    let end = path.iter().position(|c| *c == 0)?;
    let folder = std::path::PathBuf::from(String::from_utf16_lossy(&path[..end]));
    let manifest = std::fs::read_to_string(folder.join("AppxManifest.xml")).ok()?;
    let file = folder.join(executable(&manifest, name)?.replace('/', r"\"));
    file.is_file().then(|| file.to_string_lossy().into_owned())
}
fn executable<'a>(manifest: &'a str, name: &str) -> Option<&'a str> {
    let id = format!("Id=\"{name}\"");
    manifest
        .split("<Application ")
        .skip(1)
        .filter_map(|part| part.split('>').next())
        .find(|part| part.contains(&id))?
        .split_once("Executable=\"")?
        .1
        .split('"')
        .next()
}
#[test]
fn finds_the_file_in_a_manifest() {
    let text = r#"<Applications><Application Id="Other" Executable="b.exe"><X/></Application>
        <Application Id="App" Executable="app\A.exe" EntryPoint="x"></Application>"#;
    assert_eq!(executable(text, "App"), Some(r"app\A.exe"));
    assert_eq!(executable(text, "None"), None);
}
// Read larger and made smaller here, which keeps the edges smooth.
fn icon(scheme: &str, size: i32) -> Option<HBITMAP> {
    let place = icon_place(scheme)?;
    let large = size * FINER;
    let picture = unsafe {
        let item: IShellItemImageFactory =
            SHCreateItemFromParsingName(&HSTRING::from(place), None).ok()?;
        let area = SIZE {
            cx: large,
            cy: large,
        };
        item.GetImage(area, SIIGBF_ICONONLY).ok()?
    };
    let mut info = header(large);
    let mut pixels = vec![0u32; (large * large) as usize];
    let lines = unsafe {
        let dc = CreateCompatibleDC(None);
        let place = Some(pixels.as_mut_ptr().cast());
        let lines = GetDIBits(
            dc,
            picture,
            0,
            large as u32,
            place,
            &mut info,
            DIB_RGB_COLORS,
        );
        let _ = DeleteDC(dc);
        let _ = DeleteObject(picture.into());
        lines
    };
    if lines != large {
        return None;
    }
    let small = smaller(&pixels, size);
    let mut bits = std::ptr::null_mut();
    unsafe {
        let info = header(size);
        let made = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        std::ptr::copy_nonoverlapping(small.as_ptr(), bits.cast(), small.len());
        Some(made)
    }
}
const FINER: i32 = 4;
fn header(size: i32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size,
            biHeight: -size,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    }
}
// Averages squares of pixels into colors multiplied by their opacity.
fn smaller(pixels: &[u32], size: i32) -> Vec<u32> {
    let channel = |pixel: u32, n: i32| pixel >> (8 * n) & 0xff;
    // Some programs give plain colors, others already multiplied ones.
    let plain = pixels
        .iter()
        .any(|p| (0..3).any(|n| channel(*p, n) > channel(*p, 3)));
    let opaque = pixels.iter().all(|p| channel(*p, 3) == 0);
    // Square icons get round corners, like the others.
    let last = (size * FINER) as usize - 1;
    let corners = [0, last, pixels.len() - 1 - last, pixels.len() - 1];
    let square = opaque || corners.iter().all(|i| channel(pixels[*i], 3) == 255);
    let radius = size as f32 * 0.22;
    let all = RECT {
        left: 0,
        top: 0,
        right: size,
        bottom: size,
    };
    let mut out = Vec::with_capacity((size * size) as usize);
    for y in 0..size {
        for x in 0..size {
            let mut sum = [0f32; 4];
            for i in 0..FINER * FINER {
                let (left, top) = (x * FINER + i % FINER, y * FINER + i / FINER);
                let pixel = pixels[(top * size * FINER + left) as usize];
                let alpha = if opaque { 255 } else { channel(pixel, 3) } as f32;
                let part = if plain && !opaque { alpha / 255. } else { 1. };
                for (n, sum) in sum.iter_mut().enumerate().take(3) {
                    *sum += channel(pixel, n as i32) as f32 * part;
                }
                sum[3] += alpha;
            }
            let away = chooser::distance(x as f32 + 0.5, y as f32 + 0.5, &all, radius);
            let cover = if square {
                (0.5 - away).clamp(0., 1.)
            } else {
                1.
            };
            let mut made = 0;
            for (n, sum) in sum.iter().enumerate() {
                let value = sum * cover / (FINER * FINER) as f32;
                made |= (value.round() as u32).min(255) << (8 * n);
            }
            out.push(made);
        }
    }
    out
}
#[test]
fn icons_get_smaller() {
    let count = (2 * FINER * 2 * FINER) as usize;
    // Plain red at half opacity ends up multiplied, multiplied red stays.
    assert_eq!(smaller(&vec![0x80ff0000; count], 2), [0x80800000; 4]);
    assert_eq!(smaller(&vec![0x80800000; count], 2), [0x80800000; 4]);
    // Without any opacity the picture is whole, and gets round corners.
    let whole = smaller(&vec![0x00ff0000; (20 * FINER * 20 * FINER) as usize], 20);
    assert_eq!((whole[0] >> 24, whole[210]), (0, 0xffff0000));
}

impl App {
    // Gets the icons ready before the press, only for installed programs.
    pub fn expect_agents(&self) {
        let known = |scheme: &&str| value(scheme, w!("URL Protocol")).is_some();
        let _ = self.load_icons(AGENTS.iter().map(|agent| agent.scheme).filter(known));
    }
    // One program opens at once, more of them are listed under the button.
    pub fn show_agents(&self, button: usize) {
        let dir = self.list().path();
        if !std::path::Path::new(&dir).is_absolute() {
            return;
        }
        let mut found = installed(&dir);
        match found.len() {
            0 => {
                unsafe {
                    MessageBoxW(
                        Some(self.hwnd),
                        w!(
                            "Nie znaleziono aplikacji Claude, ChatGPT ani Antigravity.\n\nZainstaluj jedną z nich, a ten przycisk otworzy w niej bieżący folder."
                        ),
                        w!("Pliki"),
                        MB_OK | MB_ICONINFORMATION,
                    );
                }
                self.focus_list();
            }
            1 => {
                self.start_agent(found.remove(0));
                self.focus_list();
            }
            _ => self.show_chooser(button, found),
        }
    }
    fn start_agent(&self, agent: Found) {
        #[cfg(test)]
        {
            self.agents
                .started
                .replace(agent.target.resolve().map(|(file, args)| file + &args));
        }
        #[cfg(not(test))]
        {
            let window = self.hwnd.0 as usize;
            std::thread::spawn(move || {
                let _com = shell::Com::new();
                let hwnd = HWND(window as *mut _);
                if let Some((file, args)) = agent.target.resolve() {
                    crate::launch(hwnd, &file, &args, "");
                } else {
                    let answer = unsafe {
                        MessageBoxW(
                            Some(hwnd),
                            w!(
                                "Nie udało się wskazać jednego projektu dla tego folderu. W Antigravity dodaj folder do projektu lub wybierz projekt ręcznie.\n\nOtworzyć Antigravity?"
                            ),
                            w!("Pliki — Antigravity"),
                            MB_YESNO | MB_ICONINFORMATION,
                        )
                    };
                    if answer == IDYES {
                        crate::launch(hwnd, "antigravity://open", "", "");
                    }
                }
            });
        }
    }
}

#[test]
fn folders_reach_the_programs_whole() {
    assert_eq!(
        link(
            "codex://threads/new?mode=work&path=",
            r"C:\Zdjęcia & #1+2 100%"
        ),
        "codex://threads/new?mode=work&path=C%3A%5CZdj%C4%99cia%20%26%20%231%2B2%20100%25"
    );
    assert_eq!(quoted(r"C:\Dwa słowa"), r#""C:\Dwa słowa""#);
    assert_eq!(quoted(r"C:\"), r#""C:\\""#);
    assert_eq!(
        program_of(r#""C:\Dwa słowa\A.exe" "--open-url" "%1""#),
        Some(r"C:\Dwa słowa\A.exe")
    );
    assert_eq!(program_of("A.exe %1"), None);
}
// Lists what this computer has, starts nothing.
#[test]
#[ignore]
fn installed_agents() {
    let _com = shell::Com::new();
    for agent in &AGENTS {
        let command = agent.command(r"C:\Dwa słowa");
        let start = std::time::Instant::now();
        let icon = icon(agent.scheme, 20).is_some();
        println!(
            "INFO {}: {command:?}, ikona {icon} {:?}, {:?}",
            agent.name,
            start.elapsed(),
            icon_place(agent.scheme)
        );
    }
}
#[cfg(test)]
impl App {
    // The list with made-up programs, whatever the computer has.
    pub fn test_agents(&self, button: usize, files: &[&'static str]) {
        let row = |name: &&'static str| Found {
            name,
            note: "",
            scheme: name,
            target: Target::Launch(name.to_string(), String::new()),
        };
        self.show_chooser(button, files.iter().map(row).collect());
    }
}
