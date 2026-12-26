use super::*;
use rename::{Batch, Rules};
use std::time::{Duration, Instant};

fn median(mut f: impl FnMut()) -> Duration {
    f();
    let mut samples = (0..7)
        .map(|_| {
            let now = Instant::now();
            f();
            now.elapsed()
        })
        .collect::<Vec<_>>();
    samples.sort();
    samples[3]
}
#[test]
#[ignore = "uses test_workspace.ps1 -Large; tools/test_tools.ps1"]
fn native_tools() -> io::Result<()> {
    let root = PathBuf::from(std::env::var_os("EXPLORER_TEST_ROOT").unwrap());
    assert!(root.join(".explorer-test-workspace").is_file());
    let dir = root.join("5000 plikow");
    let paths: Vec<_> = fs::read_dir(&dir)?
        .map(|e| e.unwrap().path().display().to_string())
        .collect();
    assert_eq!(paths.len(), 5000);
    let batch = Batch::read(dir.to_str().unwrap(), &paths)?;
    let rules = Rules {
        prefix: "Nowy ".into(),
        ..Default::default()
    };
    let elapsed = median(|| {
        let (names, conflict, n) = batch.preview(&rules);
        assert!(conflict.is_none());
        assert_eq!(n, 5000);
        std::hint::black_box(names);
    });
    println!("F2 preview 5000 files: {elapsed:?}");
    let at = root.join("Żółty Łódź.PNG");
    fs::copy(root.join("test.png"), &at)?;
    let a = at.display().to_string();
    let batch = Batch::read(root.to_str().unwrap(), std::slice::from_ref(&a))?;
    let (targets, conflict, _) = batch.preview(&Rules {
        plain: true,
        ..Default::default()
    });
    assert_eq!(targets, ["Zolty Lodz.PNG"]);
    assert_eq!(conflict, None);
    let (seo, _, _) = batch.preview(&Rules {
        seo: true,
        number: true,
        ..Default::default()
    });
    assert_eq!(seo, ["zolty-lodz-001.PNG"]);
    fs::write(root.join(&targets[0]), b"keep")?;
    assert!(rename::commit(std::slice::from_ref(&a), &targets).is_err());
    assert_eq!(fs::read(root.join(&targets[0]))?, b"keep");
    assert!(at.exists());
    let elapsed = median(|| {
        change(Change::Add(vec![a.clone()]));
        finish();
        assert_eq!(shelf().unwrap(), [a.as_str()]);
    });
    println!("shelf including worker + disk flush: {elapsed:?}");
    change(Change::Remove(vec![a.clone()]));
    finish();
    assert!(shelf()?.is_empty());
    assert!(at.exists());
    rename::commit(&[a], &seo)?;
    assert!(root.join(&seo[0]).exists());

    let db = index::get(dir.to_str().unwrap());
    let start = Instant::now();
    db.update();
    while db.revision() == 0 {
        assert!(start.elapsed() < Duration::from_secs(30));
        thread::sleep(Duration::from_millis(1));
    }
    println!("first index update: {:?}", start.elapsed());
    assert_eq!(db.query("plik-0001", false, || false).0.len(), 1);
    assert_eq!(db.query("", true, || false).0.len(), 500);
    let cases = root.join("index-changes");
    fs::create_dir(&cases)?;
    let tracked = index::get(cases.to_str().unwrap());
    tracked.update();
    while tracked.revision() == 0 {
        assert!(start.elapsed() < Duration::from_secs(30));
        thread::sleep(Duration::from_millis(1));
    }
    let folder = cases.join("folder");
    let file = folder.join("ŁÓDŹ.txt");
    let patch = |query: &str, count: usize| {
        let now = Instant::now();
        index::changed(Some(&[crate::watch::key(cases.to_str().unwrap())].into()));
        loop {
            tracked.update();
            if tracked.query(query, false, || false).0.len() == count
                && tracked.query("", true, || false).0.len() == count
            {
                break;
            }
            assert!(now.elapsed() < Duration::from_secs(5));
            thread::sleep(Duration::from_millis(5));
        }
    };
    fs::create_dir(&folder)?;
    fs::write(&file, b"visible")?;
    patch("łódź", 1);
    fs::remove_file(file)?;
    fs::remove_dir(folder)?;
    patch("łódź", 0);
    let image = root.join("test.png");
    let mut pngs = Vec::new();
    for i in 0..50 {
        let path = root.join(format!("dimensions-{i}.png"));
        fs::copy(&image, &path)?;
        pngs.push(path.display().to_string());
    }
    let elapsed = median(|| {
        for p in &pngs {
            assert_eq!(crate::work::metadata(p).unwrap(), "640×480");
        }
    });
    println!("50 PNG dimensions: {elapsed:?}");
    let img = image.display().to_string();
    for format in ["jpg", "png", "webp", "avif"] {
        files::convert(std::slice::from_ref(&img), format, 0)?;
        assert!(
            root.join(format!("test - kopia.{format}"))
                .metadata()?
                .len()
                > 0
        );
        assert!(files::convert(std::slice::from_ref(&img), format, 0).is_err());
    }
    files::convert(std::slice::from_ref(&img), "webp", 6000)?;
    assert!(root.join("test - mniejszy.webp").metadata()?.len() <= 6000);
    files::convert(
        &[root.join("test.mp4").display().to_string()],
        "mp4",
        120000,
    )?;
    assert!(root.join("test - mniejszy.mp4").metadata()?.len() <= 120000);
    let sub = root.join("folder");
    fs::create_dir(&sub)?;
    let nested = sub.join("test.png");
    fs::copy(&image, &nested)?;
    let output = root.join("pack.zip");
    let sources = [img.clone(), sub.display().to_string()];
    files::zip(&sources, &output, false)?;
    assert!(files::zip(&sources, &output, false).is_err());
    assert!(files::zip(&sources, &root.join("flat.zip"), true).is_err());
    assert!(!root.join("flat.zip").exists());
    let other = sub.join("Zażółć kopia.png");
    fs::copy(&image, &other)?;
    files::zip(
        &[img, other.display().to_string()],
        &root.join("multi.zip"),
        false,
    )?;
    Ok(())
}
