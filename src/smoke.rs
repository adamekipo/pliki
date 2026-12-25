use super::*;
use std::time::{Duration, Instant};
use windows::Win32::Storage::FileSystem::*;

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

fn count(app: &App) -> usize {
    app.list().count()
}

fn selected(app: &App) -> String {
    app.list()
        .selected()
        .first()
        .map_or(String::new(), |(p, _)| p.clone())
}

fn wait(time: u64) {
    let start = Instant::now();
    pump_until("pause", || start.elapsed() > Duration::from_millis(time));
}

mod agents;
mod changes;
mod dragging;
mod panes;
mod preview;

fn finish(hwnd: HWND) {
    unsafe {
        SendMessageW(hwnd, WM_CLOSE, None, None);
        OleUninitialize();
    }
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
        pump_until("root", || at(&root) && count(&a) >= 5);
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
        let wheel = |turn: i32, keys: usize| {
            dispatch(&MSG {
                hwnd: a.list().hwnd,
                message: WM_MOUSEWHEEL,
                wParam: WPARAM(((turn as u16 as usize) << 16) | keys),
                ..Default::default()
            })
        };
        wheel(120, 8);
        assert_eq!(a.list().zoom(), 128);
        wheel(-60, 8);
        assert_eq!(a.list().zoom(), 128, "pół kroku kółka");
        wheel(-60, 8);
        assert_eq!(a.list().zoom(), 96);
        wheel(-120, 0);
        assert_eq!(a.list().zoom(), 96, "bez Ctrl kółko przewija");
        for (key, size) in [(VK_1, 256), (VK_3, 48), (VK_4, 32), (VK_6, 0), (VK_2, 96)] {
            assert_eq!(a.zoom_key(key), Some(true));
            assert_eq!(a.list().zoom(), size);
        }
        // The button brings back the size used last.
        a.zoom_key(VK_1);
        a.action(DETAILS)?;
        assert_eq!(a.list().zoom(), 0);
        a.action(TILES)?;
        assert_eq!(a.list().zoom(), 256);
        a.action(DETAILS)?;
        assert_eq!(a.list().zoom(), 0);
        assert!(!a.list().has_length_column(), "bez plików multimedialnych");
        let media = std::path::Path::new(&root).join("Nagrania");
        std::fs::create_dir(&media).unwrap();
        std::fs::write(media.join("test.MP3"), "").unwrap();
        let media = media.display().to_string();
        a.list().open(&media);
        pump_until("length column", || {
            at(&media) && a.list().has_length_column()
        });
        a.list().open(&root);
        pump_until("root again", || at(&root) && count(&a) >= 5);
        println!("OK: miniatury i szczegóły");
        assert!(a.list().names().contains(&"Zażółć plik.txt".to_string()));
        // Another program adds and removes a file while the folder is open.
        let outside = std::path::Path::new(&root).join("Z zewnątrz.txt");
        let has = || a.list().names().contains(&"Z zewnątrz.txt".to_string());
        wait(300);
        std::fs::write(&outside, "x").unwrap();
        let start = Instant::now();
        pump_until("outside change", has);
        println!("OK: nowy plik z innego programu po {:?}", start.elapsed());
        std::fs::remove_file(&outside).unwrap();
        pump_until("outside removal", || !has());
        a.list().open(&empty);
        pump_until("empty", || at(&empty) && count(&a) == 0);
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
        pump_until("mouse back", || at(&root) && selected(&a) == empty);
        click(a.sidebar.hwnd, XBUTTON2)?;
        pump_until("mouse forward", || at(&empty) && count(&a) == 0);
        println!("OK: boczne przyciski myszy na liście i w drzewie");
        assert!(a.keyboard(&key(unsafe { GetFocus() }, VK_BACK)));
        pump_until("restore", || at(&root) && selected(&a) == empty);
        println!("OK: nazwa Unicode, pusty folder, zaznaczenie po powrocie");
        assert_eq!(a.sidebar.selected().as_deref(), Some(root.as_str()));
        check_menu(&a, 1)?;
        check_right_click(hwnd, 1)?;
        println!("OK: drzewo i menu dla tła i zaznaczenia");
        for i in 1..=3 {
            let start = Instant::now();
            a.list().open(&large);
            pump_until("first item", || at(&large) && !a.list().names().is_empty());
            println!("{i}: pierwsza nazwa w widoku {:?}", start.elapsed());
            pump_until("5000", || count(&a) == 5000);
            unsafe {
                let button = GetDlgItem(Some(hwnd), UP as i32)?;
                SendMessageW(button, BM_CLICK, None, None);
            }
            pump_until("return", || at(&root) && selected(&a) == large);
        }
        a.list().open(&large);
        pump_until("enter large", || at(&large) && count(&a) == 5000);
        // Painting calculates the places, clicking asks the control.
        for zoom in [0, 48, 96, 128, 256] {
            a.list().set_zoom(zoom);
            for step in [0, 333, 40_000, 9_000_000, -9_000_000] {
                unsafe {
                    SendMessageW(a.list().hwnd, LVM_SCROLL, None, Some(LPARAM(step)));
                }
                assert!(a.list().agrees(), "wielkość {zoom}, przewinięcie {step}");
            }
        }
        println!("OK: wyliczone miejsca zgadzają się z kontrolką");
        // A frame over the first six tiles, then over rows and past the edge.
        let say = |msg: u32, held: usize, x: i32, y: i32| unsafe {
            let at = LPARAM((y << 16 | x & 0xffff) as isize);
            SendMessageW(a.list().hwnd, msg, Some(WPARAM(held)), Some(at));
        };
        a.list().set_zoom(96);
        let (one, two) = (a.list().place(0), a.list().place(1));
        let below = a
            .list()
            .place((0..).find(|i| a.list().place(*i).top > one.top).unwrap());
        say(list::BEGIN, 0, one.left - 2, one.top + 1);
        say(WM_MOUSEMOVE, 1, two.right, below.top + 5);
        let names = |wanted: &[usize]| {
            let all = a.list().names();
            let wanted: Vec<_> = wanted.iter().map(|i| all[*i].clone()).collect();
            let chosen: Vec<_> = (a.list().selected().iter())
                .map(|(p, _)| places::label(p).to_string())
                .collect();
            assert_eq!(chosen, wanted);
        };
        let line = ((below.top - one.top) > 0)
            .then(|| (0..).position(|i| a.list().place(i).top > one.top).unwrap());
        let line = line.unwrap();
        names(&[0, 1, line, line + 1]);
        say(WM_MOUSEMOVE, 1, one.right, one.bottom);
        names(&[0]);
        say(WM_LBUTTONUP, 0, 0, 0);
        a.list().set_zoom(0);
        let row = |i: i32| a.list().place(i);
        say(list::BEGIN, 0, 300, row(2).top + 3);
        say(WM_MOUSEMOVE, 1, 340, row(4).top + 3);
        names(&[2, 3, 4]);
        say(WM_MOUSEMOVE, 1, 340, 5000);
        let before = a.list().selected().len();
        for _ in 0..5 {
            say(WM_TIMER, list::FRAME_TIMER, 0, 0);
        }
        assert!(a.list().selected().len() > before, "ramka przewija listę");
        say(WM_LBUTTONUP, 0, 0, 0);
        println!("OK: zaznaczanie własną ramką w kafelkach i na liście");
        a.action(UP)?;
        pump_until("back", || at(&root));
        a.list().open(&empty);
        let start = Instant::now();
        pump_until("late results", || {
            start.elapsed() > Duration::from_millis(750)
        });
        assert!(at(&empty));
        assert_eq!(count(&a), 0);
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
        a.sidebar.mark(RECENT);
        a.open_selected();
        pump_until("ostatnie", || {
            at(RECENT) && a.list().targets().contains(&doc)
        });
        pump_until("saved visit", || {
            places::recent().iter().any(|r| r.path == empty && r.folder)
        });
        a.action(BACK)?;
        pump_until("back from recent", || at(&empty));
        println!("OK: skrót Windows i lokalne foldery w Ostatnich");
        let base = std::path::Path::new(&root).join("Cel");
        let first = menu::new_folder(&base).unwrap();
        let second = menu::new_folder(&base).unwrap();
        assert_ne!(first, second);
        assert!(first.is_dir() && second.is_dir());
    }
    finish(hwnd);
    Ok(())
}

// The caption is ours, so dragging, resizing and its buttons need a check.
mod filter;
mod habits;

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
    let view = a.list().hwnd;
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

