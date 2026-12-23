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
        let has_length = || unsafe {
            let manager: IColumnManager = a.browser.inner.GetCurrentView()?;
            let n = manager.GetColumnCount(CM_ENUM_VISIBLE)?;
            let mut keys = vec![PROPERTYKEY::default(); n as usize];
            manager.GetColumns(CM_ENUM_VISIBLE, &mut keys)?;
            Result::Ok(
                keys.contains(&windows::Win32::Storage::EnhancedStorage::PKEY_Media_Duration),
            )
        };
        assert!(!has_length()?, "bez plików multimedialnych");
        let media = std::path::Path::new(&root).join("Nagrania");
        std::fs::create_dir(&media).unwrap();
        std::fs::write(media.join("test.MP3"), "").unwrap();
        let media = media.display().to_string();
        a.browser.open(&media)?;
        pump_until("length column", || {
            at(&media) && has_length().unwrap_or(false)
        });
        a.browser.open(&root)?;
        pump_until("root again", || at(&root) && count(&a).unwrap_or(0) >= 5);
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
        pump_until("saved visit", || {
            places::recent().iter().any(|r| r.path == empty && r.folder)
        });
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

// Timings of the UI thread. Every blocked millisecond here is felt by the user.
#[test]
#[ignore = "pomiar, wymaga EXPLORER_TEST_ROOT z test_workspace.ps1 -Large"]
fn speed() -> Result<()> {
    let root = std::env::var("EXPLORER_TEST_ROOT").unwrap();
    let empty = format!(r"{root}\Pusty folder");
    let large = format!(r"{root}\5000 plikow");
    let project = std::env::current_dir().unwrap().display().to_string();
    let median = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        (v[v.len() / 2], v[v.len() - 1])
    };
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.;
    unsafe {
        OleInitialize(None)?;
    }
    let start = Instant::now();
    let hwnd = create(PC)?;
    println!("create {:.1} ms", ms(start));
    let a = app().unwrap();
    pump_until("computer", || !text(a.edit).is_empty());
    println!("start do pierwszego widoku {:.1} ms", ms(start));
    let settle = |time: u64| {
        let t = Instant::now();
        pump_until("settle", || t.elapsed() > Duration::from_millis(time));
    };
    settle(900);
    for path in [&root, &empty, &project, &large] {
        let (mut call, mut total, mut block) = (vec![], vec![], vec![]);
        for _ in 0..7 {
            a.browser.open(if path == &root { &empty } else { &root })?;
            settle(150);
            let t = Instant::now();
            a.browser.open(path)?;
            call.push(ms(t));
            // The longest single message is the longest freeze.
            let mut worst = 0f64;
            while text(a.edit) != *path || t.elapsed() < Duration::from_millis(700) {
                let mut msg = MSG::default();
                if unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
                    let one = Instant::now();
                    dispatch(&msg);
                    worst = worst.max(ms(one));
                    if text(a.edit) == *path && total.len() < call.len() {
                        total.push(ms(t));
                    }
                } else {
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
            block.push(worst);
        }
        println!(
            "{:14} open {:6.1?}  gotowe {:6.1?}  najdluzsza blokada {:6.1?}",
            places::label(path),
            median(call),
            median(total),
            median(block)
        );
    }
    let bench = |name: &str, run: &dyn Fn()| {
        let v = (0..15)
            .map(|_| {
                let t = Instant::now();
                run();
                ms(t)
            })
            .collect();
        println!("  {name:22} {:.2?} ms (mediana, max)", median(v));
    };
    a.browser.open(&project)?;
    settle(900);
    bench("zapis historii", &|| a.recorder.later(&project));
    bench("address", &|| a.address());
    bench("sidebar.mark", &|| a.sidebar.mark(&project));
    bench("show_duration", &|| {
        let _ = a.browser.show_duration();
    });
    bench("menu::attach", &|| menu::attach(&a.browser.view().unwrap()));
    bench("layout", &|| a.layout());
    let redraw = |h: HWND| unsafe {
        let _ = RedrawWindow(
            Some(h),
            None,
            None,
            RDW_INVALIDATE | RDW_UPDATENOW | RDW_NOCHILDREN,
        );
    };
    bench("rysowanie okna", &|| redraw(hwnd));
    bench("rysowanie drzewa", &|| redraw(a.sidebar.hwnd));
    bench("rysowanie przycisku", &|| redraw(a.button(DETAILS)));
    let wide = Cell::new(0);
    bench("zmiana rozmiaru", &|| unsafe {
        wide.set(wide.get() ^ 40);
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            1000 + wide.get(),
            700,
            SWP_NOMOVE | SWP_NOZORDER,
        );
        let _ = RedrawWindow(Some(hwnd), None, None, RDW_UPDATENOW | RDW_ALLCHILDREN);
    });
    bench("odczyt Ostatnich (watek)", &|| {
        places::recent();
    });
    drop(a);
    unsafe {
        SendMessageW(hwnd, WM_CLOSE, None, None);
        OleUninitialize();
    }
    Ok(())
}

