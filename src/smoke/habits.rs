// Small things that keep the user in place: the window, the tree, the list.
use super::*;

#[test]
#[ignore = "wymaga EXPLORER_TEST_ROOT z test_workspace.ps1"]
fn window() -> Result<()> {
    let root = std::env::var("EXPLORER_TEST_ROOT").unwrap();
    let (dir, other) = (format!(r"{root}\Nawyki"), format!(r"{root}\Inne"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::create_dir_all(&other).unwrap();
    for n in 1..=6 {
        std::fs::write(format!(r"{dir}\plik {n}.txt"), "x").unwrap();
    }
    unsafe {
        OleInitialize(None)?;
    }
    let hwnd = create(&dir)?;
    let a = app().unwrap();
    pump_until("folder", || count(&a) == 6);
    let focused = || a.list().focused_name();

    a.list().stand_on("plik 3.txt");
    std::fs::remove_file(format!(r"{dir}\plik 3.txt")).unwrap();
    pump_until("usunięcie", || count(&a) == 5);
    assert_eq!(focused().as_deref(), Some("plik 4.txt"));
    assert!(
        a.list().selected().is_empty(),
        "kolejny Delete nic nie usunie"
    );
    a.list().stand_on("plik 6.txt");
    std::fs::remove_file(format!(r"{dir}\plik 6.txt")).unwrap();
    pump_until("ostatni", || count(&a) == 4);
    assert_eq!(focused().as_deref(), Some("plik 5.txt"));
    println!("OK: miejsce na liście po usunięciu");

    a.list().open(&other);
    pump_until("inny", || a.list().path() == other);
    let paths = [1, 2, 4].map(|n| format!(r"{dir}\plik {n}.txt")).to_vec();
    let job = crate::jobs::Job::Copy {
        paths,
        dir: other.clone(),
    };
    a.jobs.start(hwnd, job, 0);
    pump_until("wklejone", || a.list().selected().len() == 3);
    println!("OK: wszystkie wklejone pliki są zaznaczone");

    a.list().open(&format!(r"{dir}\plik 4.txt"));
    pump_until("plik z adresu", || a.list().path() == dir);
    let shown = a.list().selected();
    assert_eq!(shown, [(format!(r"{dir}\plik 4.txt"), false)]);
    println!("OK: ścieżka pliku otwiera jego folder");

    // Tab goes on to the next name.
    a.list().rename();
    let say = |text: &str| {
        for unit in text.encode_utf16() {
            let unit = Some(WPARAM(unit as usize));
            unsafe { SendMessageW(a.list().hwnd, WM_CHAR, unit, Some(LPARAM(1))) };
        }
    };
    say("nowa");
    assert_eq!(a.list().edit_key(VK_TAB, false, false, false), Some(true));
    assert_eq!(a.list().edited().as_deref(), Some("plik 5.txt"));
    pump_until("pierwsza nazwa", || {
        std::path::Path::new(&dir).join("nowa.txt").exists()
    });
    wait(300);
    say("druga");
    assert_eq!(a.list().edited().as_deref(), Some("druga.txt"));
    a.list().edit_key(VK_RETURN, false, false, false);
    pump_until("druga nazwa", || {
        a.list().names().contains(&"druga.txt".into()) && !a.list().editing()
    });
    assert!(a.list().names().contains(&"nowa.txt".into()));
    println!("OK: Tab przechodzi do następnej nazwy");

    // The border beside the tree.
    let left = a.areas().card.left;
    let at = |x: i32| POINT { x, y: a.px(300) };
    assert!(a.press_panes(at(left - 2)));
    a.drag_border(at(left + a.px(60)));
    a.release_border();
    assert_eq!(a.areas().card.left, left + a.px(60));
    let mut tree = RECT::default();
    unsafe { GetWindowRect(a.sidebar.hwnd, &mut tree)? };
    assert_eq!(tree.right - tree.left, left + a.px(56));
    println!("OK: szerokość drzewa");
    let edge = left + a.px(58);
    assert!(a.reset_border(at(edge)));
    assert_eq!(a.areas().card.left, left);
    assert!(a.press_panes(at(left - 2)));
    a.drag_border(at(left + a.px(60)));
    a.release_border();
    println!("OK: podwójne kliknięcie przywraca szerokość");

    // The middle button opens a folder of the tree in a tab behind.
    let tabs = a.tab_count();
    // Headings and dividers have nothing to open.
    for row in 0..12 {
        let at = Some(LPARAM((a.px(10 + 28 * row) << 16 | a.px(100)) as isize));
        unsafe { SendMessageW(a.sidebar.hwnd, WM_MBUTTONUP, None, at) };
        if a.tab_count() > tabs {
            break;
        }
    }
    assert_eq!((a.tab_count(), a.list().path()), (tabs + 1, dir.clone()));
    println!("OK: środkowy przycisk w drzewie");

    let rect = || {
        let mut rect = RECT::default();
        unsafe { GetWindowRect(hwnd, &mut rect) }.map(|()| rect)
    };
    unsafe { SetWindowPos(hwnd, None, 90, 70, 1000, 640, SWP_NOZORDER)? };
    let before = rect()?;
    crate::place::save(hwnd);
    unsafe { SetWindowPos(hwnd, None, 10, 10, 900, 500, SWP_NOZORDER)? };
    let _ = crate::place::restore(hwnd);
    let after = rect()?;
    let size = |r: &RECT| (r.right - r.left, r.bottom - r.top);
    assert_eq!(size(&after), size(&before));
    let moved = after.left - before.left;
    // Other windows of this program may be open on this computer.
    assert!(moved == 0 || moved == a.px(32), "{moved}");
    assert_eq!(a.areas().card.left, left + a.px(60));
    println!("OK: okno wraca na swoje miejsce");
    // It came back hidden, as at the start of the program.
    let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
    // Folders of the address.
    a.list().open(&dir);
    pump_until("adres", || a.list().path() == dir);
    wait(100);
    let paint = || unsafe {
        let _ = RedrawWindow(Some(hwnd), None, None, RDW_INVALIDATE | RDW_UPDATENOW);
    };
    paint();
    let tap = |down: u32, up: u32, at: POINT| unsafe {
        let at = Some(LPARAM((at.y << 16 | at.x) as isize));
        SendMessageW(hwnd, down, None, at);
        SendMessageW(hwnd, up, None, at);
    };
    let crumbs = a.crumb_points();
    let above = crumbs.len() - 2;
    assert_eq!(crumbs[above + 1].0, "Nawyki");
    assert!(!a.typing());
    let before = a.tab_count();
    tap(WM_MBUTTONDOWN, WM_MBUTTONUP, crumbs[above].1);
    assert_eq!((a.tab_count(), a.list().path()), (before + 1, dir.clone()));
    tap(WM_LBUTTONDOWN, WM_LBUTTONUP, crumbs[above].1);
    pump_until("folder z adresu", || a.list().path() == root);
    paint();
    // Beside the folders typing starts, and leaving brings the folders back.
    let last = a.crumb_points().pop().unwrap().1;
    let room = a.areas().address;
    let free = POINT {
        x: room.right - a.px(34 * 3 + 30),
        y: last.y,
    };
    tap(WM_LBUTTONDOWN, WM_LBUTTONUP, free);
    assert!(a.typing());
    assert_eq!(
        (unsafe { GetFocus() }, text(a.edit)),
        (a.edit, root.clone())
    );
    a.focus_list();
    pump_until("koniec pisania", || !a.typing());
    println!("OK: foldery w adresie");

    // Windows gives the keyboard to the window, which passes it on.
    a.sidebar.take_focus();
    unsafe {
        SendMessageW(hwnd, WM_ACTIVATE, Some(WPARAM(WA_INACTIVE as usize)), None);
        for _ in 0..2 {
            SetFocus(Some(hwnd))?;
            assert_eq!(GetFocus(), a.sidebar.hwnd);
        }
        // Also from outside, twice.
        for _ in 0..2 {
            SendMessageW(hwnd, WM_SETFOCUS, None, None);
            assert_eq!(GetFocus(), a.sidebar.hwnd);
        }
        a.type_address();
        let _ = ShowWindow(a.edit, SW_HIDE);
        SetFocus(Some(hwnd))?;
        assert_eq!(GetFocus(), a.list().hwnd);
    }
    println!("OK: klawiatura wraca na swoje miejsce");

    // Widths of columns come back too.
    a.list().set_zoom(0);
    assert_eq!(a.list().column_test(211), 211);
    crate::place::save(hwnd);
    crate::place::set_column(1, 90);
    let _ = crate::place::restore(hwnd);
    let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
    assert_eq!(a.list().column_test(0), 211);
    println!("OK: szerokości kolumn");

    // The menu of the tree.
    let lines = |path: &str| crate::menu::branch_lines(&a, path);
    assert_eq!(lines(PC).len(), 1);
    let name = |path: &str| lines(path)[1].1;
    assert_eq!(name(&other), "Dodaj do ulubionych");
    crate::menu::branch_run(&a, &other, PIN)?;
    assert_eq!(name(&other), "Usuń z ulubionych");
    crate::menu::branch_run(&a, &other, PIN)?;
    assert_eq!(name(&other), "Dodaj do ulubionych");
    println!("OK: menu drzewa");

    // Ctrl+Backspace takes a word, here a folder of the path.
    unsafe { SetWindowTextW(a.edit, &HSTRING::from(r"C:\Zdjęcia\Łąka"))? };
    unsafe { SendMessageW(a.edit, EM_SETSEL, Some(WPARAM(15)), Some(LPARAM(15))) };
    erase_word(a.edit);
    assert_eq!(text(a.edit), r"C:\Zdjęcia\");
    println!("OK: Ctrl+Backspace w adresie");
    std::mem::drop(a);
    finish(hwnd);
    Ok(())
}
