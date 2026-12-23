// Looking at files without opening them.
use super::*;

fn picture() -> Vec<u8> {
    let (w, h) = (640u32, 480u32);
    let mut bytes = b"BM".to_vec();
    let numbers = [
        54 + w * h * 4,
        0,
        54,
        40,
        w,
        h,
        1 | 32 << 16,
        0,
        0,
        0,
        0,
        0,
        0,
    ];
    bytes.extend(numbers.iter().flat_map(|n| n.to_le_bytes()));
    bytes.extend((0..w * h).flat_map(|i| (i | 0xff000000).to_le_bytes()));
    bytes
}
fn silence() -> Vec<u8> {
    let (rate, size) = (8000u32, 8000u32 * 5);
    let mut bytes = b"RIFF".to_vec();
    bytes.extend((36 + size).to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    for n in [16, 1 | 1 << 16, rate, rate, 1 | 8 << 16] {
        bytes.extend(n.to_le_bytes());
    }
    bytes.extend(b"data");
    bytes.extend(size.to_le_bytes());
    bytes.resize(44 + size as usize, 128);
    bytes
}
fn document() -> Vec<u8> {
    let objects = [
        "<</Type/Catalog/Pages 2 0 R>>",
        "<</Type/Pages/Kids[3 0 R 4 0 R]/Count 2>>",
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 300]>>",
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 300]>>",
    ];
    let mut text = String::from("%PDF-1.4\n");
    let mut table = String::from("0000000000 65535 f \n");
    for (i, object) in objects.iter().enumerate() {
        table += &format!("{:010} 00000 n \n", text.len());
        text += &format!("{} 0 obj{object}endobj\n", i + 1);
    }
    let start = text.len();
    text += &format!("xref\n0 5\n{table}trailer<</Size 5/Root 1 0 R>>\nstartxref\n{start}\n%%EOF");
    text.into_bytes()
}

#[test]
#[ignore = "wymaga EXPLORER_TEST_ROOT z test_workspace.ps1"]
fn window() -> Result<()> {
    let root = std::env::var("EXPLORER_TEST_ROOT").unwrap();
    let dir = format!(r"{root}\Podgląd");
    std::fs::create_dir(&dir).unwrap();
    for (name, bytes) in [
        ("1.txt", "Zażółć\ngęślą".as_bytes().to_vec()),
        ("2.bmp", picture()),
        ("3.pdf", document()),
        ("4.wav", silence()),
        ("5.mp3", b"to nie jest dzwiek".to_vec()),
        ("6.bin", vec![0; 1000]),
    ] {
        std::fs::write(format!(r"{dir}\{name}"), bytes).unwrap();
    }
    unsafe {
        OleInitialize(None)?;
    }
    let hwnd = create(&dir)?;
    let a = app().unwrap();
    pump_until("folder", || a.list.path() == dir && count(&a) == 6);
    let press = |key: VIRTUAL_KEY| {
        dispatch(&MSG {
            hwnd: a.list.hwnd,
            message: WM_KEYDOWN,
            wParam: WPARAM(key.0 as usize),
            ..Default::default()
        });
    };
    let shows = |text: &str| {
        let start = Instant::now();
        pump_until(text, || {
            let state = a.preview_state();
            if start.elapsed() > Duration::from_secs(7) {
                println!("INFO jest: {state}");
                std::thread::sleep(Duration::from_millis(300));
            }
            state == text
        });
    };
    // Unlike a mouse, picking in a test leaves the keyboard focus nowhere.
    press(VK_HOME);
    let start = Instant::now();
    press(VK_SPACE);
    shows("1.txt: Zażółć\r\ngęślą");
    println!("OK: tekst po {:?}", start.elapsed());
    press(VK_DOWN);
    shows("2.bmp: obraz true 640 × 480");
    println!("OK: strzałka przechodzi do obrazu");
    press(VK_RIGHT);
    shows("3.pdf: strona 0 z 2");
    press(VK_NEXT);
    shows("3.pdf: strona 1 z 2");
    press(VK_NEXT);
    println!("OK: strony PDF");
    press(VK_DOWN);
    shows("4.wav: gra true, błąd false");
    println!("OK: dźwięk gra");
    press(VK_DOWN);
    shows("5.mp3: gra false, błąd true");
    println!("OK: uszkodzony dźwięk nie psuje podglądu");
    press(VK_DOWN);
    wait(200);
    shows("5.mp3: gra false, błąd true");
    press(VK_UP);
    shows("4.wav: gra true, błąd false");
    println!("OK: strzałka pomija pliki bez podglądu");
    press(VK_SPACE);
    assert_eq!(a.preview_state(), "zamknięty");
    println!("OK: spacja zamyka");
    a.list.pick(&["6.bin"]);
    press(VK_SPACE);
    assert_eq!(a.preview_state(), "zamknięty");
    println!("OK: inne rodzaje plików bez podglądu");

    // A played file can be removed at once.
    a.list.pick(&["4.wav"]);
    press(VK_SPACE);
    shows("4.wav: gra true, błąd false");
    a.close_preview();
    std::fs::remove_file(format!(r"{dir}\4.wav")).unwrap();
    println!("OK: plik wolny zaraz po zamknięciu");
    std::fs::write(format!(r"{dir}\7.md"), "# Żółw\n\n- **raz**\n").unwrap();
    pump_until("nowy plik", || {
        a.list.pick(&["7.md"]);
        let file = a.list.focused_file();
        file.is_some_and(|(_, entry)| entry.name == "7.md")
    });
    press(VK_SPACE);
    let formatted = || a.preview_state().replace(['\r', '\n'], "|");
    pump_until("markdown", || formatted().starts_with("7.md: Żółw|"));
    assert!(formatted().contains("raz") && !formatted().contains("**"));
    println!("OK: sformatowany Markdown");
    a.close_preview();
    a.list.pick(&["1.txt"]);
    a.show_preview();
    a.list.open(&root);
    pump_until("inny folder", || a.list.path() == root);
    assert_eq!(a.preview_state(), "zamknięty");
    println!("OK: zmiana folderu zamyka podgląd");
    std::mem::drop(a);
    finish(hwnd);
    Ok(())
}