// What the eye sees: samples the pixels of the list after opening a folder.
// Reports when the first content appears and when the picture stops changing.
#[test]
#[ignore = "pomiar, foldery w EXPLORER_SPEED_DIRS rozdzielone znakiem |"]
fn visible() -> Result<()> {
    let dirs = std::env::var("EXPLORER_SPEED_DIRS").unwrap();
    unsafe {
        OleInitialize(None)?;
    }
    let hwnd = create(PC)?;
    let a = app().unwrap();
    pump_until("computer", || !text(a.edit).is_empty());
    let pixels = || unsafe {
        let pane = App::pane(hwnd, a.dpi);
        let (w, h) = (pane.right - pane.left, pane.bottom - pane.top);
        let source = GetDC(Some(hwnd));
        let dc = CreateCompatibleDC(Some(source));
        let bitmap = CreateCompatibleBitmap(source, w, h);
        let old = SelectObject(dc, bitmap.into());
        let _ = BitBlt(dc, 0, 0, w, h, Some(source), pane.left, pane.top, SRCCOPY);
        let mut data = vec![0u32; (w * h) as usize];
        GetBitmapBits(bitmap, w * h * 4, data.as_mut_ptr().cast());
        SelectObject(dc, old);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(dc);
        ReleaseDC(Some(hwnd), source);
        data
    };
    for path in dirs.split('|') {
        for round in 1..=3 {
            a.browser.open(PC)?;
            let t = Instant::now();
            pump_until("pause", || t.elapsed() > Duration::from_millis(900));
            let t = Instant::now();
            a.browser.open(path)?;
            let (mut last, mut changes) = (pixels(), Vec::new());
            let mut worst = Duration::ZERO;
            while t.elapsed() < Duration::from_millis(2500) {
                let mut msg = MSG::default();
                let one = Instant::now();
                while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
                    dispatch(&msg);
                    if one.elapsed() > Duration::from_millis(8) {
                        break;
                    }
                }
                worst = worst.max(one.elapsed());
                let now = pixels();
                if now != last {
                    changes.push(t.elapsed().as_millis());
                    last = now;
                }
                std::thread::sleep(Duration::from_millis(3));
            }
            let mut mode = FOLDERVIEWMODE::default();
            let mut size = 0;
            unsafe {
                a.browser
                    .folder()?
                    .GetViewModeAndIconSize(&mut mode, &mut size)?;
            }
            println!(
                "{} #{round}: pozycji {:?}, blokada {worst:.0?}, zmiany obrazu po ms {changes:?}",
                places::label(path),
                count(&a),
            );
        }
        unsafe {
            let manager: IColumnManager = a.browser.inner.GetCurrentView()?;
            let n = manager.GetColumnCount(CM_ENUM_VISIBLE)?;
            let mut keys = vec![PROPERTYKEY::default(); n as usize];
            manager.GetColumns(CM_ENUM_VISIBLE, &mut keys)?;
            let names = keys.iter().map(|key| {
                let mut info = CM_COLUMNINFO {
                    cbSize: size_of::<CM_COLUMNINFO>() as u32,
                    dwMask: CM_MASK_NAME.0 as u32,
                    ..Default::default()
                };
                let _ = manager.GetColumnInfo(key, &mut info);
                let name = info.wszName;
                String::from_utf16_lossy(&name[..name.iter().position(|c| *c == 0).unwrap_or(0)])
            });
            println!("  kolumny: {:?}", names.collect::<Vec<_>>());
        }
    }
    drop(a);
    unsafe {
        SendMessageW(hwnd, WM_CLOSE, None, None);
        OleUninitialize();
    }
    Ok(())
}

// Lower bound for a list of our own: read, sort, fill a virtual list and paint.
#[test]
#[ignore = "pomiar, foldery w EXPLORER_SPEED_DIRS rozdzielone znakiem |"]
fn own_list() -> Result<()> {
    use std::os::windows::fs::MetadataExt;
    let dirs = std::env::var("EXPLORER_SPEED_DIRS").unwrap();
    unsafe {
        InitCommonControls();
        let list = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            WC_LISTVIEWW,
            None,
            WS_POPUP | WS_VISIBLE | WINDOW_STYLE(LVS_REPORT | LVS_OWNERDATA),
            100,
            100,
            820,
            580,
            None,
            None,
            None,
            None,
        )?;
        for path in dirs.split('|') {
            let mut times = Vec::new();
            for _ in 0..9 {
                let t = Instant::now();
                let mut rows: Vec<_> = std::fs::read_dir(path)
                    .unwrap()
                    .flatten()
                    .filter_map(|e| {
                        let m = e.metadata().ok()?;
                        let name = HSTRING::from(e.file_name().as_os_str());
                        Some((!m.is_dir(), name, m.file_size(), m.last_write_time()))
                    })
                    .collect();
                let read = t.elapsed();
                rows.sort_by(|a, b| {
                    a.0.cmp(&b.0)
                        .then_with(|| StrCmpLogicalW(&a.1, &b.1).cmp(&0))
                });
                let sorted = t.elapsed();
                SendMessageW(list, LVM_SETITEMCOUNT, Some(WPARAM(rows.len())), None);
                let _ = RedrawWindow(Some(list), None, None, RDW_INVALIDATE | RDW_UPDATENOW);
                times.push((read, sorted, t.elapsed(), rows.len()));
            }
            times.sort_by_key(|t| t.2);
            println!(
                "{path}: odczyt, sortowanie, obraz (mediana) {:.1?}",
                times[4]
            );
        }
        let _ = DestroyWindow(list);
    }
    Ok(())
}
