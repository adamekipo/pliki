// Thousands of files must not hold the window, and changes made by other
// programs must show at once.
use super::*;
use crate::{disk, drop, places, shell};
use std::fs;
use windows::core::s;

fn root() -> String {
    std::env::var("EXPLORER_TEST_ROOT").unwrap()
}
fn begin(path: &str) -> Result<(HWND, std::rc::Rc<App>)> {
    unsafe {
        OleInitialize(None)?;
    }
    let hwnd = create(path)?;
    let a = app().unwrap();
    pump_until("start", || a.list().path() == path);
    Ok((hwnd, a))
}
fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.
}
// Runs the window until it is ready and gives the longest time it was busy.
fn busy(label: &str, mut ready: impl FnMut() -> bool) -> f64 {
    let (start, mut longest) = (Instant::now(), 0.);
    while !ready() {
        let mut msg = MSG::default();
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            let one = Instant::now();
            dispatch(&msg);
            longest = f64::max(longest, ms(one));
        }
        assert!(start.elapsed() < Duration::from_secs(8), "timeout: {label}");
        std::thread::sleep(Duration::from_millis(1));
    }
    longest
}

#[test]
#[ignore = "test_workspace.ps1 -Large, separate Windows clipboard"]
fn sort_and_png() -> Result<()> {
    isolated("smoke::changes::sort_and_png", || {
        use windows::Win32::System::DataExchange::*;
        let base = root();
        assert!(
            std::path::Path::new(&base)
                .join(".explorer-test-workspace")
                .is_file()
        );
        let dir = format!(r"{base}\5000 plikow");
        let (hwnd, a) = begin(&dir)?;
        pump_until("all", || count(&a) == 5000);
        wait(200);
        a.list().pick(&["plik-0040.txt"]);
        let click = || {
            let notification = NMLISTVIEW {
                hdr: NMHDR {
                    hwndFrom: a.list().hwnd,
                    code: LVN_COLUMNCLICK,
                    ..Default::default()
                },
                iSubItem: 0,
                ..Default::default()
            };
            a.list()
                .notify(LPARAM(&notification as *const _ as isize), &a.fonts);
        };
        click();
        pump_until("descending", || a.list().names()[0] == "plik-5000.txt");
        assert!(selected(&a).ends_with("plik-0040.txt"));
        click();
        pump_until("ascending", || a.list().names()[0] == "plik-0001.txt");
        click();
        let empty = format!(r"{base}\Pusty folder");
        a.list().open(&empty);
        pump_until("empty", || a.list().path() == empty && count(&a) == 0);
        wait(150);
        assert_eq!(count(&a), 0);
        unsafe {
            let dc = GetDC(None);
            let bitmap = CreateCompatibleBitmap(dc, 17, 13);
            ReleaseDC(None, dc);
            assert!(!bitmap.is_invalid());
            OpenClipboard(Some(hwnd))?;
            EmptyClipboard()?;
            SetClipboardData(CF_BITMAP.0.into(), Some(HANDLE(bitmap.0)))?;
            CloseClipboard()?;
        }
        assert!(toolbox::bitmap());
        menu::execute(&a, menu::PASTE)?;
        pump_until("PNG inline rename", || a.list().editing());
        toolbox::finish();
        let path = std::path::Path::new(&empty).join(&a.list().names()[0]);
        assert_eq!(::image::image_dimensions(path).unwrap(), (17, 13));
        a.list().end_edit(false);
        drop(a);
        finish(hwnd);
        Ok(())
    })
}

