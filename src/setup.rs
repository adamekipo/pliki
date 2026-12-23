// Installing, updating and removing. The program is its own installer: it
// copies itself for the current user, so it needs no administrator rights.
use crate::{places, shell};
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant, SystemTime},
};
use windows::{
    Win32::{
        Foundation::*,
        System::{Com::*, LibraryLoader::GetModuleHandleW, Registry::*},
        UI::{Controls::*, Shell::*},
    },
    core::{BOOL, Error, HSTRING, Interface, PCWSTR, Result, w},
};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const EXE: &str = "Pliki.exe";
const LINK: &str = "Pliki.lnk";
const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Pliki";
const OWN: &str = r"Software\Pliki";
// Values that were there before us, put back when we go.
const BACKUP: &str = r"Software\Pliki\Backup";
// Real folders and drives. The Recycle Bin, Control Panel and other places
// without a path stay with Windows. The last one is Win+E.
const CLASSES: [(&str, &str); 3] = [
    (r"Software\Classes\Directory\shell", "open"),
    (r"Software\Classes\Drive\shell", "open"),
    (
        r"Software\Classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell",
        "opennewwindow",
    ),
];

fn failed(e: io::Error) -> Error {
    Error::new(E_FAIL, e.to_string())
}

pub struct Setup {
    pub dir: PathBuf,
    pub menu: PathBuf,
}
impl Setup {
    pub fn new() -> Option<Self> {
        Some(Self {
            dir: Path::new(&places::known(&FOLDERID_UserProgramFiles)?).join("Pliki"),
            menu: places::known(&FOLDERID_Programs)?.into(),
        })
    }
    fn exe(&self) -> PathBuf {
        self.dir.join(EXE)
    }
    fn command(&self, verb: &str) -> String {
        let exe = self.exe().display().to_string();
        match verb {
            "open" => format!("\"{exe}\" \"%1\""),
            _ => format!("\"{exe}\""),
        }
    }

    pub fn version(&self) -> Option<String> {
        self.exe()
            .is_file()
            .then(|| get(UNINSTALL, "DisplayVersion"))?
    }
    pub fn is_default(&self) -> bool {
        CLASSES
            .iter()
            .all(|(shell, verb)| self.claimed(shell, verb))
    }
    fn claimed(&self, shell: &str, verb: &str) -> bool {
        get(&format!(r"{shell}\{verb}\command"), "") == Some(self.command(verb))
    }

    pub fn install(&self, source: &Path, default: bool) -> Result<()> {
        if !places::same(&source.to_string_lossy(), &self.exe().to_string_lossy()) {
            self.replace(source).map_err(failed)?;
        }
        self.shortcut()?;
        let exe = self.exe().display().to_string();
        for (name, value) in [
            ("DisplayName", "Pliki".to_string()),
            ("DisplayVersion", VERSION.to_string()),
            ("DisplayIcon", exe.clone()),
            ("Publisher", "Projekt własny".to_string()),
            ("InstallLocation", self.dir.display().to_string()),
            ("ModifyPath", format!("\"{exe}\" --install")),
            ("UninstallString", format!("\"{exe}\" --uninstall")),
        ] {
            set(UNINSTALL, name, &value)?;
        }
        let size = fs::metadata(self.exe()).map_err(failed)?.len() / 1024;
        number(UNINSTALL, "EstimatedSize", size as u32)?;
        number(UNINSTALL, "NoRepair", 1)?;
        if default {
            self.claim()?;
        } else {
            self.release()?;
        }
        refresh();
        Ok(())
    }