mod tabs;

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
            a.list().open(if path == &root { &empty } else { &root });
            settle(150);
            let t = Instant::now();
            a.list().open(path);
            call.push(ms(t));
            // The longest single message is the longest freeze.
            let mut worst = 0f64;
            while text(a.edit) != *path || t.elapsed() < Duration::from_millis(300) {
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
    a.list().open(&project);
    settle(900);
    bench("zapis historii", &|| a.recorder.later(&project));
    bench("address", &|| a.address());
    bench("sidebar.mark", &|| a.sidebar.mark(&project));
    let turn = Cell::new(false);
    bench("drzewo: inny folder", &|| {
        a.sidebar.mark(if turn.replace(!turn.get()) {
            &root
        } else {
            &project
        });
        unsafe {
            let _ = UpdateWindow(a.sidebar.hwnd);
        }
    });
    bench("rysowanie listy", &|| {
        a.list().repaint();
        unsafe {
            let _ = UpdateWindow(a.list().hwnd);
        }
    });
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
    let left = a.areas().card.left;
    let at = |x: i32| POINT { x, y: a.px(300) };
    assert!(a.press_panes(at(left - 2)));
    bench("szerokość drzewa", &|| {
        wide.set(wide.get() ^ 40);
        a.drag_border(at(left + wide.get()));
        unsafe {
            let _ = RedrawWindow(Some(hwnd), None, None, RDW_UPDATENOW | RDW_ALLCHILDREN);
        }
    });
    a.release_border();
    bench("pamięć miejsca okna", &|| {
        let _ = place::restore(hwnd);
    });
    bench("odczyt Ostatnich (watek)", &|| {
        places::recent();
    });
    a.list().open(&large);
    settle(900);
    let down = |step: isize| unsafe {
        SendMessageW(a.list().hwnd, LVM_SCROLL, None, Some(LPARAM(step)));
        let _ = UpdateWindow(a.list().hwnd);
    };
    for zoom in [0, 96, 256] {
        a.list().set_zoom(zoom);
        settle(400);
        bench(&format!("obraz, wielkość {zoom}"), &|| {
            redraw(a.list().hwnd)
        });
        bench(&format!("przewijanie, {zoom}"), &|| down(300));
    }
    a.list().set_zoom(0);
    a.list().pick(&["plik-0004.txt"]);
    settle(200);
    let row = Cell::new(3);
    bench("strzałka w dół", &|| unsafe {
        row.set(row.get() + 1);
        let key = Some(WPARAM(VK_DOWN.0 as usize));
        SendMessageW(a.list().hwnd, WM_KEYDOWN, key, Some(LPARAM(1)));
        let _ = UpdateWindow(a.list().hwnd);
    });
    bench("F2: pole gotowe", &|| a.list().rename());
    bench("litera w polu", &|| unsafe {
        let letter = Some(WPARAM('x' as usize));
        SendMessageW(a.list().hwnd, WM_CHAR, letter, Some(LPARAM(1)));
    });
    let new = a.list().edited().unwrap();
    let t = Instant::now();
    a.list().end_edit(true);
    while !a.list().names().contains(&new) {
        let mut msg = MSG::default();
        if unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            dispatch(&msg);
        }
    }
    println!("  Enter: nowa nazwa na dysku i na liście {:.2} ms", ms(t));
    std::mem::drop(a);
    finish(hwnd);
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
            a.list().open(PC);
            let t = Instant::now();
            pump_until("pause", || t.elapsed() > Duration::from_millis(400));
            let (mut last, mut changes) = (pixels(), Vec::new());
            let t = Instant::now();
            a.list().open(path);
            let mut worst = Duration::ZERO;
            while t.elapsed() < Duration::from_millis(1200) {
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
                    changes.push((t.elapsed().as_micros() / 100) as f64 / 10.);
                    last = now;
                }
                std::thread::sleep(Duration::from_millis(3));
            }
            println!(
                "{} #{round}: pozycji {:?}, blokada {worst:.0?}, zmiany obrazu po ms {changes:?}",
                places::label(path),
                count(&a),
            );
        }
    }
    std::mem::drop(a);
    finish(hwnd);
    Ok(())
}

// File operations run on a separate window station. It has its own clipboard,
// so the user's clipboard and screen stay untouched.
#[test]
#[ignore = "wymaga EXPLORER_TEST_ROOT z test_workspace.ps1"]
fn operations() -> Result<()> {
    isolated("smoke::operations", operations_inside)
}

mod paths;

fn isolated(test: &str, inside: fn() -> Result<()>) -> Result<()> {
    use windows::Win32::System::{StationsAndDesktops::*, Threading::*};
    if std::env::var_os("EXPLORER_TEST_STATION").is_some() {
        return inside();
    }
    unsafe {
        let own = GetProcessWindowStation()?;
        // Windows picks the name, because only administrators may do it.
        let station = CreateWindowStationW(None, 0, 0x37f, None)?;
        let mut name = [0u16; 128];
        GetUserObjectInformationW(
            HANDLE(station.0),
            UOI_NAME,
            Some(name.as_mut_ptr().cast()),
            256,
            None,
        )?;
        let name = PCWSTR(name.as_ptr()).to_string().unwrap();
        SetProcessWindowStation(station)?;
        let desktop = CreateDesktopW(
            w!("Default"),
            None,
            None,
            DESKTOP_CONTROL_FLAGS(0),
            0x1ff,
            None,
        )?;
        SetProcessWindowStation(own)?;
        std::env::set_var("EXPLORER_TEST_STATION", "1");
        let program = std::env::current_exe().unwrap();
        let line = format!("\"{}\" {test} --ignored --nocapture", program.display());
        let mut line: Vec<u16> = line.encode_utf16().chain([0]).collect();
        let mut place: Vec<u16> = format!("{name}\\Default")
            .encode_utf16()
            .chain([0])
            .collect();
        let start = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            lpDesktop: PWSTR(place.as_mut_ptr()),
            ..Default::default()
        };
        let mut process = PROCESS_INFORMATION::default();
        CreateProcessW(
            None,
            Some(PWSTR(line.as_mut_ptr())),
            None,
            None,
            true,
            PROCESS_CREATION_FLAGS(0),
            None,
            None,
            &start,
            &mut process,
        )?;
        let waited = WaitForSingleObject(process.hProcess, 40_000);
        let mut code = 1;
        if waited != WAIT_OBJECT_0 {
            let _ = TerminateProcess(process.hProcess, 1);
            WaitForSingleObject(process.hProcess, 5_000);
        }
        GetExitCodeProcess(process.hProcess, &mut code)?;
        let _ = CloseDesktop(desktop);
        assert_eq!(code, 0, "operacje w osobnej stacji okien");
    }
    Ok(())
}

mod jump;

