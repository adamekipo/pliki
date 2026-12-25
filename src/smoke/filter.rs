// Narrowing the open folder to matching names.
use super::*;

#[test]
#[ignore = "wymaga EXPLORER_TEST_ROOT z test_workspace.ps1"]
fn window() -> Result<()> {
    let root = std::env::var("EXPLORER_TEST_ROOT").unwrap();
    let dir = format!(r"{root}\Filtr");
    std::fs::create_dir_all(format!(r"{dir}\Faktury żółte")).unwrap();
    for name in [
        "Faktura 1.pdf",
        "faktura 2.txt",
        "Ujęcie.mov",
        "notatka.txt",
    ] {
        std::fs::write(format!(r"{dir}\{name}"), "x").unwrap();
    }
    unsafe {
        OleInitialize(None)?;
    }
    let hwnd = create(&dir)?;
    let a = app().unwrap();
    pump_until("folder", || count(&a) == 5);
    let type_in = |text: &str| unsafe {
        let _ = SetWindowTextW(a.filter.edit, &HSTRING::from(text));
    };
    a.action(crate::filter::BUTTON)?;
    assert!(unsafe { IsWindowVisible(a.filter.edit) }.as_bool());
    a.list().pick(&["notatka.txt", "Faktura 1.pdf"]);
    type_in("fakt");
    assert_eq!(count(&a), 3);
    // Whatever is out of sight must not stay selected and get deleted.
    assert_eq!(a.list().selected().len(), 1);
    type_in("ZOLTE");
    assert_eq!(a.list().names(), ["Faktury żółte"]);
    type_in("*.mov");
    assert_eq!(a.list().names(), ["Ujęcie.mov"]);
    type_in("txt fak");
    assert_eq!(a.list().names(), ["faktura 2.txt"]);
    println!("OK: fragmenty nazw, bez polskich znaków, zaznaczenie tylko widocznych");

    std::fs::write(format!(r"{dir}\faktura 3.txt"), "x").unwrap();
    std::fs::write(format!(r"{dir}\inny.txt"), "x").unwrap();
    pump_until("nowy plik", || a.list().filtered() == (2, 7));
    a.list().want(vec!["inny.txt".into()], false);
    pump_until("nowy plik poza filtrem", || count(&a) == 7);
    assert!(selected(&a).ends_with("inny.txt"));
    assert!(!unsafe { IsWindowVisible(a.filter.edit) }.as_bool());
    println!("OK: zmiany na dysku i plik spoza filtra");

    a.show_filter(true);
    type_in("mov");
    assert!(a.filter_key(a.filter.edit, VK_RETURN, false).unwrap());
    assert!(selected(&a).ends_with("Ujęcie.mov"));
    assert!(a.filter_key(a.list().hwnd, VK_ESCAPE, false).unwrap());
    assert_eq!(count(&a), 7);
    a.show_filter(true);
    type_in("mov");
    a.list().open(&root);
    pump_until("inny folder", || a.list().path() == root);
    a.list().open(&dir);
    pump_until("powrót", || a.list().path() == dir);
    assert_eq!(count(&a), 7);
    println!("OK: Enter, Escape i zmiana folderu");
    std::mem::drop(a);
    finish(hwnd);
    Ok(())
}