// On its own window station, so the clipboard of the user stays untouched.
#[test]
#[ignore]
fn many() -> Result<()> {
    isolated("smoke::changes::many", many_inside)
}
fn many_inside() -> Result<()> {
    let root = root();
    let dir = format!(r"{root}\5000 plikow");
    let (hwnd, a) = begin(&dir)?;
    pump_until("all", || count(&a) == 5000);
    a.list().select_all();
    let paths: Vec<String> = a.list().selected().into_iter().map(|(p, _)| p).collect();
    for (id, cut) in [(menu::COPY, false), (menu::CUT, true)] {
        let start = Instant::now();
        menu::execute(&a, id)?;
        let copied = ms(start);
        let start = Instant::now();
        let found = jobs::clipboard(hwnd);
        let read = ms(start);
        assert!(found == Some((paths.clone(), cut)));
        println!(
            "OK: schowek 5000 plików, wycinanie {cut}: zapis {copied:.1} ms, odczyt {read:.1} ms"
        );
        assert!(copied < 100. && read < 100.);
    }
    for n in [1, 4, 50, 200, 201] {
        let start = Instant::now();
        jobs::to_clipboard(hwnd, &paths[..n], false)?;
        println!("INFO schowek {n} plików: {:.1} ms", ms(start));
    }
    let start = Instant::now();
    let data = shell::dragged(&paths)?;
    let took = ms(start);
    assert!(drop::files(&data) == paths);
    println!("OK: początek przeciągania 5000 plików: {took:.1} ms");
    assert!(took < 100.);
    let few = shell::dragged(&paths[..3])?;
    assert_eq!(drop::files(&few), paths[..3]);
    let start = Instant::now();
    unsafe { assert_eq!(shell::items(&paths)?.GetCount()?, 5000) };
    println!("OK: 5000 plików dla Windows: {:.0} ms", ms(start));

    // Windows itself must understand what we put on the clipboard.
    let (one, other) = (format!(r"{root}\Schowek"), format!(r"{root}\Skróty"));
    for dir in [&one, &other] {
        fs::create_dir(dir).unwrap();
    }
    jobs::to_clipboard(hwnd, &paths[..2], false)?;
    shell::invoke(&shell::background(&one, hwnd)?, s!("paste"), hwnd)?;
    let files = |dir: &str| fs::read_dir(dir).unwrap().count();
    pump_until("wklejanie przez Windows", || files(&one) == 2);
    assert!(fs::exists(&paths[0]).unwrap());
    shell::invoke(&shell::background(&other, hwnd)?, s!("pastelink"), hwnd)?;
    pump_until("skróty przez Windows", || files(&other) == 2);
    println!("OK: Windows wkleja nasze pliki i skróty do nich");
    std::mem::drop((data, few, a));
    finish(hwnd);
    Ok(())
}