fn operations_inside() -> Result<()> {
    use std::{fs, path::Path};
    let root = std::env::var("EXPLORER_TEST_ROOT").unwrap();
    let base = Path::new(&root).join("Operacje");
    let (from, to) = (base.join("Skąd"), base.join("Dokąd"));
    fs::create_dir_all(&from).unwrap();
    fs::create_dir_all(&to).unwrap();
    for name in ["a.txt", "b.txt", "c.tar.gz", "Zażółć.md"] {
        fs::write(from.join(name), name).unwrap();
    }
    unsafe {
        OleInitialize(None)?;
    }
    let from_text = from.display().to_string();
    let to_text = to.display().to_string();
    let hwnd = create(&from_text)?;
    let a = app().unwrap();
    pump_until("from", || a.list().path() == from_text && count(&a) == 4);
    let press = |key, ctrl, shift| {
        // Files show up a moment before the operation ends.
        let t = Instant::now();
        pump_until("previous job", || !a.jobs.busy());
        if t.elapsed() > Duration::from_millis(5) {
            println!("   czekanie na koniec operacji {:?}", t.elapsed());
        }
        assert!(menu::shortcut(&a, key, ctrl, shift, false));
    };
    let names = || a.list().names();

    a.list().pick(&["b.txt"]);
    menu::rename(hwnd, &selected(&a), "nowa nazwa.txt")?;
    a.list().want(vec!["nowa nazwa.txt".into()], false);
    pump_until("renamed", || selected(&a).ends_with("nowa nazwa.txt"));
    assert_eq!(fs::read(from.join("nowa nazwa.txt")).unwrap(), b"b.txt");
    assert!(!from.join("b.txt").exists());
    println!("OK: zmiana nazwy i zaznaczenie po niej");

    // The same rename through the editor of the control.
    a.list().pick(&["nowa nazwa.txt"]);
    let start = Instant::now();
    press(VK_F2, false, false);
    println!("   pole z nazwą po F2 {:?}", start.elapsed());
    unsafe {
        let edit = a.list().hwnd;
        assert_eq!(a.list().edited().unwrap(), "nowa nazwa.txt");
        wait(100);
        // Only the name is selected, so typing keeps the extension.
        SendMessageW(edit, WM_CHAR, Some(WPARAM('b' as usize)), Some(LPARAM(1)));
        assert_eq!(a.list().edited().unwrap(), "b.txt");
        PostMessageW(
            Some(edit),
            WM_KEYDOWN,
            WPARAM(VK_RETURN.0 as usize),
            LPARAM(0),
        )?;
    }
    let start = Instant::now();
    pump_until("edited", || selected(&a).ends_with("b.txt"));
    println!("   nowa nazwa na liście {:?}", start.elapsed());
    press(VK_Z, true, false);
    pump_until("undone", || names().contains(&"nowa nazwa.txt".into()));
    menu::rename(
        hwnd,
        &from.join("nowa nazwa.txt").display().to_string(),
        "b.txt",
    )?;
    a.list().refresh();
    println!("OK: Ctrl+Z cofa zmianę nazwy");
    a.list().pick(&["a.txt"]);
    wait(200);
    a.list().pick(&["a.txt"]);
    press(VK_F2, false, false);
    unsafe {
        let edit = a.list().hwnd;
        SendMessageW(edit, WM_CHAR, Some(WPARAM('x' as usize)), Some(LPARAM(1)));
        PostMessageW(
            Some(edit),
            WM_KEYDOWN,
            WPARAM(VK_ESCAPE.0 as usize),
            LPARAM(0),
        )?;
    }
    wait(300);
    assert!(from.join("a.txt").exists());
    println!("OK: zmiana nazwy w miejscu (F2, Enter, Escape)");

    // The field keeps to itself, away from the shortcuts of the list.
    a.list().pick(&["a.txt"]);
    press(VK_F2, false, false);
    let tap = |key, ctrl, shift| assert_eq!(a.list().edit_key(key, ctrl, false, shift), Some(true));
    let say = |letters: &str| {
        for unit in letters.encode_utf16() {
            unsafe {
                let unit = Some(WPARAM(unit as usize));
                SendMessageW(a.list().hwnd, WM_CHAR, unit, Some(LPARAM(1)));
            }
        }
    };
    let name = |wanted: &str| assert_eq!(a.list().edited().as_deref(), Some(wanted));
    tap(VK_HOME, false, false);
    say("Łąka: 😀");
    name("Łąka 😀a.txt");
    tap(VK_LEFT, false, true);
    tap(VK_X, true, false);
    name("Łąka a.txt");
    tap(VK_END, false, false);
    tap(VK_V, true, false);
    name("Łąka a.txt😀");
    tap(VK_BACK, false, false);
    name("Łąka a.txt");
    tap(VK_Z, true, false);
    name("Łąka a.txt😀");
    tap(VK_A, true, false);
    tap(VK_DELETE, false, false);
    name("");
    assert_eq!(a.list().edit_key(VK_A, true, true, false), Some(false));
    unsafe {
        // Up would choose another file.
        SendMessageW(
            a.list().hwnd,
            WM_KEYDOWN,
            Some(WPARAM(VK_DOWN.0 as usize)),
            None,
        );
    }
    assert!(selected(&a).ends_with("a.txt"));
    // Nothing to change without a name, and a click elsewhere ends it.
    unsafe {
        let corner = Some(LPARAM(0x7000_0000 | 5));
        SendMessageW(a.list().hwnd, WM_MBUTTONDOWN, None, corner);
    }
    assert!(!a.list().editing());
    wait(100);
    assert!(from.join("a.txt").exists());
    println!("OK: własne pole: pisanie, zaznaczanie, schowek, cofanie, klik obok");

    let start = Instant::now();
    a.list().select_all();
    press(VK_C, true, false);
    println!("   kopiowanie 4 do schowka {:?}", start.elapsed());
    a.list().open(&to_text);
    pump_until("to", || a.list().path() == to_text && count(&a) == 0);
    press(VK_V, true, false);
    pump_until("pasted", || count(&a) == 4);
    assert_eq!(fs::read_dir(&from).unwrap().count(), 4);
    assert_eq!(
        fs::read(to.join("Zażółć.md")).unwrap(),
        "Zażółć.md".as_bytes()
    );
    println!("OK: Ctrl+C i Ctrl+V");

    press(VK_Z, true, false);
    pump_until("copy undone", || count(&a) == 0);
    assert_eq!(fs::read_dir(&from).unwrap().count(), 4);
    press(VK_V, true, false);
    pump_until("pasted again", || count(&a) == 4);
    println!("OK: Ctrl+Z cofa kopiowanie");

    menu::remove(&a, &[to.join("a.txt").display().to_string()], true, false)?;
    pump_until("erased", || {
        count(&a) == 3 && !names().contains(&"a.txt".into())
    });
    println!("OK: trwałe usunięcie jednego pliku");

    a.list().open(&from_text);
    pump_until("from again", || {
        a.list().path() == from_text && count(&a) == 4
    });
    a.list().pick(&["a.txt"]);
    press(VK_X, true, false);
    a.list().open(&to_text);
    pump_until("to again", || a.list().path() == to_text);
    press(VK_V, true, false);
    pump_until("moved", || count(&a) == 4 && !from.join("a.txt").exists());
    println!("OK: Ctrl+X i Ctrl+V");
    press(VK_Z, true, false);
    pump_until("move undone", || {
        count(&a) == 3 && from.join("a.txt").exists()
    });
    fs::rename(from.join("a.txt"), to.join("a.txt")).unwrap();
    a.list().refresh();
    println!("OK: Ctrl+Z cofa przenoszenie");

    press(VK_N, true, true);
    pump_until("new folder", || {
        selected(&a).ends_with("Nowy folder") && a.list().editing()
    });
    a.list().end_edit(false);
    println!("OK: nowy folder z edycją nazwy");

    // Dropping uses the Shell target of the folder, as a real drag does.
    unsafe {
        let data = shell::data(&[from.join("c.tar.gz").display().to_string()])?;
        let inside = to.join("Nowy folder").display().to_string();
        let target: IDropTarget = shell::background(&inside, hwnd)?;
        let keys = windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS(9);
        let mut effect = DROPEFFECT_COPY;
        target.DragEnter(&data, keys, POINTL::default(), &mut effect)?;
        effect = DROPEFFECT_COPY;
        target.Drop(&data, keys, POINTL::default(), &mut effect)?;
        pump_until("dropped", || {
            to.join("Nowy folder").join("c.tar.gz").exists()
        });
    }
    println!("OK: upuszczenie na folder");
    undo_cases(&a, &base)?;

    a.list().open(&from_text);
    pump_until("before leaving", || a.list().path() == from_text);

    // The folder on screen disappears together with its content.
    menu::remove(&a, std::slice::from_ref(&from_text), true, false)?;
    a.list().refresh();
    pump_until("nearest folder", || {
        a.list().path() == base.display().to_string()
    });
    println!("OK: wyjście z usuniętego folderu");

    // Closing the window must not cut copying short.
    let big = base.join("Duży");
    fs::create_dir(&big).unwrap();
    for i in 0..1000 {
        fs::write(big.join(format!("{i}.txt")), "x").unwrap();
    }
    let paths = vec![big.display().to_string()];
    a.jobs.start(
        hwnd,
        jobs::Job::Copy {
            paths,
            dir: to_text,
        },
        0,
    );
    std::mem::drop(a);
    let start = Instant::now();
    unsafe {
        SendMessageW(hwnd, WM_CLOSE, None, None);
        assert!(IsWindow(Some(hwnd)).as_bool() && !IsWindowVisible(hwnd).as_bool());
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            assert!(start.elapsed() < Duration::from_secs(15));
            dispatch(&msg);
        }
        assert!(!IsWindow(Some(hwnd)).as_bool());
        OleUninitialize();
    }
    assert_eq!(fs::read_dir(to.join("Duży")).unwrap().count(), 1000);
    println!(
        "OK: zamknięcie okna czeka na koniec kopiowania {:?}",
        start.elapsed()
    );
    Ok(())
}