// How long the user waits for each kind of file. The copies are new to Windows.
#[test]
#[ignore = "pomiar, wymaga EXPLORER_SPEED_DIRS z plikami"]
fn speed() -> Result<()> {
    let root = std::env::var("EXPLORER_TEST_ROOT").unwrap();
    let dir = format!(r"{root}\Pomiar");
    std::fs::create_dir(&dir).unwrap();
    let from = std::env::var("EXPLORER_SPEED_DIRS").unwrap();
    let mut names = Vec::new();
    for file in std::fs::read_dir(from).unwrap().flatten() {
        std::fs::copy(
            file.path(),
            std::path::Path::new(&dir).join(file.file_name()),
        )
        .unwrap();
        names.push(file.file_name().into_string().unwrap());
    }
    names.sort();
    unsafe {
        OleInitialize(None)?;
    }
    let hwnd = create(&dir)?;
    let a = app().unwrap();
    pump_until("folder", || a.list.path() == dir);
    for name in &names {
        let mut times = Vec::new();
        for _ in 0..3 {
            a.list.pick(&[name]);
            let start = Instant::now();
            a.show_preview();
            let call = start.elapsed();
            pump_until(name, || a.preview_ready());
            times.push((call, start.elapsed()));
            wait(700);
            a.close_preview();
        }
        println!("INFO {name}: {times:.1?}");
    }
    a.list.step(true, |_| true);
    a.show_preview();
    wait(900);
    let start = Instant::now();
    a.list.step(true, |_| true);
    pump_until("następny", || a.preview_ready());
    println!("INFO strzałka do następnego: {:.1?}", start.elapsed());
    if let Some(name) = names.iter().find(|name| name.ends_with(".pdf")) {
        a.close_preview();
        a.list.pick(&[name]);
        a.show_preview();
        wait(900);
        for _ in 0..3 {
            let start = Instant::now();
            a.preview_key(a.list.hwnd, VK_NEXT, false);
            pump_until("strona", || a.preview_ready());
            println!("INFO następna strona PDF: {:.1?}", start.elapsed());
            wait(500);
        }
    }
    std::mem::drop(a);
    finish(hwnd);
    Ok(())
}
