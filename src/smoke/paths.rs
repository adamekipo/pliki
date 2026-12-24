// Copying the paths of several files as text.
use super::*;
use windows::Win32::System::{DataExchange::*, Memory::*};

fn pasted() -> String {
    unsafe {
        OpenClipboard(None).unwrap();
        let memory = GetClipboardData(CF_UNICODETEXT.0 as u32).unwrap();
        let place = GlobalLock(HGLOBAL(memory.0));
        let text = PCWSTR(place.cast()).to_string().unwrap();
        let _ = GlobalUnlock(HGLOBAL(memory.0));
        let _ = CloseClipboard();
        text
    }
}

#[test]
#[ignore = "wymaga EXPLORER_TEST_ROOT z test_workspace.ps1"]
fn window() -> Result<()> {
    isolated("smoke::paths::window", inside)
}

fn inside() -> Result<()> {
    let root = std::env::var("EXPLORER_TEST_ROOT").unwrap();
    let dir = format!(r"{root}\Ścieżki i spacje");
    std::fs::create_dir(&dir).unwrap();
    for name in ["a.txt", "b ż.txt", "c.txt"] {
        std::fs::write(format!(r"{dir}\{name}"), "x").unwrap();
    }
    unsafe {
        OleInitialize(None)?;
    }
    let hwnd = create(&dir)?;
    let a = app().unwrap();
    pump_until("folder", || count(&a) == 3);
    a.list().pick(&["a.txt", "b ż.txt"]);
    menu::shortcut(&a, VK_C, true, true, false);
    assert_eq!(pasted(), format!("{dir}\\a.txt\r\n{dir}\\b ż.txt"));
    println!("OK: ścieżki kilku plików, każda w swojej linii");
    a.list().pick(&[]);
    menu::shortcut(&a, VK_C, true, true, false);
    assert_eq!(pasted(), dir);
    println!("OK: bez zaznaczenia ścieżka folderu");
    std::mem::drop(a);
    finish(hwnd);
    Ok(())
}
