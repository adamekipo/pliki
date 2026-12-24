// Jumping to a folder by a part of its name.
use super::*;

#[test]
#[ignore = "wymaga EXPLORER_TEST_ROOT z test_workspace.ps1"]
fn window() -> Result<()> {
    isolated("smoke::jump::window", inside)
}

fn inside() -> Result<()> {
    let root = std::env::var("EXPLORER_TEST_ROOT").unwrap();
    let deep = format!(r"{root}\Klienci\Żółw Studio\Materiały");
    for path in [&deep, &format!(r"{root}\Klienci\node_modules\Żółw")] {
        std::fs::create_dir_all(path).unwrap();
    }
    unsafe {
        OleInitialize(None)?;
    }
    let hwnd = create(&root)?;
    let a = app().unwrap();
    pump_until("folder", || a.list().path() == root);
    let press = |key: VIRTUAL_KEY| {
        a.keyboard(&MSG {
            hwnd: a.jump.edit.get(),
            message: WM_KEYDOWN,
            wParam: WPARAM(key.0 as usize),
            ..Default::default()
        })
    };
    let type_in = |text: &str| unsafe {
        let _ = SetWindowTextW(a.jump.edit.get(), &HSTRING::from(text));
    };
    // Nothing counts as visible outside the user's desktop, so ask for the style.
    let open = || unsafe { GetWindowLongW(a.jump_window(), GWL_STYLE) as u32 & WS_VISIBLE.0 != 0 };
    let start = Instant::now();
    a.action(crate::jump::BUTTON)?;
    assert!(open());
    type_in("zolw");
    let studio = format!(r"{root}\Klienci\Żółw Studio");
    pump_until("folder klienta", || a.jump_rows() == [studio.clone()]);
    println!(
        "OK: folder znaleziony bez polskich znaków {:?}",
        start.elapsed()
    );
    type_in("zolw mat");
    pump_until("folder w folderze", || a.jump_rows() == [deep.clone()]);
    assert!(press(VK_RETURN));
    pump_until("otwarty", || a.list().path() == deep);
    assert!(!open());
    println!("OK: Enter otwiera");
    a.show_jump();
    type_in("nie ma takiego");
    pump_until("brak", || a.jump_rows().is_empty());
    assert!(press(VK_ESCAPE));
    assert!(!open());
    assert_eq!(a.list().path(), deep);
    println!("OK: Escape zamyka bez zmiany folderu");
    std::mem::drop(a);
    finish(hwnd);
    Ok(())
}
