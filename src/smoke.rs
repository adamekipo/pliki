use super::*;
use std::time::{Duration, Instant};

fn pump_until(label: &str, mut ready: impl FnMut() -> bool) {
    let start = Instant::now();
    loop {
        let mut msg = MSG::default();
        for _ in 0..64 {
            if !unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
                break;
            }
            assert_ne!(msg.message, WM_QUIT);
            dispatch(&msg);
        }
        if ready() {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(8), "timeout: {label}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn name(item: IShellItem) -> Result<String> {
    unsafe {
        item.GetDisplayName(SIGDN_FILESYSPATH)
            .map(shell::take_string)
    }
}

fn count(app: &App) -> Option<i32> {
    unsafe { app.browser.folder().ok()?.ItemCount(SVGIO_ALLVIEW).ok() }
}

fn selected(app: &App) -> Result<String> {
    unsafe { name(app.browser.folder()?.GetSelection(false)?.GetItemAt(0)?) }
}

#[test]
#[ignore = "wymaga pulpitu Windows i EXPLORER_TEST_ROOT z test_workspace.ps1 -Large"]
fn navigation() -> Result<()> {
    let root = std::env::var("EXPLORER_TEST_ROOT").unwrap();
    let empty = format!(r"{root}\Pusty folder");
    let large = format!(r"{root}\5000 plikow");
    assert!(
        std::path::Path::new(&root)
            .join(".explorer-test-workspace")
            .is_file()
    );
    unsafe {
        OleInitialize(None)?;
    }
    let hwnd = create(PC)?;
    {
        let a = app().unwrap();
        let at = |path: &str| text(a.edit) == path;
        pump_until("computer", || !text(a.edit).is_empty());
        check_window(&a)?;
        let drive = std::path::Path::new(&root)
            .ancestors()
            .last()
            .unwrap()
            .to_str()
            .unwrap();
        a.sidebar.mark(drive);
        assert_eq!(a.sidebar.selected().as_deref(), Some(drive));
        let key = |hwnd, code: VIRTUAL_KEY| MSG {
            hwnd,
            message: WM_KEYDOWN,
            wParam: WPARAM(code.0 as usize),
            ..Default::default()
        };
        assert!(a.keyboard(&key(a.sidebar.hwnd, VK_RETURN)));
        pump_until("drive", || at(drive));
        let opened = Instant::now();
        unsafe {
            SetWindowTextW(a.edit, &HSTRING::from(&root))?;
        }
        assert!(a.keyboard(&key(a.edit, VK_RETURN)));
        pump_until("root", || at(&root) && count(&a).unwrap_or(0) >= 5);
        println!("OK: dysk i pasek adresu {:?}", opened.elapsed());
        pump_until("tree root", || a.sidebar.expanded(&root));
        assert!(a.sidebar.expanded(drive));
        assert_eq!(a.sidebar.selected().as_deref(), Some(root.as_str()));
        a.action(PIN)?;
        assert!(a.sidebar.pinned(&root));
        assert!(a.sidebar.expanded(&root));
        assert!(places::favorites().contains(&root));
        a.action(PIN)?;
        assert!(!a.sidebar.pinned(&root));
        assert!(!places::favorites().contains(&root));
        println!("OK: dodanie i usunięcie własnego ulubionego");
        a.action(TILES)?;
        a.action(MORE)?;
        let mut mode = FOLDERVIEWMODE::default();
        let mut size = 0;
        unsafe {
            a.browser
                .folder()?
                .GetViewModeAndIconSize(&mut mode, &mut size)?;
        }
        assert!(size >= 96);
        a.action(DETAILS)?;
        unsafe {
            a.browser
                .folder()?
                .GetViewModeAndIconSize(&mut mode, &mut size)?;
        }
        assert_eq!(mode, FVM_DETAILS);
        unsafe {
            let manager: IColumnManager = a.browser.inner.GetCurrentView()?;
            let n = manager.GetColumnCount(CM_ENUM_VISIBLE)?;
            let mut keys = vec![PROPERTYKEY::default(); n as usize];
            manager.GetColumns(CM_ENUM_VISIBLE, &mut keys)?;
            assert!(keys.contains(&windows::Win32::Storage::EnhancedStorage::PKEY_Media_Duration));
        }
        println!("OK: miniatury i szczegóły");
        let folder = a.browser.folder()?;
        assert!((0..count(&a).unwrap()).any(|i| unsafe {
            folder
                .GetItem(i)
                .and_then(name)
                .is_ok_and(|s| s.ends_with("Zażółć plik.txt"))
        }));
        drop(folder);
        a.browser.open(&empty)?;
        pump_until("empty", || at(&empty) && count(&a) == Some(0));
        assert_eq!(a.sidebar.selected().as_deref(), Some(empty.as_str()));
        assert!(a.sidebar.expanded(&root));
        check_menu(&a, 0)?;
        check_right_click(hwnd, 0)?;
        let click = |target: HWND, button: u16| -> Result<()> {
            for message in [WM_XBUTTONDOWN, WM_XBUTTONUP] {
                unsafe {
                    PostMessageW(
                        Some(target),
                        message,
                        WPARAM((button as usize) << 16),
                        LPARAM(0),
                    )?;
                }
            }
            Ok(())
        };
        click(unsafe { GetFocus() }, XBUTTON1)?;
        pump_until("mouse back", || {
            at(&root) && selected(&a).ok().as_ref() == Some(&empty)
        });
        click(a.sidebar.hwnd, XBUTTON2)?;
        pump_until("mouse forward", || at(&empty) && count(&a) == Some(0));
        println!("OK: boczne przyciski myszy na liście i w drzewie");
        assert!(a.keyboard(&key(unsafe { GetFocus() }, VK_BACK)));
        pump_until("restore", || {
            at(&root) && selected(&a).ok().as_ref() == Some(&empty)
        });
        println!("OK: nazwa Unicode, pusty folder, zaznaczenie po powrocie");
        assert_eq!(a.sidebar.selected().as_deref(), Some(root.as_str()));
        check_menu(&a, 1)?;
        check_right_click(hwnd, 1)?;
        println!("OK: drzewo i menu dla tła i zaznaczenia");
        for i in 1..=3 {
            let start = Instant::now();
            a.browser.open(&large)?;
            pump_until("first item", || {
                at(&large)
                    && a.browser
                        .folder()
                        .and_then(|v| unsafe { v.GetItem(0) })
                        .and_then(name)
                        .is_ok_and(|s| s.starts_with(&large))
            });
            println!("{i}: pierwsza nazwa w widoku {:?}", start.elapsed());
            pump_until("5000", || count(&a) == Some(5000));
            unsafe {
                let button = GetDlgItem(Some(hwnd), UP as i32)?;
                SendMessageW(button, BM_CLICK, None, None);
            }
            pump_until("return", || {
                at(&root) && selected(&a).ok().as_ref() == Some(&large)
            });
        }
        a.browser.open(&large)?;
        pump_until("enter large", || at(&large));
        a.action(UP)?;
        pump_until("back", || at(&root));
        a.browser.open(&empty)?;
        let start = Instant::now();
        pump_until("late results", || {
            start.elapsed() > Duration::from_millis(750)
        });
        assert!(at(&empty));
        assert_eq!(count(&a), Some(0));
        assert_eq!(a.sidebar.selected().as_deref(), Some(empty.as_str()));
        println!("OK: szybki powrót i zmiana folderu");
        let doc = format!(r"{root}\Zażółć plik.txt");
        let recent = places::windows_recent().unwrap();
        std::fs::create_dir_all(&recent).unwrap();
        unsafe {
            use windows::{Win32::System::Com::*, core::Interface};
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.SetPath(&HSTRING::from(&doc))?;
            let persist: IPersistFile = link.cast()?;
            persist.Save(&HSTRING::from(recent.join("test.lnk").as_os_str()), true)?;
        }
        a.sidebar.mark(sidebar::RECENT);
        a.open_selected();
        pump_until("ostatnie", || {
            a.recent.selected() == Some((doc.clone(), false))
        });
        assert_eq!(text(a.edit), sidebar::RECENT);
        assert!(places::recent().iter().any(|r| r.path == empty && r.folder));
        a.action(BACK)?;
        assert!(at(&empty));
        println!("OK: skrót Windows i lokalne foldery w Ostatnich");
        let base = std::path::Path::new(&root).join("Cel");
        let first = menu::new_folder(&base).unwrap();
        let second = menu::new_folder(&base).unwrap();
        assert_ne!(first, second);
        assert!(first.is_dir() && second.is_dir());
    }
    unsafe {
        SendMessageW(hwnd, WM_CLOSE, None, None);
        OleUninitialize();
    }
    Ok(())
}

// The caption is ours, so dragging, resizing and its buttons need a check.
fn check_window(a: &App) -> Result<()> {
    let hit = |x: i32, y: i32| unsafe {
        let mut p = POINT { x, y };
        let _ = ClientToScreen(a.hwnd, &mut p);
        let l = LPARAM(((p.y as u16 as isize) << 16) | p.x as u16 as isize);
        SendMessageW(a.hwnd, WM_NCHITTEST, None, Some(l)).0 as u32
    };
    assert_eq!(hit(a.px(400), a.px(2)), HTTOP);
    assert_eq!(hit(a.px(400), a.px(25)), HTCAPTION);
    assert_eq!(hit(a.px(400), a.px(95)), HTCLIENT);
    let button = a.button(MAXIMIZE);
    unsafe {
        SendMessageW(button, WM_MOUSEMOVE, None, Some(LPARAM(0x50005)));
        assert_eq!(a.hover.get(), MAXIMIZE);
        SendMessageW(button, WM_MOUSELEAVE, None, None);
        assert_eq!(a.hover.get(), 0);
        for zoomed in [true, false] {
            SendMessageW(button, BM_CLICK, None, None);
            pump_until("maximize", || IsZoomed(a.hwnd).as_bool() == zoomed);
        }
    }
    println!("OK: pasek tytułu, najechanie, maksymalizacja i przywrócenie");
    Ok(())
}

// Exercise the actual view procedure in the test folders without moving
// the user's pointer. The test build stops before TrackPopupMenu.
fn check_right_click(parent: HWND, expected: i32) -> Result<()> {
    use std::sync::atomic::Ordering;
    unsafe extern "system" fn cancel(hwnd: HWND, _: u32, _: usize, _: u32) {
        unsafe {
            let _ = EndMenu();
            let _ = KillTimer(Some(hwnd), 99);
        }
    }
    unsafe {
        let list = GetFocus();
        let mut class = [0; 64];
        let n = GetClassNameW(list, &mut class);
        println!(
            "Kontrolka listy: {}",
            String::from_utf16_lossy(&class[..n as usize])
        );
        assert!(IsChild(parent, list).as_bool());
        menu::OPENED.store(-1, Ordering::Relaxed);
        SetTimer(Some(parent), 99, 1200, Some(cancel));
        let point = LPARAM(50 << 16 | 76);
        PostMessageW(Some(list), WM_RBUTTONDOWN, WPARAM(2), point)?;
        PostMessageW(Some(list), WM_RBUTTONUP, WPARAM(0), point)?;
        let start = Instant::now();
        pump_until("right click", || {
            menu::OPENED.load(Ordering::Relaxed) >= 0 || start.elapsed() > Duration::from_secs(2)
        });
        let _ = KillTimer(Some(parent), 99);
        assert_eq!(
            menu::OPENED.load(Ordering::Relaxed),
            expected,
            "WM_RBUTTONUP did not reach our handler"
        );
    }
    Ok(())
}

fn check_menu(a: &App, count: i32) -> Result<()> {
    use std::sync::atomic::Ordering;
    let view = unsafe { a.browser.view()?.GetWindow()? };
    menu::OPENED.store(-1, Ordering::Relaxed);
    unsafe {
        SendMessageW(
            view,
            WM_CONTEXTMENU,
            Some(WPARAM(view.0 as usize)),
            Some(LPARAM(-1)),
        );
    }
    assert_eq!(menu::OPENED.load(Ordering::Relaxed), count);
    Ok(())
}
