// The list of programs that can open the current folder. Starts none of them.
use super::*;

#[test]
#[ignore = "wymaga EXPLORER_TEST_ROOT z test_workspace.ps1"]
fn window() -> Result<()> {
    isolated("smoke::agents::window", inside)
}

fn inside() -> Result<()> {
    let root = std::env::var("EXPLORER_TEST_ROOT").unwrap();
    unsafe {
        OleInitialize(None)?;
    }
    let hwnd = create(&root)?;
    let a = app().unwrap();
    pump_until("folder", || a.list().path() == root);
    let press = |key: VIRTUAL_KEY| {
        assert!(a.keyboard(&MSG {
            hwnd: a.chooser_window(),
            message: WM_KEYDOWN,
            wParam: WPARAM(key.0 as usize),
            ..Default::default()
        }))
    };
    let window = || a.chooser_window();
    let open = || unsafe { GetWindowLongW(window(), GWL_STYLE) as u32 & WS_VISIBLE.0 != 0 };
    let show = || a.test_agents(AGENTS, &["pierwszy", "drugi", "trzeci"]);
    let started = || a.agents.started.take();

    let start = Instant::now();
    a.expect_agents();
    println!("OK: najechanie na przycisk {:?}", start.elapsed());
    let start = Instant::now();
    show();
    println!("OK: lista otwarta w {:?}", start.elapsed());
    assert!(open() && a.chosen_row() == 0);
    press(VK_UP);
    assert_eq!(a.chosen_row(), 2);
    press(VK_DOWN);
    press(VK_DOWN);
    assert_eq!(a.chosen_row(), 1);
    press(VK_RETURN);
    assert!(!open());
    assert_eq!(started().as_deref(), Some("drugi"));
    println!("OK: strzałki i Enter");

    show();
    press(VK_ESCAPE);
    assert!(!open());
    assert_eq!(started(), None);
    println!("OK: Escape niczego nie uruchamia");

    show();
    let mouse = |message, row: i32| unsafe {
        let y = a.px(14 + 6 + 40 * row + 20);
        let at = LPARAM(((y << 16) | a.px(60)) as isize);
        SendMessageW(window(), message, None, Some(at));
    };
    mouse(WM_MOUSEMOVE, 2);
    assert_eq!(a.chosen_row(), 2);
    mouse(WM_LBUTTONUP, 7);
    assert!(open());
    mouse(WM_LBUTTONUP, 2);
    assert!(!open());
    assert_eq!(started().as_deref(), Some("trzeci"));
    assert_eq!(a.list().path(), root);
    println!("OK: mysz");
    std::mem::drop(a);
    finish(hwnd);
    Ok(())
}