    // Running windows keep the old file, which Windows lets us rename. A copy
    // that breaks halfway never takes the place of a working program.
    fn replace(&self, source: &Path) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        let (exe, new) = (self.exe(), self.dir.join("Pliki.new"));
        let data = fs::read(source)?;
        fs::write(&new, &data)?;
        if fs::read(&new)? != data {
            return Err(io::Error::other("Zapisany plik różni się od oryginału."));
        }
        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default();
        let old = self.dir.join(format!("Pliki.{}.old", now.as_millis()));
        let had = exe.exists();
        if had {
            fs::rename(&exe, &old)?;
        }
        if let Err(e) = fs::rename(&new, &exe) {
            if had {
                let _ = fs::rename(&old, &exe);
            }
            return Err(e);
        }
        sweep(&self.dir);
        Ok(())
    }

    fn shortcut(&self) -> Result<()> {
        unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.SetPath(&HSTRING::from(self.exe().as_os_str()))?;
            link.SetDescription(w!("Eksplorator plików"))?;
            fs::create_dir_all(&self.menu).map_err(failed)?;
            let file: IPersistFile = link.cast()?;
            file.Save(&HSTRING::from(self.menu.join(LINK).as_os_str()), true)
        }
    }

    fn claim(&self) -> Result<()> {
        for (shell, verb) in CLASSES {
            let command = format!(r"{shell}\{verb}\command");
            if !self.claimed(shell, verb) {
                keep(&command, "")?;
                keep(&command, "DelegateExecute")?;
                keep(shell, "")?;
            }
            set(&command, "", &self.command(verb))?;
            // Hides the handler of Windows Explorer, which would go first.
            set(&command, "DelegateExecute", "")?;
            if verb == "open" {
                set(shell, "", verb)?;
            }
        }
        Ok(())
    }
    pub fn release(&self) -> Result<()> {
        for (shell, verb) in CLASSES {
            // Another program may have taken over since. Leave that alone.
            if !self.claimed(shell, verb) {
                continue;
            }
            let command = format!(r"{shell}\{verb}\command");
            restore(&command, "")?;
            restore(&command, "DelegateExecute")?;
            if verb == "open" && get(shell, "").as_deref() == Some(verb) {
                restore(shell, "")?;
            }
            prune(&command);
        }
        Ok(())
    }

    // Everything except the program file, which is running right now.
    pub fn uninstall(&self) -> Result<()> {
        self.release()?;
        let _ = fs::remove_file(self.menu.join(LINK));
        remove_tree(UNINSTALL);
        remove_tree(OWN);
        refresh();
        Ok(())
    }
    pub fn erase(&self) -> io::Result<()> {
        sweep(&self.dir);
        let _ = fs::remove_file(self.dir.join("Pliki.new"));
        match fs::remove_file(self.exe()) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        // Only an empty folder goes away, never files of someone else.
        let _ = fs::remove_dir(&self.dir);
        Ok(())
    }
}

// Versions replaced while their windows were still open.
fn sweep(dir: &Path) {
    for file in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = file.file_name().to_string_lossy().into_owned();
        if name.starts_with("Pliki.") && name.ends_with(".old") {
            let _ = fs::remove_file(file.path());
        }
    }
}
pub fn sweep_later() {
    std::thread::spawn(|| {
        if let Some(dir) = std::env::current_exe()
            .ok()
            .as_deref()
            .and_then(Path::parent)
        {
            sweep(dir);
        }
    });
}

fn get(key: &str, name: &str) -> Option<String> {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let mut size = 0;
    unsafe {
        let user = HKEY_CURRENT_USER;
        let flags = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND;
        RegGetValueW(user, &key, &name, flags, None, None, Some(&mut size))
            .ok()
            .ok()?;
        let mut data = vec![0u16; size as usize / 2 + 1];
        size = data.len() as u32 * 2;
        let target = Some(data.as_mut_ptr().cast());
        RegGetValueW(user, &key, &name, flags, None, target, Some(&mut size))
            .ok()
            .ok()?;
        let end = data.iter().position(|c| *c == 0).unwrap_or(data.len());
        Some(String::from_utf16_lossy(&data[..end]))
    }
}
fn write(key: &str, name: &str, kind: REG_VALUE_TYPE, data: &[u8]) -> Result<()> {
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(key),
            &HSTRING::from(name),
            kind.0,
            Some(data.as_ptr().cast()),
            data.len() as u32,
        )
        .ok()
    }
}
fn set(key: &str, name: &str, value: &str) -> Result<()> {
    let data: Vec<u8> = value
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    write(key, name, REG_SZ, &data)
}
fn number(key: &str, name: &str, value: u32) -> Result<()> {
    write(key, name, REG_DWORD, &value.to_le_bytes())
}
fn delete(key: &str, name: &str) {
    unsafe {
        let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name));
    }
}
fn remove_tree(key: &str) {
    unsafe {
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(key));
    }
}