// Cases that could lose somebody's files.
fn undo_cases(a: &App, base: &std::path::Path) -> Result<()> {
    use crate::jobs::{Job, Step};
    use std::fs;
    let (hwnd, text) = (a.hwnd, |p: &std::path::Path| {
        p.display().to_string().replace('/', r"\")
    });
    let read = |p: &std::path::Path| fs::read_to_string(p).unwrap_or_default();
    let run = |job| {
        a.jobs.start(hwnd, job, 0);
        pump_until("job", || !a.jobs.busy());
    };
    // Nothing here may open a message box, so look at the record directly.
    let undo = || {
        let record = a.jobs.last().unwrap();
        let done = jobs::perform(hwnd, Job::Undo(record), 0);
        println!("   cofnięte: {:?}", done.result);
        (done.result.err().map(|e| e.message()), done.record)
    };
    let (src, dst) = (base.join("Źródło"), base.join("Cel"));
    fs::create_dir_all(src.join("Album/w środku")).unwrap();
    fs::write(src.join("Album/nowy.txt"), "nowy").unwrap();
    fs::write(src.join("Album/wspólny.txt"), "ze źródła").unwrap();
    fs::write(src.join("Album/w środku/x.txt"), "x").unwrap();
    fs::create_dir_all(dst.join("Album")).unwrap();
    fs::write(dst.join("Album/stary.txt"), "stary").unwrap();
    fs::write(dst.join("Album/wspólny.txt"), "z celu").unwrap();

    let copy = || Job::Copy {
        paths: vec![text(&src.join("Album"))],
        dir: text(&dst),
    };
    run(copy());
    assert_eq!(read(&dst.join("Album/w środku/x.txt")), "x");
    assert_eq!(read(&dst.join("Album/wspólny.txt")), "ze źródła");
    let (message, rest) = undo();
    assert!(message.unwrap().contains("zastąpionych") && rest.is_none());
    assert_eq!(read(&dst.join("Album/stary.txt")), "stary");
    assert!(dst.join("Album/wspólny.txt").exists());
    assert!(!dst.join("Album/nowy.txt").exists() && !dst.join("Album/w środku").exists());
    println!("OK: cofnięcie kopii do istniejącego folderu zostawia stare pliki");

    run(Job::Move {
        paths: vec![text(&src.join("Album"))],
        dir: text(&dst),
    });
    assert!(!src.join("Album").exists());
    undo();
    assert_eq!(read(&src.join("Album/nowy.txt")), "nowy");
    assert_eq!(read(&src.join("Album/w środku/x.txt")), "x");
    assert_eq!(read(&dst.join("Album/stary.txt")), "stary");
    println!("OK: cofnięcie przeniesienia do istniejącego folderu");

    // Next to the original, a copy gets its own name and only it goes away.
    let one = src.join("Album/nowy.txt");
    run(Job::Copy {
        paths: vec![text(&one)],
        dir: text(&src.join("Album")),
    });
    assert_eq!(fs::read_dir(src.join("Album")).unwrap().count(), 4);
    assert_eq!(undo().0, None);
    assert_eq!(fs::read_dir(src.join("Album")).unwrap().count(), 3);
    assert_eq!(read(&one), "nowy");
    println!("OK: kopia obok oryginału i jej cofnięcie");

    // Deleted folder and file return, together with a missing parent.
    let delete = |path: &std::path::Path| Job::Delete {
        paths: vec![text(path)],
        permanent: false,
    };
    run(delete(&src.join("Album/w środku")));
    run(delete(&one));
    run(delete(&src));
    assert!(!src.exists());
    let record = a.jobs.last().unwrap();
    let Step::Recycled { bin, .. } = &record.steps[0] else {
        panic!("brak wpisu o Koszu");
    };
    let bin = std::path::PathBuf::from(bin);
    let twin = bin.with_file_name(places::label(&text(&bin)).replacen("$R", "$I", 1));
    assert!(bin.exists() && twin.exists());
    a.jobs.remember(record);
    assert_eq!(undo().0, None);
    assert!(!bin.exists() && !twin.exists());
    assert_eq!(undo().0, None);
    assert_eq!(undo().0, None);
    assert_eq!(read(&one), "nowy");
    assert_eq!(read(&src.join("Album/w środku/x.txt")), "x");
    println!("OK: cofnięcie trzech usunięć po kolei");

    // A newer file under the old name must survive, and the undo can be retried.
    run(delete(&one));
    fs::write(&one, "nowszy").unwrap();
    let (message, rest) = undo();
    assert!(message.unwrap().contains("już tam jest"));
    assert_eq!(read(&one), "nowszy");
    fs::remove_file(&one).unwrap();
    a.jobs.remember(rest.unwrap());
    assert_eq!(undo().0, None);
    assert_eq!(read(&one), "nowy");
    println!("OK: cofnięcie usunięcia nie nadpisuje nowszego pliku");

    run(Job::Delete {
        paths: vec![text(&one)],
        permanent: true,
    });
    assert!(undo().0.unwrap().contains("na stałe"));

    // Another drive, where moving means copying and deleting.
    let far = std::path::PathBuf::from(std::env::var("LOCALAPPDATA").unwrap())
        .join(format!("pliki-test-{}", std::process::id()));
    fs::create_dir(&far).unwrap();
    run(Job::Move {
        paths: vec![text(&src.join("Album"))],
        dir: text(&far),
    });
    let there = read(&far.join("Album/w środku/x.txt")) == "x" && !src.join("Album").exists();
    let message = undo().0;
    let back = read(&src.join("Album/w środku/x.txt")) == "x";
    let clean = fs::read_dir(&far).unwrap().count() == 0;
    let _ = fs::remove_dir(&far);
    assert!(there && back && clean, "{there} {back} {clean} {message:?}");
    println!("OK: przeniesienie na inny dysk i cofnięcie");

    // A drop from our own list and from a program that waits for the end.
    let x = src.join("Album/w środku/x.txt");
    let data = shell::data(&[text(&x)])?;
    assert!(crate::drop::take(&data, &text(&dst), DROPEFFECT_MOVE));
    pump_until("dropped", || !a.jobs.busy());
    assert!(dst.join("x.txt").exists() && !x.exists());
    assert_eq!(undo().0, None);
    assert_eq!(read(&x), "x");
    println!("OK: cofnięcie przeciągnięcia");
    Ok(())
}

// Copying without Windows: content, attributes, collisions and undoing.
#[test]
#[ignore = "wymaga EXPLORER_TEST_ROOT z test_workspace.ps1"]
fn copying() -> Result<()> {
    use crate::jobs::{Job, Step};
    use std::fs;
    let root = std::path::PathBuf::from(std::env::var("EXPLORER_TEST_ROOT").unwrap());
    unsafe {
        OleInitialize(None)?;
    }
    let text = |p: &std::path::Path| p.display().to_string();
    let attributes = |p: &std::path::Path| {
        use std::os::windows::fs::MetadataExt;
        // Windows marks every copy as not archived yet.
        fs::metadata(p).unwrap().file_attributes() | FILE_ATTRIBUTE_ARCHIVE.0
    };
    let (src, dst) = (root.join("Skąd"), root.join("Dokąd"));
    let deep = src
        .join("Album")
        .join("d".repeat(120))
        .join("e".repeat(120));
    let long = std::path::PathBuf::from(disk::wide_path(&text(&deep)));
    fs::create_dir_all(&long).unwrap();
    fs::create_dir_all(src.join("Album").join("pusty")).unwrap();
    fs::create_dir(&dst).unwrap();
    let album = src.join("Album");
    for i in 0..1000 {
        fs::write(album.join(format!("{i}.txt")), format!("treść {i}")).unwrap();
    }
    let large: Vec<u8> = (0..40_000_000u32).map(|i| ((i * 7) >> 3) as u8).collect();
    fs::write(album.join("duży.bin"), &large).unwrap();
    fs::write(long.join("głęboko.txt"), "głęboko").unwrap();
    fs::write(album.join("0.txt:Zone.Identifier"), "[ZoneTransfer]").unwrap();
    fs::write(src.join("sam.txt"), "sam").unwrap();
    fs::write(src.join("zajęty.txt"), "nowy").unwrap();
    fs::write(dst.join("zajęty.txt"), "stary").unwrap();
    for (path, flags) in [
        (
            album.join("1.txt"),
            FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_READONLY.0,
        ),
        (album.join("pusty"), FILE_ATTRIBUTE_HIDDEN.0),
    ] {
        unsafe {
            SetFileAttributesW(
                &HSTRING::from(text(&path)),
                FILE_FLAGS_AND_ATTRIBUTES(flags),
            )?;
        }
    }

    let start = Instant::now();
    let done = crate::copy::run(
        HWND::default(),
        &[
            text(&album),
            text(&src.join("sam.txt")),
            text(&src.join("zajęty.txt")),
        ],
        &text(&dst),
    );
    println!("1005 plików i 40 MB: {:?}", start.elapsed());
    assert!(!done.cancelled && done.failed.is_empty());
    // A taken name is a question for Windows, so the file stays untouched.
    assert_eq!(done.left, [text(&src.join("zajęty.txt"))]);
    assert_eq!(
        done.created,
        [text(&dst.join("Album")), text(&dst.join("sam.txt"))]
    );
    assert_eq!(fs::read(dst.join("zajęty.txt")).unwrap(), b"stary");
    let copy = dst.join("Album");
    assert_eq!(fs::read_dir(&copy).unwrap().count(), 1003);
    for i in 0..1000 {
        let name = format!("{i}.txt");
        assert_eq!(
            fs::read(copy.join(&name)).unwrap(),
            format!("treść {i}").as_bytes()
        );
    }
    assert!(fs::read(copy.join("duży.bin")).unwrap() == large);
    assert_eq!(
        fs::read(copy.join("0.txt:Zone.Identifier")).unwrap(),
        b"[ZoneTransfer]"
    );
    let time = |p: &std::path::Path| fs::metadata(p).unwrap().modified().unwrap();
    assert_eq!(time(&copy.join("5.txt")), time(&album.join("5.txt")));
    for name in ["1.txt", "pusty"] {
        assert_eq!(attributes(&copy.join(name)), attributes(&album.join(name)));
    }
    let far = text(&long).replace("Skąd", "Dokąd");
    assert_eq!(
        fs::read_to_string(std::path::Path::new(&far).join("głęboko.txt")).unwrap(),
        "głęboko"
    );
    println!("OK: zawartość, atrybuty, długie ścieżki i zajęte nazwy");

    // A folder never goes into itself, and a link is left to Windows.
    let done = crate::copy::run(
        HWND::default(),
        &[text(&album)],
        &text(&album.join("pusty")),
    );
    assert!(done.created.is_empty() && done.left.len() == 1);
    println!("OK: folder nie kopiuje się do siebie");

    // Two files of the same name, a locked file and a file that is gone.
    let other = root.join("Inny");
    fs::create_dir(&other).unwrap();
    fs::write(other.join("sam.txt"), "drugi").unwrap();
    fs::write(other.join("zamek.txt"), "zamek").unwrap();
    let lock = {
        use std::os::windows::fs::OpenOptionsExt;
        let mut options = fs::OpenOptions::new();
        options
            .read(true)
            .share_mode(0)
            .open(other.join("zamek.txt"))
            .unwrap()
    };
    let target = root.join("Cel 2");
    fs::create_dir(&target).unwrap();
    let paths = [
        src.join("sam.txt"),
        other.join("sam.txt"),
        other.join("zamek.txt"),
        other.join("brak.txt"),
    ];
    let done = crate::copy::run(
        HWND::default(),
        &paths.each_ref().map(|p| text(p)),
        &text(&target),
    );
    assert_eq!(fs::read(target.join("sam.txt")).unwrap(), b"sam");
    assert_eq!(
        done.left,
        [text(&other.join("sam.txt")), text(&other.join("brak.txt"))]
    );
    assert_eq!(
        done.failed,
        [(text(&other.join("zamek.txt")), text(&target))]
    );
    assert!(!target.join("zamek.txt").exists());
    std::mem::drop(lock);
    println!("OK: powtórzona nazwa, zablokowany i brakujący plik trafiają do Windows");

    // Together with Windows: one record covers both parts.
    // Paths too long for the Recycle Bin would make it ask first.
    fs::remove_dir_all(long.parent().unwrap()).unwrap();
    let target = root.join("Cel 3");
    fs::create_dir(&target).unwrap();
    fs::write(target.join("sam.txt"), "stary").unwrap();
    let paths = vec![text(&album), text(&src.join("sam.txt"))];
    let dir = text(&target);
    let start = Instant::now();
    let done = jobs::perform(HWND::default(), Job::Copy { paths, dir }, 0);
    println!("z jednym konfliktem: {:?}", start.elapsed());
    done.result?;
    let record = done.record.unwrap();
    assert!(record.lost.is_some());
    assert!(matches!(&record.steps[..], [Step::Created(p)] if *p == text(&target.join("Album"))));
    assert_eq!(fs::read(target.join("sam.txt")).unwrap(), b"sam");
    jobs::perform(HWND::default(), Job::Undo(record), 0);
    assert!(!target.join("Album").exists() && target.join("sam.txt").exists());
    assert!(album.join("999.txt").exists());
    println!("OK: konflikt rozstrzyga Windows, cofnięcie usuwa tylko kopie");

    // The workspace is removed by a script that knows no long paths.
    fs::remove_dir_all(disk::wide_path(&text(&src))).unwrap();
    fs::remove_dir_all(disk::wide_path(&text(&dst))).unwrap();
    unsafe {
        OleUninitialize();
    }
    Ok(())
}

mod sizes;

// Parents of a deep folder stay in sight at the top of the tree.
#[test]
#[ignore = "wymaga EXPLORER_TEST_ROOT z test_workspace.ps1"]
fn sticky() -> Result<()> {
    use std::fs;
    let root = std::env::var("EXPLORER_TEST_ROOT").unwrap();
    unsafe {
        OleInitialize(None)?;
    }
    let mut chain = vec![root.clone()];
    for name in ["Klienci", "Zażółć", "Strona"] {
        chain.push(format!(r"{}\{name}", chain.last().unwrap()));
    }
    let deep = chain.last().unwrap().clone();
    for i in 0..60 {
        fs::create_dir_all(format!(r"{deep}\Folder {i:02}")).unwrap();
        fs::create_dir_all(format!(r"{}\Inny {i:02}", chain[1])).unwrap();
    }
    let hwnd = create(&deep)?;
    let a = app().unwrap();
    unsafe {
        let _ = SetWindowPos(hwnd, None, 0, 0, 1000, 900, SWP_NOMOVE | SWP_NOZORDER);
    }
    pump_until("głęboki folder", || {
        a.list().path() == deep && count(&a) == 60 && a.sidebar.expanded(&deep)
    });
    let last = format!(r"{deep}\Folder 59");
    a.list().open(&last);
    pump_until("ostatni podfolder", || a.list().path() == last);
    // Folders beside the open one and beside its parents are there as well.
    let beside = format!(r"{}\Inny 07", chain[1]);
    pump_until("sąsiednie foldery", || a.sidebar.has(&beside));
    let shown = || {
        a.sidebar
            .sticky_paths()
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
    };
    let clear = || a.sidebar.caret_row().unwrap() >= a.sidebar.sticky_paths().len() as i32;
    pump_until("przyklejone foldery", || shown().ends_with(&chain));
    assert!(clear());
    println!("OK: rodzice głębokiego folderu na górze: {}", shown().len());

    // One click on a parent opens it, and it does not hide under its parents.
    let click = |path: &str| {
        let rows = a.sidebar.sticky_paths();
        let row = rows
            .iter()
            .position(|p| p.as_deref() == Some(path))
            .unwrap();
        let height = a.px(32) as usize;
        let y = (row * height + height / 2) as isize;
        unsafe {
            SendMessageW(
                a.sidebar.hwnd,
                WM_LBUTTONDOWN,
                None,
                Some(LPARAM(y << 16 | 60)),
            )
        };
    };
    click(&chain[1]);
    pump_until("rodzic", || a.list().path() == chain[1]);
    wait(300);
    assert_eq!(a.sidebar.selected().as_deref(), Some(chain[1].as_str()));
    assert!(clear());
    println!("OK: jeden klik otwiera folder nadrzędny");

    // The keyboard never leaves the chosen folder under the pinned rows.
    a.list().open(&last);
    pump_until("znów ostatni", || a.list().path() == last);
    wait(200);
    let tree = a.sidebar.hwnd;
    for _ in 0..70 {
        unsafe { SendMessageW(tree, WM_KEYDOWN, Some(WPARAM(VK_UP.0 as usize)), None) };
        assert!(clear(), "{:?}", a.sidebar.selected());
    }
    println!("OK: klawiatura nie chowa zaznaczenia");
    unsafe { SendMessageW(tree, WM_VSCROLL, Some(WPARAM(SB_TOP.0 as usize)), None) };
    pump_until("początek", || a.sidebar.sticky_paths().is_empty());
    // Folders still being added must not pull the tree back.
    wait(400);
    assert!(a.sidebar.sticky_paths().is_empty());
    println!("OK: na początku drzewa nic się nie przykleja");

    // Folders arriving after the window got lower still lead to the open one.
    a.sidebar.refresh(&last);
    unsafe {
        let _ = SetWindowPos(hwnd, None, 0, 0, 1000, 500, SWP_NOMOVE | SWP_NOZORDER);
    }
    wait(1500);
    let row = a.sidebar.caret_row().unwrap();
    assert!(clear() && row < client(tree).bottom / a.px(32), "{row}");
    println!("OK: drzewo dochodzi do otwartego folderu");
    std::mem::drop(a);
    finish(hwnd);
    // A start without a folder brings back the window closed last.
    assert_eq!(start_path(None), last);
    fs::remove_dir(&last).unwrap();
    assert_eq!(start_path(None), RECENT);
    places::closed(PC);
    assert_eq!(start_path(None), PC);
    places::forget();
    assert_eq!(start_path(None), RECENT);
    println!("OK: start w ostatnio zamkniętym folderze");
    Ok(())
}

mod hide;

// The page of recent places, used with a mouse and a keyboard.
#[test]
#[ignore = "wymaga EXPLORER_TEST_ROOT z test_workspace.ps1"]
fn recents() -> Result<()> {
    use std::{fs, path::PathBuf};
    use windows::Win32::System::SystemServices::{MK_CONTROL, MK_SHIFT};
    let root = PathBuf::from(std::env::var("EXPLORER_TEST_ROOT").unwrap());
    let text_of = |p: PathBuf| p.display().to_string();
    unsafe {
        OleInitialize(None)?;
    }
    let dirs: Vec<_> = (0..14)
        .map(|i| text_of(root.join(format!("Miejsce {i:02}"))))
        .collect();
    for dir in &dirs {
        fs::create_dir(dir).unwrap();
    }
    for (i, dir) in dirs.iter().enumerate() {
        // The later ones are used more often.
        (0..=i).for_each(|_| places::record(dir));
    }
    for i in 0..40 {
        let file = text_of(root.join(format!("plik {i:02}.txt")));
        fs::write(&file, "x").unwrap();
        places::record(&file);
    }
    places::toggle(&dirs[0]).unwrap();
    let hwnd = create(RECENT)?;
    let a = app().unwrap();
    pump_until("ostatnie", || a.list().path() == RECENT && count(&a) == 52);
    let list = a.list().hwnd;
    let targets = a.list().targets();
    // The favourite, then the most used.
    assert_eq!(targets[0], dirs[0]);
    assert_eq!((&targets[1], &targets[11]), (&dirs[13], &dirs[3]));
    assert!(targets[12..].iter().all(|p| p.ends_with(".txt")));
    println!("OK: przypięty folder, częste foldery i pliki w swoich grupach");

    let say = |msg: u32, w: usize, l: isize| unsafe {
        SendMessageW(list, msg, Some(WPARAM(w)), Some(LPARAM(l)))
    };
    let middle = |r: RECT| ((r.top + r.bottom) / 2) as isize * 65536 + r.left as isize + 20;
    let on = |i: i32| middle(a.list().board_rect(i));
    let click = |i: i32, keys: u32| {
        say(WM_LBUTTONDOWN, keys as usize, on(i));
        say(WM_LBUTTONUP, keys as usize, on(i));
    };
    let chosen = || {
        a.list()
            .selected()
            .into_iter()
            .map(|(p, _)| p)
            .collect::<Vec<_>>()
    };
    click(2, 0);
    assert_eq!(chosen(), [targets[2].clone()]);
    click(4, MK_CONTROL.0);
    assert_eq!(chosen().len(), 2);
    click(4, 0);
    assert_eq!(chosen(), [targets[4].clone()]);
    click(6, MK_SHIFT.0);
    assert_eq!(chosen(), targets[4..7]);
    let key = |k: VIRTUAL_KEY| say(WM_KEYDOWN, k.0 as usize, 0);
    key(VK_END);
    assert_eq!(chosen(), [targets[51].clone()]);
    let (offset, height, page) = a.list().board_state();
    assert!(height > page && offset > 0);
    let last = a.list().board_rect(51);
    assert!(last.top >= 0 && last.bottom <= page);
    assert_eq!(
        a.list().hit(POINT {
            x: last.left + 9,
            y: last.top + 5
        }),
        51
    );
    key(VK_HOME);
    assert_eq!(
        (chosen(), a.list().board_state().0),
        (vec![targets[0].clone()], 0)
    );
    key(VK_RIGHT);
    assert_eq!(chosen(), [targets[1].clone()]);
    say(WM_CHAR, 'p' as usize, 0);
    assert_eq!(chosen(), [targets[12].clone()]);
    println!("OK: mysz, Ctrl, Shift, klawisze i przewijanie");

    a.list().select_all();
    assert_eq!(chosen().len(), 52);
    say(
        WM_LBUTTONDOWN,
        0,
        middle(a.list().board_heading(0).unwrap()),
    );
    assert_eq!(chosen(), targets[12..]);
    a.list().select_all();
    assert_eq!(chosen().len(), 40);
    key(VK_HOME);
    say(
        WM_LBUTTONDOWN,
        0,
        middle(a.list().board_heading(0).unwrap()),
    );
    println!("OK: zwijanie grupy");

    // A frame from beside the name of one file to another one.
    say(WM_VSCROLL, SB_BOTTOM.0 as usize, 0);
    let spot = |i: i32, x: i32| {
        let r = a.list().board_rect(i);
        (((r.top + r.bottom) / 2) as isize) << 16 | (r.left + x) as isize
    };
    say(WM_LBUTTONDOWN, 1, spot(45, 400));
    assert_eq!(chosen(), [targets[45].clone()]);
    say(WM_MOUSEMOVE, 1, spot(48, 500));
    assert_eq!(chosen(), targets[45..49]);
    say(WM_MOUSEMOVE, 1, spot(47, 500));
    assert_eq!(chosen(), targets[45..48]);
    say(WM_LBUTTONUP, 0, spot(47, 500));
    say(WM_MOUSEMOVE, 0, spot(50, 500));
    assert_eq!(chosen(), targets[45..48]);
    // Resting above the window scrolls the page and extends the frame.
    let before = a.list().board_state().0;
    say(WM_LBUTTONDOWN, 1, spot(49, 400));
    say(WM_MOUSEMOVE, 1, (-50isize) << 16 | 500);
    // Sent directly, since the real pointer would end the frame.
    unsafe { KillTimer(Some(a.list().hwnd), list::FRAME_TIMER)? };
    for _ in 0..200 {
        say(WM_TIMER, list::FRAME_TIMER, 0);
    }
    assert_eq!(a.list().board_state().0, 0);
    assert!(before > 0 && chosen().len() > 38, "{}", chosen().len());
    say(WM_LBUTTONUP, 0, 0);
    // Pressing the name itself does not start a frame.
    say(WM_LBUTTONDOWN, 1, spot(13, 40));
    say(WM_LBUTTONUP, 0, spot(13, 40));
    assert_eq!(chosen(), [targets[13].clone()]);
    println!("OK: zaznaczanie ramką i przewijanie nią");

    let count_rows = count(&a);
    a.list().refresh();
    wait(300);
    assert_eq!((count(&a), a.list().path().as_str()), (count_rows, RECENT));
    say(WM_LBUTTONDOWN, 0, on(1));
    say(WM_LBUTTONUP, 0, on(1));
    say(WM_LBUTTONDBLCLK, 0, on(1));
    pump_until("wejście", || a.list().path() == dirs[13]);
    a.list().open(&text_of(root.join("5000 plikow")));
    pump_until("5000", || count(&a) == 5000);
    let bar = || unsafe {
        let mut info = SCROLLINFO {
            cbSize: size_of::<SCROLLINFO>() as u32,
            fMask: SIF_RANGE | SIF_PAGE,
            ..Default::default()
        };
        let _ = GetScrollInfo(list, SB_VERT, &mut info);
        info.nMax
    };
    assert_eq!(bar(), 4999);
    // The control sizes itself again after leaving the page.
    let bottom = client(list).bottom;
    let rows = say(LVM_GETCOUNTPERPAGE, 0, 0).0 as i32;
    assert!((rows * 26 - bottom).abs() < 80, "{rows} {bottom}");
    a.action(BACK)?;
    a.action(BACK)?;
    pump_until("powrót", || a.list().path() == RECENT && count(&a) == 52);
    println!("OK: wejście do folderu i powrót");
    let start = Instant::now();
    for _ in 0..50 {
        a.list().repaint();
        unsafe {
            let _ = UpdateWindow(list);
        }
    }
    println!("   rysowanie {:?}", start.elapsed() / 50);
    std::mem::drop(a);
    finish(hwnd);
    Ok(())
}

// Moving and deleting without Windows. Nothing may get lost on the way.
#[test]
#[ignore = "wymaga EXPLORER_TEST_ROOT z test_workspace.ps1"]
fn moving() -> Result<()> {
    use crate::jobs::{Job, Step};
    use std::{
        fs,
        os::windows::fs::{MetadataExt, OpenOptionsExt},
        path::{Path, PathBuf},
    };
    let root = PathBuf::from(std::env::var("EXPLORER_TEST_ROOT").unwrap());
    unsafe {
        OleInitialize(None)?;
    }
    let none = HWND::default();
    let text = |p: &Path| p.display().to_string();
    let count = |p: &Path| fs::read_dir(p).unwrap().count();
    let timed = |name: &str, job: Job| {
        let start = Instant::now();
        let done = jobs::perform(none, job, 0);
        println!("   {name}: {:?} {:?}", start.elapsed(), done.result);
        done
    };
    let (src, dst) = (root.join("Skąd"), root.join("Dokąd"));
    fs::create_dir(&src).unwrap();
    fs::create_dir(&dst).unwrap();
    for i in 0..1000 {
        fs::write(src.join(format!("{i}.txt")), format!("{i}")).unwrap();
    }
    fs::write(dst.join("7.txt"), "zajęte").unwrap();
    let all: Vec<_> = (0..1000)
        .map(|i| text(&src.join(format!("{i}.txt"))))
        .collect();

    // The same drive. The taken name is left for a question from Windows.
    let done = crate::copy::relocate(none, &all, &text(&dst));
    assert_eq!(done.left, [text(&src.join("7.txt"))]);
    assert_eq!((done.moved.len(), count(&src), count(&dst)), (999, 1, 1000));
    assert_eq!(fs::read(dst.join("7.txt")).unwrap(), "zajęte".as_bytes());
    assert_eq!(fs::read(src.join("7.txt")).unwrap(), b"7");
    fs::remove_file(dst.join("7.txt")).unwrap();
    for (old, new) in done.moved {
        fs::rename(new, old).unwrap();
    }
    let done = timed(
        "przeniesienie 1000 plików",
        Job::Move {
            paths: all.clone(),
            dir: text(&dst),
        },
    );
    done.result?;
    assert_eq!((count(&src), count(&dst)), (0, 1000));
    let done = timed("cofnięcie", Job::Undo(done.record.unwrap()));
    done.result?;
    assert!(done.record.is_none());
    assert_eq!((count(&src), count(&dst)), (1000, 0));
    assert_eq!(fs::read(src.join("999.txt")).unwrap(), b"999");
    println!("OK: przenoszenie na tym samym dysku i cofnięcie");

    // Another drive.
    let far = PathBuf::from(std::env::var("LOCALAPPDATA").unwrap())
        .join(format!("pliki-test-{}", std::process::id()));
    fs::create_dir(&far).unwrap();
    let work = || {
        fs::create_dir(src.join("pusty")).unwrap();
        fs::write(src.join("1.txt:dodatek"), "strumień").unwrap();
        let mut rights = fs::metadata(src.join("2.txt")).unwrap().permissions();
        rights.set_readonly(true);
        fs::set_permissions(src.join("2.txt"), rights).unwrap();
        let born = fs::metadata(src.join("3.txt")).unwrap().creation_time();
        let changed = fs::metadata(src.join("3.txt")).unwrap().last_write_time();
        wait(50);
        let done = timed(
            "przeniesienie folderu na inny dysk",
            Job::Move {
                paths: vec![text(&src)],
                dir: text(&far),
            },
        );
        done.result.unwrap();
        let new = far.join("Skąd");
        assert!(!src.exists());
        assert_eq!(count(&new), 1001);
        for i in 0..1000 {
            let path = new.join(format!("{i}.txt"));
            assert_eq!(fs::read(path).unwrap(), format!("{i}").as_bytes());
        }
        let data = fs::metadata(new.join("3.txt")).unwrap();
        assert_eq!(
            (data.creation_time(), data.last_write_time()),
            (born, changed)
        );
        assert!(
            fs::metadata(new.join("2.txt"))
                .unwrap()
                .permissions()
                .readonly()
        );
        assert_eq!(
            fs::read(new.join("1.txt:dodatek")).unwrap(),
            "strumień".as_bytes()
        );
        let record = done.record.unwrap();
        assert!(matches!(&record.steps[..], [Step::Moved { .. }]));
        timed("cofnięcie", Job::Undo(record)).result.unwrap();
        assert!(!new.exists() && count(&src) == 1001);
        println!("OK: inny dysk, daty, atrybuty i cofnięcie");

        // A file that can be read but not deleted stays in one piece.
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(src.join("5.txt"))
            .unwrap();
        let done = crate::copy::relocate(none, &[text(&src)], &text(&far));
        assert_eq!(done.failed, [(text(&src.join("5.txt")), text(&new))]);
        assert_eq!(done.moved.len(), 999);
        assert!(src.join("5.txt").exists() && !new.join("5.txt").exists());
        // Its own copy of the empty folder waits for the rest.
        assert_eq!((count(&src), count(&new)), (2, 1000));
        std::mem::drop(lock);
        fs::rename(src.join("5.txt"), root.join("5.txt")).unwrap();
        for folder in &done.husks {
            crate::copy::erase_folder(folder);
        }
        assert!(!src.exists());
        println!("OK: zablokowany plik zostaje na miejscu");
        fs::copy(root.join("5.txt"), new.join("5.txt")).unwrap();
        crate::copy::relocate(none, &[text(&new)], &text(&root));
        assert_eq!(count(&src), 1001);
    };
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
    if result.is_ok() {
        fs::remove_dir(&far).unwrap();
    } else {
        println!("Zostawiono {}", far.display());
        panic!("inny dysk");
    }

    // Deleting for good: never through a link, never something locked.
    let safe = root.join("Bezpieczne");
    fs::create_dir(&safe).unwrap();
    fs::write(safe.join("ważne.txt"), "ważne").unwrap();
    let linked = root.join("Z łączem");
    fs::create_dir(&linked).unwrap();
    fs::write(linked.join("a.txt"), "a").unwrap();
    let link = linked.join("łącze");
    let made = std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .args([&link, &safe])
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(made.success() && link.join("ważne.txt").exists());
    let done = crate::copy::destroy(none, &[text(&linked), text(&link)]);
    assert_eq!(done.left, [text(&linked), text(&link)]);
    assert!(!done.erased && linked.join("a.txt").exists());
    let done = timed(
        "usunięcie folderu z łączem przez Windows",
        Job::Delete {
            paths: vec![text(&linked)],
            permanent: true,
        },
    );
    done.result?;
    assert!(!linked.exists() && safe.join("ważne.txt").exists());
    println!("OK: usuwanie nie wchodzi w łącza");

    let lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(safe.join("ważne.txt"))
        .unwrap();
    let done = crate::copy::destroy(none, &[text(&safe), text(&root.join("5.txt"))]);
    assert_eq!(done.left, [text(&safe)]);
    assert!(safe.join("ważne.txt").exists() && !root.join("5.txt").exists());
    std::mem::drop(lock);
    println!("OK: zablokowany folder zostaje dla Windows");

    let done = timed(
        "trwałe usunięcie 1000 plików luzem",
        Job::Delete {
            paths: all,
            permanent: true,
        },
    );
    done.result?;
    assert!(done.record.unwrap().lost.unwrap().contains("na stałe"));
    assert_eq!(count(&src), 1);
    for i in 0..1000 {
        fs::write(src.join(format!("{i}.txt")), "x").unwrap();
    }
    let done = timed(
        "trwałe usunięcie folderu z 1000 plików",
        Job::Delete {
            paths: vec![text(&src)],
            permanent: true,
        },
    );
    done.result?;
    assert!(!src.exists() && dst.exists());
    println!("OK: trwałe usuwanie");
    unsafe {
        OleUninitialize();
    }
    Ok(())
}

// Installs into the workspace. The registry of the user stays untouched: this
// process sees its own empty key in its place.
#[test]
#[ignore = "wymaga EXPLORER_TEST_ROOT z test_workspace.ps1"]
fn installing() -> Result<()> {
    use std::{fs, path::PathBuf};
    use windows::Win32::System::Registry::*;
    let root = PathBuf::from(std::env::var("EXPLORER_TEST_ROOT").unwrap());
    unsafe {
        OleInitialize(None)?;
    }
    let name = HSTRING::from(format!(r"Software\PlikiTest-{}", std::process::id()));
    let read = |key: &str, value: &str| -> Option<String> {
        let mut data = [0u16; 1024];
        let mut size = 2048;
        let result = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                &HSTRING::from(key),
                &HSTRING::from(value),
                RRF_RT_REG_SZ,
                None,
                Some(data.as_mut_ptr().cast()),
                Some(&mut size),
            )
        };
        let end = data.iter().position(|c| *c == 0).unwrap();
        result
            .is_ok()
            .then(|| String::from_utf16_lossy(&data[..end]))
    };
    let write = |key: &str, value: &str, text: &str| unsafe {
        let data: Vec<u16> = text.encode_utf16().chain([0]).collect();
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(key),
            &HSTRING::from(value),
            REG_SZ.0,
            Some(data.as_ptr().cast()),
            data.len() as u32 * 2,
        )
        .ok()
        .unwrap();
    };
    let mut user = HKEY::default();
    unsafe {
        RegCreateKeyW(HKEY_CURRENT_USER, &name, &mut user).ok()?;
        RegOverridePredefKey(HKEY_CURRENT_USER, Some(user)).ok()?;
    }
    assert_eq!(read(r"Volatile Environment", "USERNAME"), None);

    let work = || -> Result<()> {
        let folder = r"Software\Classes\Directory\shell";
        let drive = r"Software\Classes\Drive\shell";
        let win_e = r"Software\Classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\opennewwindow\command";
        let own = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Pliki";
        // Somebody was the default before us, for folders only.
        write(folder, "", "inny");
        write(&format!(r"{folder}\inny\command"), "", "inny.exe");
        let setup = setup::Setup {
            dir: root.join("Programy").join("Pliki"),
            menu: root.join("Menu Start"),
        };
        let exe = setup.dir.join("Pliki.exe");
        let source = std::env::current_exe().unwrap();
        assert_eq!(setup.version(), None);

        setup.install(&source, true)?;
        assert!(fs::read(&exe).unwrap() == fs::read(&source).unwrap());
        assert_eq!(setup.version().as_deref(), Some(setup::VERSION));
        assert!(setup.is_default());
        let quoted = format!("\"{}\"", exe.display());
        let command = read(&format!(r"{folder}\open\command"), "").unwrap();
        assert_eq!(command, format!("{quoted} \"%1\""));
        assert_eq!(read(drive, "").as_deref(), Some("open"));
        assert_eq!(read(win_e, ""), Some(quoted.clone()));
        assert_eq!(read(win_e, "DelegateExecute").as_deref(), Some(""));
        assert_eq!(
            read(own, "UninstallString"),
            Some(format!("{quoted} --uninstall"))
        );
        let link = places::target(&setup.menu.join("Pliki.lnk")).unwrap();
        assert!(places::same(&link, &exe.display().to_string()));
        println!("OK: instalacja, skrót i ustawienie domyślnego programu");

        // An update while the old version is running.
        fs::write(root.join("nowsza.exe"), b"nowsza wersja").unwrap();
        #[allow(clippy::zombie_processes)]
        let mut old = std::process::Command::new(&exe)
            .args(["smoke::sleeper", "--ignored", "--exact"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        wait(300);
        setup.install(&root.join("nowsza.exe"), true)?;
        assert!(old.try_wait().unwrap().is_none());
        assert_eq!(fs::read(&exe).unwrap(), b"nowsza wersja");
        assert_eq!(fs::read_dir(&setup.dir).unwrap().count(), 2);
        old.kill().unwrap();
        old.wait().unwrap();
        setup.install(&source, true)?;
        assert_eq!(fs::read_dir(&setup.dir).unwrap().count(), 1);
        println!("OK: aktualizacja przy otwartym oknie, stary plik znika później");

        // Windows itself must choose us for a folder.
        unsafe {
            let mut classes = HKEY::default();
            let key = w!(r"Software\Classes");
            RegOpenKeyExW(HKEY_CURRENT_USER, key, None, KEY_READ, &mut classes).ok()?;
            RegOverridePredefKey(HKEY_CLASSES_ROOT, Some(classes)).ok()?;
            for (class, verb) in [
                (w!("Directory"), PCWSTR::null()),
                (w!("Directory"), w!("open")),
                (w!("Drive"), PCWSTR::null()),
            ] {
                let mut text = [0u16; 1024];
                let mut size = 1024;
                let found = AssocQueryStringW(
                    ASSOCF_NONE,
                    ASSOCSTR_COMMAND,
                    class,
                    verb,
                    Some(PWSTR(text.as_mut_ptr())),
                    &mut size,
                );
                let text = String::from_utf16_lossy(&text[..size.max(1) as usize - 1]);
                println!("   {} -> {found:?} {text}", class.to_string().unwrap());
                assert_eq!(text, command);
            }
            RegOverridePredefKey(HKEY_CLASSES_ROOT, None).ok()?;
            let _ = RegCloseKey(classes);
        }
        println!("OK: Windows wskazuje Pliki dla folderu i dysku");

        // Switching it off brings back exactly what was there.
        setup.install(&source, false)?;
        assert!(!setup.is_default());
        assert_eq!(read(folder, "").as_deref(), Some("inny"));
        assert_eq!(read(&format!(r"{folder}\open\command"), ""), None);
        assert_eq!(read(drive, ""), None);
        assert_eq!(read(win_e, "DelegateExecute"), None);
        setup.install(&source, true)?;
        setup.install(&source, true)?;
        assert_eq!(read(folder, "").as_deref(), Some("open"));

        // A program that took over later keeps its place.
        write(&format!(r"{drive}\open\command"), "", "nowy.exe");
        setup.uninstall()?;
        assert_eq!(
            read(&format!(r"{drive}\open\command"), "").as_deref(),
            Some("nowy.exe")
        );
        assert_eq!(read(folder, "").as_deref(), Some("inny"));
        assert_eq!(
            read(&format!(r"{folder}\inny\command"), "").as_deref(),
            Some("inny.exe")
        );
        assert_eq!(read(own, "DisplayName"), None);
        assert!(!setup.menu.join("Pliki.lnk").exists());
        fs::write(setup.dir.join("cudzy.txt"), "x").unwrap();
        setup.erase().unwrap();
        assert!(!exe.exists() && setup.dir.join("cudzy.txt").exists());
        println!("OK: odinstalowanie przywraca poprzednie ustawienia i nie rusza cudzych plików");
        Ok(())
    };
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
    unsafe {
        let _ = RegOverridePredefKey(HKEY_CLASSES_ROOT, None);
        RegOverridePredefKey(HKEY_CURRENT_USER, None).ok()?;
        let _ = RegCloseKey(user);
        RegDeleteTreeW(HKEY_CURRENT_USER, &name).ok()?;
        OleUninitialize();
    }
    match result {
        Ok(result) => result,
        Err(panic) => std::panic::resume_unwind(panic),
    }
}
#[test]
#[ignore = "uruchamiany tylko przez installing"]
fn sleeper() {
    std::thread::sleep(Duration::from_secs(20));
}

// Thumbnails must arrive and stay correct while the view is scrolled away.
#[test]
#[ignore = "pomiar, foldery w EXPLORER_SPEED_DIRS rozdzielone znakiem |"]
fn thumbnails() -> Result<()> {
    let dirs = std::env::var("EXPLORER_SPEED_DIRS").unwrap();
    let path = dirs.split('|').next().unwrap();
    unsafe {
        OleInitialize(None)?;
    }
    let hwnd = create(path)?;
    let a = app().unwrap();
    pump_until("folder", || a.list().path() == path);
    let last = a.list().count() - 1;
    a.list().scroll_test(last);
    for size in [32, 48, 64, 96, 128, 160, 192, 256, 192, 96, 32, 0] {
        let start = Instant::now();
        a.zoom_list(&a.list(), size);
        println!("OK: rozmiar {size} w {:?}", start.elapsed());
        assert!(
            a.list().far_test(),
            "lista skoczyła na początek przy {size}"
        );
    }
    a.list().scroll_test(0);
    let start = Instant::now();
    a.action(TILES)?;
    println!("przełączenie widoku {:?}", start.elapsed());
    pump_until("pictures", || a.list().idle());
    println!(
        "miniatury widocznych plików po {:?}, błędów {}",
        start.elapsed(),
        a.list().missing()
    );
    let start = Instant::now();
    a.list().repaint();
    unsafe {
        let _ = UpdateWindow(a.list().hwnd);
    }
    println!("ponowne rysowanie miniatur {:?}", start.elapsed());
    std::mem::drop(a);
    finish(hwnd);
    Ok(())
}
