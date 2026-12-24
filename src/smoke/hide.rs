// Hiding items from the page of recent places and bringing them back.
use super::*;

#[test]
#[ignore = "wymaga EXPLORER_TEST_ROOT z test_workspace.ps1"]
fn window() -> Result<()> {
    let root = std::env::var("EXPLORER_TEST_ROOT").unwrap();
    unsafe {
        OleInitialize(None)?;
    }
    let files: Vec<_> = (0..4).map(|i| format!(r"{root}\Tajne {i}.txt")).collect();
    for file in &files {
        std::fs::write(file, "x").unwrap();
        places::record(file);
    }
    let folder = format!(r"{root}\Miejsce");
    std::fs::create_dir(&folder).unwrap();
    places::record(&folder);
    let hwnd = create(RECENT)?;
    let a = app().unwrap();
    pump_until("ostatnie", || count(&a) == 5);
    a.list().pick(&["Tajne 1.txt", "Tajne 3.txt", "Miejsce"]);
    menu::execute(&a, menu::HIDE)?;
    pump_until("ukryte", || count(&a) == 2);
    // Opening it again does not reveal it.
    places::record(&files[1]);
    a.list().refresh();
    wait(300);
    assert_eq!(count(&a), 2);
    assert!(std::path::Path::new(&files[1]).is_file());
    println!("OK: ukryte pozycje znikają z Ostatnich, pliki zostają");
    menu::execute(&a, menu::SHOW_HIDDEN)?;
    pump_until("przywrócone", || count(&a) == 5);
    println!("OK: przywrócenie ukrytych");
    std::mem::drop(a);
    finish(hwnd);
    Ok(())
}