fn keep(key: &str, name: &str) -> Result<()> {
    let note = format!("{key}|{name}");
    match get(key, name) {
        Some(old) => set(BACKUP, &note, &old),
        None => {
            delete(BACKUP, &note);
            Ok(())
        }
    }
}
fn restore(key: &str, name: &str) -> Result<()> {
    let note = format!("{key}|{name}");
    match get(BACKUP, &note) {
        Some(old) => {
            set(key, name, &old)?;
            delete(BACKUP, &note);
        }
        None => delete(key, name),
    }
    Ok(())
}
// Removes keys that are left empty, from the innermost one up.
fn prune(key: &str) {
    let mut key = key;
    while key.len() > r"Software\Classes".len() {
        let name = HSTRING::from(key);
        let (mut keys, mut values) = (0, 0);
        unsafe {
            let mut open = HKEY::default();
            let user = HKEY_CURRENT_USER;
            if RegOpenKeyExW(user, &name, None, KEY_READ, &mut open).is_err() {
                return;
            }
            let (keys_out, values_out) = (Some(&raw mut keys), Some(&raw mut values));
            let info = RegQueryInfoKeyW(
                open, None, None, None, keys_out, None, None, values_out, None, None, None, None,
            );
            let _ = RegCloseKey(open);
            if info.is_err() || keys + values > 0 || RegDeleteKeyW(user, &name).is_err() {
                return;
            }
        }
        let Some((above, _)) = key.rsplit_once('\\') else {
            return;
        };
        key = above;
    }
}
fn refresh() {
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) }
}

// The pressed button, counted from zero, and the state of the checkbox.
fn ask(head: &str, body: &str, buttons: &[&str], check: Option<(&str, bool)>) -> (usize, bool) {
    let texts: Vec<_> = buttons.iter().map(|text| HSTRING::from(*text)).collect();
    let list: Vec<_> = (100..)
        .zip(&texts)
        .map(|(id, text)| TASKDIALOG_BUTTON {
            nButtonID: id,
            pszButtonText: PCWSTR(text.as_ptr()),
        })
        .collect();
    let (head, body) = (HSTRING::from(head), HSTRING::from(body));
    let check_text = HSTRING::from(check.map_or("", |(text, _)| text));
    let mut flags = TDF_ALLOW_DIALOG_CANCELLATION | TDF_SIZE_TO_CONTENT;
    if let Some((_, true)) = check {
        flags |= TDF_VERIFICATION_FLAG_CHECKED;
    }
    let mut config = TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        hInstance: unsafe { GetModuleHandleW(None) }.unwrap_or_default().into(),
        dwFlags: flags,
        pszWindowTitle: w!("Pliki"),
        pszMainInstruction: PCWSTR(head.as_ptr()),
        pszContent: PCWSTR(body.as_ptr()),
        cButtons: list.len() as u32,
        pButtons: list.as_ptr(),
        nDefaultButton: 100,
        Anonymous1: TASKDIALOGCONFIG_0 {
            pszMainIcon: PCWSTR(1 as _),
        },
        ..Default::default()
    };
    if check.is_some() {
        config.pszVerificationText = PCWSTR(check_text.as_ptr());
    }
    let (mut pressed, mut checked) = (0, BOOL(0));
    unsafe {
        let _ = TaskDialogIndirect(&config, Some(&mut pressed), None, Some(&mut checked));
    }
    ((pressed - 100).max(-1) as usize, checked.as_bool())
}
fn trouble(head: &str, error: &Error) {
    ask(head, &error.message(), &["Zamknij"], None);
}

fn parts(version: &str) -> Vec<u32> {
    version.split('.').map(|n| n.parse().unwrap_or(0)).collect()
}

// Updates an installed copy without questions and keeps its settings. Tells
// the result only through the exit code.
fn update() -> Result<()> {
    let work = || {
        let setup = Setup::new()?;
        let old = setup.version()?;
        if parts(&old) > parts(VERSION) {
            return None;
        }
        let source = std::env::current_exe().ok()?;
        setup.install(&source, setup.is_default()).ok()
    };
    std::process::exit(work().is_none() as i32)
}

