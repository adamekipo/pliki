// Counting the space taken by folders.
use super::*;

#[test]
#[ignore = "wymaga EXPLORER_TEST_ROOT z test_workspace.ps1"]
fn window() -> Result<()> {
    use std::fs;
    let root = std::env::var("EXPLORER_TEST_ROOT").unwrap();
    let dir = format!(r"{root}\Rozmiary");
    for (name, count) in [("Mały", 3), ("Wielki żółty", 300), ("Średni", 40)] {
        for i in 0..count {
            let deep = format!(r"{dir}\{name}\a{}\b", i % 7);
            fs::create_dir_all(&deep).unwrap();
            fs::write(format!(r"{deep}\{i}.bin"), vec![0u8; 10_240]).unwrap();
        }
    }
    fs::create_dir(format!(r"{dir}\Pusty")).unwrap();
    // A link back to the top must be counted neither twice nor forever.
    let link = std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .args([format!(r"{dir}\Mały\pętla"), dir.clone()])
        .output()
        .unwrap();
    assert!(link.status.success());
    unsafe {
        OleInitialize(None)?;
    }
    let hwnd = create(&dir)?;
    let a = app().unwrap();
    pump_until("folder", || count(&a) == 4);
    let shown = |name: &str| crate::sizes::text(&format!(r"{dir}\{name}"));
    assert_eq!(shown("Mały"), None);
    let start = Instant::now();
    menu::shortcut(&a, VK_S, true, true, false);
    let sorted = ["Wielki żółty", "Średni", "Mały", "Pusty"];
    pump_until("rozmiary", || a.list().names() == sorted);
    println!("OK: policzone i od największego {:?}", start.elapsed());
    assert_eq!(shown("Mały").unwrap(), "30,0 KB");
    assert_eq!(shown("Wielki żółty").unwrap(), "2,9 MB");
    assert_eq!(shown("Pusty").unwrap(), "0 B");
    a.list().open(&root);
    pump_until("wyżej", || a.list().path() == root);
    a.list().open(&dir);
    pump_until("powrót", || a.list().path() == dir);
    wait(200);
    assert_eq!(a.list().names(), sorted);
    println!("OK: wynik zostaje po powrocie do folderu");
    crate::sizes::forget(&dir);
    assert_eq!(shown("Mały"), None);
    a.list().pick(&["Średni"]);
    menu::shortcut(&a, VK_S, true, true, false);
    pump_until("jeden", || shown("Średni").is_some_and(|s| s == "400 KB"));
    assert_eq!(shown("Mały"), None);
    println!("OK: tylko zaznaczony folder");
    std::mem::drop(a);
    finish(hwnd);
    fs::remove_dir(format!(r"{dir}\Mały\pętla")).unwrap();
    Ok(())
}