#[test]
#[ignore]
fn fresh() -> Result<()> {
    let root = root();
    let above = format!(r"{root}\Nad");
    let dir = format!(r"{above}\Otwarty");
    fs::create_dir_all(&dir).unwrap();
    for i in 0..5000 {
        fs::write(format!(r"{dir}\plik {i:04}.txt"), "").unwrap();
    }
    let (hwnd, a) = begin(&dir)?;
    pump_until("all", || count(&a) == 5000);
    wait(1500);
    let mut all = Vec::new();
    for i in 0..12 {
        let name = format!("obcy {i}.txt");
        let start = Instant::now();
        fs::write(format!(r"{dir}\{name}"), "x").unwrap();
        pump_until("obcy", || a.list().names().contains(&name));
        all.push(ms(start));
        wait(1100);
    }
    all.sort_by(f64::total_cmp);
    println!(
        "OK: plik z innego programu widoczny po {:.0} ms, najdłużej {:.0} ms",
        all[6], all[11]
    );
    assert!(all[6] < 150.);

    // Rows move, and everything that was chosen stays chosen.
    a.list().select_all();
    let before = a.list().selected().len();
    fs::write(format!(r"{dir}\aaa.txt"), "x").unwrap();
    let longest = busy("aaa", || count(&a) == before + 1);
    let chosen = a.list().selected();
    assert!(chosen.len() == before && chosen.iter().all(|(path, _)| !path.ends_with("aaa.txt")));
    println!("OK: odświeżenie przy {before} zaznaczonych zajęło okno na {longest:.0} ms");
    assert!(longest < 100.);
    fs::remove_file(format!(r"{dir}\aaa.txt")).unwrap();
    fs::remove_file(format!(r"{dir}\obcy 0.txt")).unwrap();
    pump_until("mniej", || count(&a) == before - 1);
    assert_eq!(a.list().selected().len(), before - 1);
    a.list()
        .pick(&["obcy 5.txt", "plik 0007.txt", "plik 4999.txt"]);
    for name in ["plik 0001.txt", "plik 4999.txt"] {
        fs::remove_file(format!(r"{dir}\{name}")).unwrap();
    }
    fs::write(format!(r"{dir}\bbb.txt"), "").unwrap();
    pump_until("zmiany", || count(&a) == before - 2);
    let names = a.list().selected().into_iter();
    let names: Vec<_> = names
        .map(|(path, _)| places::label(&path).to_string())
        .collect();
    assert_eq!(names, ["obcy 5.txt", "plik 0007.txt"]);
    println!("OK: zaznaczenie zostaje na tych samych plikach");

    // Listening does not stop anybody from renaming a folder above.
    let moved = format!(r"{root}\Przeniesiony");
    // Somebody may still be reading the folder.
    pump_until("zmiana nazwy wyżej", || {
        wait(20);
        fs::rename(&above, &moved).is_ok()
    });
    pump_until("najbliższy istniejący", || a.list().path() == root);
    println!("OK: zmiana nazwy folderu wyżej działa, lista przechodzi do najbliższego");

    // Files made all the time leave most of the time to the window.
    a.list().open(&format!(r"{moved}\Otwarty"));
    pump_until("znowu", || count(&a) == before - 2);
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let writer = std::thread::spawn({
        let (stop, moved) = (stop.clone(), moved.clone());
        move || {
            let mut n = 0;
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                fs::write(format!(r"{moved}\Otwarty\nowy {n:05}.dat"), "").unwrap();
                n += 1;
                std::thread::sleep(Duration::from_millis(5));
            }
            n
        }
    });
    let (start, mut shown, mut last) = (Instant::now(), 0, 0);
    let longest = busy("ciągłe zmiany", || {
        let now = count(&a);
        shown += (now != last) as i32;
        last = now;
        start.elapsed() > Duration::from_secs(4)
    });
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let made = writer.join().unwrap();
    pump_until("wszystkie", || count(&a) == before - 2 + made);
    println!("OK: ciągłe zmiany: lista odświeżona {shown} razy w 4 s, najdłużej {longest:.0} ms");
    assert!(shown > 8);
    std::mem::drop(a);
    finish(hwnd);
    Ok(())
}

#[test]
#[ignore]
fn tree() -> Result<()> {
    let root = root();
    fs::create_dir_all(format!(r"{root}\Alfa\a1\a2")).unwrap();
    fs::create_dir_all(format!(r"{root}\Beta\b1")).unwrap();
    let (hwnd, a) = begin(&root)?;
    let inner = format!(r"{root}\Alfa\a1\a2");
    a.list().open(&format!(r"{root}\Alfa\a1"));
    pump_until("a1", || a.sidebar.has(&inner));
    let beta = format!(r"{root}\Beta");
    a.list().open(&beta);
    pump_until("b1", || a.sidebar.has(&format!(r"{beta}\b1")));
    wait(300);
    let other = format!(r"{beta}\obcy");
    fs::create_dir(&other).unwrap();
    pump_until("obcy w drzewie", || a.sidebar.has(&other));
    let renamed = format!(r"{beta}\nowa nazwa");
    fs::rename(&other, &renamed).unwrap();
    pump_until("nowa nazwa w drzewie", || {
        a.sidebar.has(&renamed) && !a.sidebar.has(&other)
    });
    fs::remove_dir(&renamed).unwrap();
    pump_until("usunięty z drzewa", || !a.sidebar.has(&renamed));
    println!("OK: drzewo widzi foldery innych programów");
    menu::execute(&a, menu::CREATE)?;
    pump_until("nowy", || a.sidebar.has(&format!(r"{beta}\Nowy folder")));
    a.list().end_edit(false);
    a.sidebar.refresh(&beta);
    wait(400);
    assert!(a.sidebar.has(&inner));
    println!("OK: nowy folder i F5 nie zwijają drzewa");
    // A folder that was open goes away together with what is in it.
    a.list().open(&inner);
    pump_until("a2", || a.list().path() == inner);
    fs::remove_dir_all(format!(r"{root}\Alfa")).unwrap();
    pump_until("lista wyżej", || a.list().path() == root);
    pump_until("Alfa poza drzewem", || {
        !a.sidebar.has(&format!(r"{root}\Alfa"))
    });
    println!("OK: usunięcie otwartej gałęzi prowadzi do istniejącego folderu");
    std::mem::drop(a);
    finish(hwnd);
    Ok(())
}

