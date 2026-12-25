// Two or three columns and four tiles.
use super::{dragging::Drag, *};
use crate::drop::Zone;
use std::fs;

#[test]
#[ignore = "wymaga EXPLORER_TEST_ROOT z test_workspace.ps1 -Large"]
fn panes() -> Result<()> {
    let root = std::env::var("EXPLORER_TEST_ROOT").unwrap();
    let large = format!(r"{root}\5000 plikow");
    let dir = |name: &str| {
        let path = format!(r"{root}\Panele\{name}");
        fs::create_dir_all(format!(r"{path}\pod")).unwrap();
        fs::write(format!(r"{path}\{name}.txt"), name).unwrap();
        path
    };
    let (one, two, three) = (dir("jeden"), dir("dwa"), dir("trzy"));
    unsafe {
        OleInitialize(None)?;
    }
    let hwnd = create(&large)?;
    let a = app().unwrap();
    let resize = |w: i32, h: i32| unsafe {
        SetWindowPos(hwnd, None, 0, 0, a.px(w), a.px(h), SWP_NOMOVE).unwrap();
    };
    resize(1500, 900);
    a.restore_tabs(&large, false);
    pump_until("large", || a.list().path() == large && count(&a) > 4999);
    a.open_tab(&one, false);
    a.open_tab(&two, false);
    a.open_tab(&three, false);
    // Every new tab goes just behind the current one.
    assert_eq!(
        a.tab_paths()[1..],
        [three.clone(), two.clone(), one.clone()]
    );
    let shown = || -> Vec<_> { a.lists().iter().map(|list| list.path()).collect() };
    let point = |x: i32, y: i32| LPARAM((y << 16 | x & 0xffff) as isize);
    let press = |hwnd: HWND, x: i32, y: i32| unsafe {
        // The control waits for the release inside the press.
        let _ = PostMessageW(Some(hwnd), WM_LBUTTONUP, WPARAM(0), point(x, y));
        SendMessageW(hwnd, WM_LBUTTONDOWN, Some(WPARAM(1)), Some(point(x, y)));
    };

    let start = Instant::now();
    a.action(crate::panes::ONE + 1)?;
    println!("INFO okno po podziale: {:.1?}", start.elapsed());
    pump_until("two", || shown() == [large.clone(), three.clone()]);
    println!("INFO dwie kolumny gotowe: {:.1?}", start.elapsed());
    let start = Instant::now();
    a.action(crate::panes::FOUR)?;
    let all = [large.clone(), three.clone(), two.clone(), one.clone()];
    pump_until("four", || shown() == all);
    println!("INFO cztery kafle gotowe: {:.1?}", start.elapsed());
    let cards = a.cards();
    assert_eq!(cards.len(), 4);
    assert!(cards[2].1.top > cards[0].1.bottom && cards[1].1.left > cards[0].1.right);
    for (list, card) in &cards {
        let mut area = RECT::default();
        let mut corner = POINT::default();
        unsafe {
            GetWindowRect(list.hwnd, &mut area)?;
            let _ = ClientToScreen(hwnd, &mut corner);
            assert!(IsWindowVisible(list.hwnd).as_bool());
        }
        assert!(area.left - corner.x > card.left && area.right - corner.x < card.right);
        assert!(area.top - corner.y > card.top && area.bottom - corner.y < card.bottom);
    }
    // Two files need no scroll bars, and every list has its header.
    let bare = |list: &crate::list::List| unsafe {
        let style = GetWindowLongW(list.hwnd, GWL_STYLE) as u32;
        let header = SendMessageW(list.hwnd, LVM_GETHEADER, None, None).0;
        assert!(IsWindowVisible(HWND(header as *mut _)).as_bool());
        style & (WS_HSCROLL.0 | WS_VSCROLL.0) == 0
    };
    assert!(cards[1..].iter().all(|(list, _)| bare(list)));
    println!("OK: kolumny i kafle pokazują kolejne karty");

    // A press makes a pane active, and the whole window follows.
    press(cards[3].0.hwnd, 40, 200);
    assert_eq!((a.list().path(), a.current_tab()), (one.clone(), 3));
    assert_eq!(a.sidebar.selected(), Some(one.clone()));
    a.list().open(&format!(r"{one}\pod"));
    pump_until("inside", || shown()[3] == format!(r"{one}\pod"));
    assert_eq!(shown()[..3], all[..3]);
    a.action(BACK)?;
    pump_until("back", || shown()[3] == one);
    assert_eq!(a.tab_key(VK_1, true, false), Some(true));
    assert_eq!(a.list().path(), large);
    assert_eq!(shown(), all);
    println!("OK: aktywny panel, historia i karta wybierająca panel");

    // A background folder keeps up with its files.
    fs::write(format!(r"{two}\nowy.txt"), "x").unwrap();
    pump_until("change", || {
        a.lists()[2].names().contains(&"nowy.txt".into())
    });
    // Each pane keeps its own selection.
    a.lists()[1].pick(&["trzy.txt"]);
    assert!(a.lists()[2].selected().is_empty());
    println!("OK: panel w tle widzi zmiany i ma własne zaznaczenie");

    // From one pane to another.
    let (from, to) = (a.lists()[1].clone(), a.lists()[2].clone());
    let file = format!(r"{three}\trzy.txt");
    let data = shell::data(std::slice::from_ref(&file))?;
    *from.dragged.borrow_mut() = vec![file.clone()];
    let room = client(to.hwnd);
    let below = POINT {
        x: room.right / 2,
        y: room.bottom - 5,
    };
    Drag::over(to.hwnd, Zone::List, &data, below, false).drop();
    from.dragged.borrow_mut().clear();
    let moved =
        || !from.names().contains(&"trzy.txt".into()) && to.names().contains(&"trzy.txt".into());
    pump_until("moved", moved);
    assert!(!fs::exists(&file).unwrap() && fs::exists(format!(r"{two}\trzy.txt")).unwrap());
    println!("OK: przeniesienie między panelami odświeża oba");

    // The border between the upper tiles, then the one across.
    let old = a.cards();
    let drag = |from: POINT, to: POINT| unsafe {
        let say = |msg, p: POINT| SendMessageW(hwnd, msg, Some(WPARAM(1)), Some(point(p.x, p.y)));
        say(WM_LBUTTONDOWN, from);
        say(WM_MOUSEMOVE, to);
        say(WM_LBUTTONUP, to);
    };
    let gap = POINT {
        x: (old[0].1.right + old[1].1.left) / 2,
        y: old[0].1.top + a.px(60),
    };
    let there = POINT {
        x: gap.x + a.px(100),
        ..gap
    };
    drag(gap, there);
    let wide = a.cards();
    assert!((wide[0].1.right - old[0].1.right - a.px(100)).abs() <= 2);
    assert_eq!(wide[2].1.right, wide[0].1.right);
    unsafe {
        let at = |x: i32| Some(point(x, gap.y));
        SendMessageW(hwnd, WM_LBUTTONDOWN, Some(WPARAM(1)), at(there.x));
        wait(100);
        let (mut moves, mut whole) = (Duration::ZERO, Duration::ZERO);
        for n in 1..=40 {
            let start = Instant::now();
            SendMessageW(hwnd, WM_MOUSEMOVE, Some(WPARAM(1)), at(there.x - 5 * n));
            moves += start.elapsed();
            for (list, _) in a.cards() {
                let how = RDW_UPDATENOW | RDW_ALLCHILDREN;
                let _ = RedrawWindow(Some(list.hwnd), None, None, how);
            }
            whole += start.elapsed();
        }
        SendMessageW(hwnd, WM_MOUSEMOVE, Some(WPARAM(1)), at(there.x));
        SendMessageW(hwnd, WM_LBUTTONUP, None, at(there.x));
        let (moves, whole) = (moves / 40, whole / 40);
        println!("INFO krok przesuwania granicy: {moves:.1?}, z malowaniem list {whole:.1?}");
    }
    drag(there, POINT { x: 0, ..gap });
    assert!(a.cards()[0].1.right - a.cards()[0].1.left >= a.px(239));
    let gap = POINT {
        x: old[0].1.left + a.px(60),
        y: (old[0].1.bottom + old[2].1.top) / 2,
    };
    let there = POINT {
        y: gap.y - a.px(80),
        ..gap
    };
    drag(gap, there);
    assert!(a.cards()[0].1.bottom < old[0].1.bottom - a.px(70));
    println!("OK: przesuwanie granic");

    // The filter belongs to one pane.
    a.show_filter(true);
    a.activate(a.lists()[1].hwnd);
    assert_eq!(a.filter_height(), 0);

    // A closed tab gives its pane to a hidden one, and then the pane goes.
    a.open_tab(&root, false);
    let tab = a.tab_of(a.lists()[3].hwnd).unwrap();
    a.close_tab(tab);
    pump_until("next", || shown()[3] == root);
    a.close_tab(a.tab_of(a.lists()[3].hwnd).unwrap());
    assert_eq!(a.pane_count(), 3);
    assert_eq!(shown(), all[..3]);
    println!("OK: zamykanie kart");

    // A narrow window hides one column, never the active one.
    a.activate(a.lists()[2].hwnd);
    resize(820, 600);
    let seen: Vec<_> = a.cards().iter().map(|(list, _)| list.path()).collect();
    assert_eq!(seen, [large.clone(), two.clone()]);
    a.show_tab(a.tab_of(a.lists()[1].hwnd).unwrap());
    let seen: Vec<_> = a.cards().iter().map(|(list, _)| list.path()).collect();
    assert_eq!(seen, [large.clone(), three.clone()]);
    unsafe {
        assert!(!IsWindowVisible(a.lists()[2].hwnd).as_bool());
        assert!(!IsWindowVisible(a.button(crate::panes::ONE)).as_bool());
        assert!(IsWindowVisible(a.button(crate::panes::ONE + 2)).as_bool());
    }
    // News in its folder must not bring the hidden one back.
    let hidden = a.lists()[2].clone();
    fs::write(format!(r"{two}\drugi.txt"), "x").unwrap();
    pump_until("hidden", || hidden.names().contains(&"drugi.txt".into()));
    assert!(!unsafe { IsWindowVisible(hidden.hwnd) }.as_bool());
    std::mem::drop(hidden);
    resize(1500, 900);
    assert_eq!(a.cards().len(), 3);
    println!("OK: wąskie okno");

    // Tab goes around.
    let places: Vec<_> = a.cards().iter().map(|(list, _)| list.hwnd).collect();
    let before = a.list().hwnd;
    a.activate(places[0]);
    a.next_part(false, false);
    assert_eq!(a.list().hwnd, places[1]);
    a.next_part(false, false);
    assert_eq!(a.list().hwnd, places[2]);
    a.next_part(false, false);
    assert_eq!(a.list().hwnd, places[2], "drzewo nie zmienia kolumny");
    a.next_part(true, false);
    assert_eq!(a.list().hwnd, places[0]);
    a.next_part(true, true);
    assert_eq!(a.list().hwnd, places[2]);
    a.activate(before);
    println!("OK: Tab przechodzi po kolumnach");

    // The next run.
    a.save_tabs();
    a.show_panes(1);
    assert_eq!(shown(), std::slice::from_ref(&three));
    a.restore_tabs(&three, false);
    pump_until("again", || shown() == all[..3]);
    assert_eq!((a.list().path(), a.current_tab()), (three.clone(), 1));
    println!("OK: układ wraca po uruchomieniu");

    // A pane without a tab of its own shows the same folder, and takes that
    // tab away with it.
    a.show_panes(1);
    while a.tab_paths().len() > 1 {
        a.close_tab(usize::from(a.current_tab() == 0));
    }
    a.show_panes(4);
    pump_until("same", || shown() == vec![three.clone(); 4]);
    a.show_panes(1);
    assert_eq!(a.tab_paths(), std::slice::from_ref(&three));
    println!("OK: podział jednej karty");

    // Many changes must leave no windows behind.
    let (from, to) = (a.pane_count(), 40);
    let handles = || unsafe {
        use windows::Win32::System::Threading::*;
        GetGuiResources(GetCurrentProcess(), GR_USEROBJECTS)
    };
    a.show_panes(4);
    a.show_panes(from);
    wait(200);
    let before = handles();
    let start = Instant::now();
    for n in 0..to {
        a.show_panes(2 + n % 3);
        a.show_panes(1);
    }
    println!(
        "INFO jedna zmiana układu: {:.1?}",
        start.elapsed() / (2 * to as u32)
    );
    wait(300);
    assert!(handles() <= before + 5, "{before} -> {}", handles());
    println!("OK: panele nie zostawiają po sobie okien");
    std::mem::drop(a);
    finish(hwnd);
    Ok(())
}
