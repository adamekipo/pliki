// Several folders open in one window.
use super::*;

#[test]
#[ignore = "wymaga EXPLORER_TEST_ROOT z test_workspace.ps1"]
fn window() -> Result<()> {
    let root = std::env::var("EXPLORER_TEST_ROOT").unwrap();
    let (shop, blog) = (format!(r"{root}\Sklep\src"), format!(r"{root}\Blog\src"));
    let large = format!(r"{root}\5000 plikow");
    for dir in [&shop, &blog] {
        std::fs::create_dir_all(format!(r"{dir}\pod")).unwrap();
        std::fs::write(format!(r"{dir}\plik.txt"), "x").unwrap();
    }
    unsafe {
        OleInitialize(None)?;
    }
    let hwnd = create(&large)?;
    let a = app().unwrap();
    a.restore_tabs(&large, false);
    let at = |path: &str| pump_until(path, || a.list().path() == path);
    at(&large);
    let names = a.list().names();
    a.list().pick(&[&names[2000], &names[2001]]);
    unsafe {
        SendMessageW(a.list().hwnd, LVM_ENSUREVISIBLE, Some(WPARAM(2000)), None);
    }
    let top = || unsafe { SendMessageW(a.list().hwnd, LVM_GETTOPINDEX, None, None) }.0;
    let (before, chosen) = (top(), a.list().selected());
    assert!(before > 1000 && chosen.len() == 2);

    a.open_tab(&shop, true);
    at(&shop);
    a.list().open(&format!(r"{shop}\pod"));
    at(&format!(r"{shop}\pod"));
    a.open_tab(&blog, true);
    at(&blog);
    assert_eq!((a.tab_paths().len(), a.current_tab()), (3, 2));
    println!("OK: nowe karty");

    // A narrower strip has to be drawn anew, not only cut.
    unsafe {
        let _ = UpdateWindow(a.strip());
        let (w, h) = (a.px(900), a.px(600));
        SetWindowPos(hwnd, None, 0, 0, w, h, SWP_NOMOVE | SWP_NOREDRAW)?;
        let mut stale = RECT::default();
        assert!(GetUpdateRect(a.strip(), Some(&mut stale), false).as_bool());
        assert_eq!(stale, client(a.strip()));
    }
    println!("OK: karty po zmianie szerokości okna");

    let start = Instant::now();
    a.show_tab(0);
    at(&large);
    println!("INFO powrót do 5000 plików: {:.1?}", start.elapsed());
    assert_eq!((top(), a.list().selected()), (before, chosen));
    println!("OK: karta pamięta miejsce i zaznaczenie");
    a.show_tab(1);
    at(&format!(r"{shop}\pod"));
    a.action(BACK)?;
    at(&shop);
    a.show_tab(2);
    at(&blog);
    a.action(BACK)?;
    wait(200);
    assert_eq!(a.list().path(), blog);
    println!("OK: każda karta ma własną historię");

    // Each folder keeps its look, and going back returns to the same place.
    a.show_tab(0);
    at(&large);
    let before = a.list().path();
    a.zoom_key(VK_3);
    let last = a.list().count() - 1;
    a.list().scroll_test(last);
    a.list().open(&blog);
    at(&blog);
    assert_eq!(a.list().zoom(), 0);
    a.action(BACK)?;
    at(&before);
    assert_eq!(a.list().zoom(), 48);
    assert!(a.list().far_test(), "powrót do miejsca na liście");
    crate::looks::save();
    crate::looks::load(&Default::default());
    assert_eq!(crate::looks::zoom(&large), 48);
    assert_eq!(crate::looks::zoom(&format!(r"{large}\pod")), 48);
    a.zoom_key(VK_6);
    println!("OK: wygląd folderu i miejsce na liście");
    a.show_tab(2);
    at(&blog);

    // The middle button leaves the current tab in front.
    let click = |hwnd: HWND, message: u32, at: LPARAM| {
        dispatch(&MSG {
            hwnd,
            message,
            lParam: at,
            ..Default::default()
        });
    };
    let mut row = RECT::default();
    unsafe {
        let area = Some(LPARAM(&mut row as *mut _ as isize));
        SendMessageW(a.list().hwnd, LVM_GETITEMRECT, Some(WPARAM(0)), area);
    }
    let point = LPARAM(((row.top + 5) << 16 | (row.left + 30)) as isize);
    click(a.list().hwnd, WM_MBUTTONUP, point);
    assert_eq!(a.tab_paths()[3], format!(r"{blog}\pod"));
    assert_eq!(a.current_tab(), 2);
    println!("OK: środkowy przycisk otwiera kartę w tle");

    let press = |index: usize, cross: bool| {
        let (strip, at) = a.tab_point(index, cross);
        click(strip, WM_LBUTTONDOWN, at);
        click(strip, WM_LBUTTONUP, at);
    };
    press(1, false);
    at(&shop);
    press(3, true);
    press(2, true);
    assert_eq!(a.tab_paths(), [large.clone(), shop.clone()]);
    press(9, false);
    at(RECENT);
    assert_eq!(a.current_tab(), 2);
    println!("OK: klikanie kart, krzyżyka i plusa");

    // Dragging the last one to the front.
    let (strip, from) = a.tab_point(2, false);
    let (_, to) = a.tab_point(0, false);
    click(strip, WM_LBUTTONDOWN, from);
    unsafe { SendMessageW(strip, WM_MOUSEMOVE, Some(WPARAM(1)), Some(to)) };
    click(strip, WM_LBUTTONUP, to);
    let order = [RECENT.to_string(), large.clone(), shop.clone()];
    assert_eq!((a.tab_paths(), a.current_tab()), (order.to_vec(), 0));
    assert_eq!(a.tab_key(VK_W, true, false), Some(true));
    at(&large);
    assert_eq!(a.tab_key(VK_9, true, false), Some(true));
    at(&shop);
    // The right Alt writes letters.
    assert_eq!(a.tab_key(VK_W, true, true), None);
    println!("OK: przeciąganie i klawisze");

    // A folder that disappeared must not leave someone else's files behind.
    let gone = format!(r"{root}\nie ma");
    a.open_tab(&gone, false);
    assert_eq!(a.tab_paths()[2], gone);
    a.close_tab(2);
    a.save_tabs();
    let saved = [large.clone(), shop.clone()];
    a.open_tab(&blog, true);
    at(&blog);
    a.restore_tabs(&shop, false);
    assert_eq!((a.tab_paths(), a.current_tab()), (saved.to_vec(), 1));
    a.restore_tabs(&large, false);
    assert_eq!(a.current_tab(), 0);
    a.restore_tabs(&blog, false);
    assert_eq!((a.tab_paths().len(), a.current_tab()), (3, 2));
    println!("OK: karty wracają po uruchomieniu");
    std::mem::drop(a);
    finish(hwnd);
    Ok(())
}