fn install() -> Result<()> {
    let setup = Setup::new().ok_or(Error::from(E_FAIL))?;
    let source = std::env::current_exe().map_err(failed)?;
    let old = setup.version();
    let (head, button) = match &old {
        None => (format!("Zainstalować Pliki {VERSION}?"), "Zainstaluj"),
        Some(old) if parts(old) < parts(VERSION) => (
            format!("Zaktualizować Pliki z {old} do {VERSION}?"),
            "Zaktualizuj",
        ),
        Some(old) if parts(old) > parts(VERSION) => (
            format!("Masz nowszą wersję {old}. Zastąpić ją starszą {VERSION}?"),
            "Zastąp starszą",
        ),
        Some(_) => (format!("Pliki {VERSION} są już zainstalowane"), "Zapisz"),
    };
    let body = "Program instaluje się tylko dla Twojego konta, bez uprawnień administratora. \
                Ulubione i historia zostają bez zmian. Pliki odinstalujesz w Ustawieniach \
                Windows, w sekcji Aplikacje.";
    let check = "Otwieraj w Plikach foldery, dyski i skrót Win+E";
    let on = old.is_none() || setup.is_default();
    let (pressed, default) = ask(&head, body, &[button, "Anuluj"], Some((check, on)));
    if pressed != 0 {
        return Ok(());
    }
    if let Err(e) = setup.install(&source, default) {
        trouble("Nie udało się zainstalować Plików", &e);
        return Ok(());
    }
    let body = if default {
        "Foldery, dyski i Win+E otwierają się teraz w Plikach. Aby to zmienić, uruchom \
         instalator jeszcze raz i odznacz tę opcję."
    } else {
        "Pliki znajdziesz w menu Start."
    };
    let note = if old.is_some() {
        "\n\nOtwarte okna działają jeszcze w poprzedniej wersji, nowe już w tej."
    } else {
        ""
    };
    let (pressed, _) = ask(
        &format!("Pliki {VERSION} są gotowe"),
        &format!("{body}{note}"),
        &["Otwórz Pliki", "Zamknij"],
        None,
    );
    if pressed == 0 {
        Command::new(setup.exe()).spawn().map_err(failed)?;
    }
    Ok(())
}

fn uninstall() -> Result<()> {
    let setup = Setup::new().ok_or(Error::from(E_FAIL))?;
    let (pressed, all) = ask(
        "Odinstalować Pliki?",
        "Foldery, dyski i Win+E znów będą się otwierać tak jak przed instalacją. \
         Twoje pliki i foldery zostają bez zmian.",
        &["Odinstaluj", "Anuluj"],
        Some(("Usuń też ulubione i historię odwiedzin", false)),
    );
    if pressed != 0 {
        return Ok(());
    }
    if let Err(e) = setup.uninstall() {
        trouble("Nie udało się odinstalować Plików", &e);
        return Ok(());
    }
    if all {
        crate::places::remove(crate::tabs::FILE);
        places::forget();
    }
    // A running program cannot delete itself, so a copy finishes the work.
    let helper = std::env::temp_dir().join("Pliki-odinstalowanie.exe");
    let source = std::env::current_exe().map_err(failed)?;
    fs::write(&helper, fs::read(source).map_err(failed)?).map_err(failed)?;
    Command::new(helper)
        .arg("--cleanup")
        .current_dir(std::env::temp_dir())
        .spawn()
        .map_err(failed)?;
    Ok(())
}

fn cleanup() -> Result<()> {
    let setup = Setup::new().ok_or(Error::from(E_FAIL))?;
    loop {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            if setup.erase().is_ok() {
                ask("Pliki są odinstalowane", "", &["Zamknij"], None);
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let body = "Zamknij wszystkie okna Plików i spróbuj ponownie.";
        let buttons = ["Spróbuj ponownie", "Zostaw plik programu"];
        if ask("Pliki są jeszcze otwarte", body, &buttons, None).0 != 0 {
            return Ok(());
        }
    }
}

// True when the program was started to install or remove, not to show files.
pub fn handled() -> bool {
    let name = std::env::current_exe().unwrap_or_default();
    let name = places::label(&name.to_string_lossy()).to_lowercase();
    let work = match std::env::args().nth(1).as_deref() {
        Some("--uninstall") => uninstall,
        Some("--cleanup") => cleanup,
        Some("--install") => install,
        Some("--update") => update,
        None if name.contains("instalator") => install,
        _ => return false,
    };
    let _com = shell::Com::new();
    if let Err(e) = work() {
        trouble("Operacja się nie udała", &e);
    }
    true
}

#[test]
fn versions_compare_as_numbers() {
    assert!(parts("0.10.0") > parts("0.9.9"));
    assert!(parts("1.0.0") > parts("0.99.0"));
    assert_eq!(parts("0.5.0"), parts("0.5.0"));
}