#[test]
#[ignore]
fn odd_names() -> Result<()> {
    let root = root();
    let (hwnd, a) = begin(&root)?;
    for name in ["kropka.", "spacja "] {
        let path = format!(r"{root}\{name}");
        fs::create_dir_all(format!(r"\\?\{path}\w środku")).unwrap();
        fs::write(format!(r"\\?\{path}\plik.txt"), "x").unwrap();
        assert_eq!(disk::resolve(&path).as_deref(), Some(path.as_str()));
        pump_until("widoczny", || a.list().names().iter().any(|n| n == name));
        a.list().open(&path);
        pump_until("otwarty", || a.list().path() == path && count(&a) == 2);
        pump_until("w drzewie", || a.sidebar.has(&format!(r"{path}\w środku")));
        a.list().open(&root);
        pump_until("z powrotem", || a.list().path() == root);
        fs::remove_dir_all(format!(r"\\?\{path}")).unwrap();
        pump_until("usunięty", || !a.list().names().iter().any(|n| n == name));
        println!("OK: folder {name:?} otwiera się");
    }
    std::mem::drop(a);
    finish(hwnd);
    Ok(())
}

#[test]
#[ignore]
fn showing() -> Result<()> {
    let root = root();
    for i in 0..3 {
        fs::write(format!(r"{root}\tekst {i}.txt"), "x".repeat(2000)).unwrap();
    }
    let (hwnd, a) = begin(&root)?;
    pump_until("pliki", || {
        a.list().names().iter().any(|n| n == "tekst 2.txt")
    });
    let mut all = Vec::new();
    for i in 0..60 {
        a.list().pick(&[&format!("tekst {}.txt", i % 3)]);
        // Windows stops for longer after a pause.
        wait(if i % 4 == 0 { 700 } else { 60 });
        awake::poke(hwnd);
        let start = Instant::now();
        a.show_preview();
        let shown = ms(start);
        pump_until("treść", || a.preview_ready());
        let ready = ms(start);
        wait(40);
        let start = Instant::now();
        a.close_preview();
        all.push((shown, ms(start), ready));
    }
    println!("OK: pierwszy podgląd otwarty w {:.0} ms", all[0].0);
    let most = |times: &mut dyn Iterator<Item = f64>| times.fold(0., f64::max);
    let (open, close) = (
        most(&mut all[1..].iter().map(|t| t.0)),
        most(&mut all.iter().map(|t| t.1)),
    );
    println!(
        "OK: 59 następnych: otwarcie najwyżej {open:.0} ms, zamknięcie najwyżej {close:.0} ms"
    );
    let mut ready: Vec<f64> = all.iter().map(|t| t.2).collect();
    ready.sort_by(f64::total_cmp);
    println!(
        "OK: gotowa treść: mediana {:.0} ms, ponad 100 ms {} razy na 60",
        ready[30],
        ready.iter().filter(|t| **t > 100.).count()
    );
    assert!(open < 100. && close < 100. && ready[30] < 60.);
    std::mem::drop(a);
    finish(hwnd);
    Ok(())
}
