// Files dropped on folders, tabs and the tree, and the button for a new folder.
use super::*;
use crate::drop::{Target, Zone, mark};
use std::{fs, path::PathBuf};
use windows::Win32::System::{Com::IDataObject, SystemServices::*};

const LEFT: MODIFIERKEYS_FLAGS = MK_LBUTTON;

pub(super) struct Drag {
    target: IDropTarget,
    data: IDataObject,
    keys: MODIFIERKEYS_FLAGS,
    at: POINTL,
}
impl Drag {
    // Files over a point of a window, without touching the real mouse.
    pub(super) fn over(
        hwnd: HWND,
        zone: Zone,
        data: &IDataObject,
        point: POINT,
        copy: bool,
    ) -> Self {
        let mut point = point;
        unsafe {
            let _ = ClientToScreen(hwnd, &mut point);
        }
        let drag = Self {
            target: Target::make(hwnd, zone),
            data: data.clone(),
            keys: if copy { LEFT | MK_CONTROL } else { LEFT },
            at: POINTL {
                x: point.x,
                y: point.y,
            },
        };
        let mut effect = all();
        unsafe {
            let (data, at) = (&drag.data, drag.at);
            drag.target
                .DragEnter(data, drag.keys, at, &mut effect)
                .unwrap();
        }
        drag
    }
    fn stay(&self) -> DROPEFFECT {
        let mut effect = all();
        unsafe {
            let target = &self.target;
            target.DragOver(self.keys, self.at, &mut effect).unwrap();
        }
        effect
    }
    pub(super) fn drop(self) {
        let mut effect = all();
        self.stay();
        let up = MODIFIERKEYS_FLAGS(self.keys.0 & !LEFT.0);
        unsafe {
            let target = &self.target;
            target.Drop(&self.data, up, self.at, &mut effect).unwrap();
        }
    }
    fn leave(self) {
        unsafe { self.target.DragLeave() }.unwrap();
    }
}
fn all() -> DROPEFFECT {
    DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK
}

#[test]
#[ignore = "wymaga EXPLORER_TEST_ROOT z test_workspace.ps1"]
fn dragging() -> Result<()> {
    let root = PathBuf::from(std::env::var("EXPLORER_TEST_ROOT").unwrap());
    let text = |p: &std::path::Path| p.display().to_string();
    let (from, to) = (root.join("Przeciąganie"), root.join("Miejsce docelowe"));
    fs::create_dir_all(from.join("Album")).unwrap();
    fs::create_dir(&to).unwrap();
    for name in ["a.txt", "b.txt", "c.txt", "d.txt"] {
        fs::write(from.join(name), name).unwrap();
    }
    unsafe {
        OleInitialize(None)?;
    }
    let hwnd = create(&text(&from))?;
    let a = app().unwrap();
    a.restore_tabs(&text(&from), false);
    pump_until("from", || a.list().path() == text(&from) && count(&a) == 5);
    let tab = |index: usize| {
        let (strip, at) = a.tab_point(index, false);
        let (x, y) = (at.0 as i16 as i32, (at.0 >> 16) as i16 as i32);
        (strip, POINT { x, y })
    };
    // As if the drag began in this window.
    let hold = |names: &[&str]| {
        let paths: Vec<_> = names.iter().map(|name| text(&from.join(name))).collect();
        let data = shell::data(&paths).unwrap();
        *a.list().dragged.borrow_mut() = paths;
        data
    };
    let release = || {
        a.list().dragged.borrow_mut().clear();
        pump_until("done", || !a.jobs.busy());
    };

    // A folder on the list.
    let names = a.list().names();
    let row = names.iter().position(|name| name == "Album").unwrap();
    let mut rect = RECT::default();
    unsafe {
        let area = Some(LPARAM(&mut rect as *mut _ as isize));
        SendMessageW(a.list().hwnd, LVM_GETITEMRECT, Some(WPARAM(row)), area);
    }
    let middle = POINT {
        x: rect.left + 30,
        y: (rect.top + rect.bottom) / 2,
    };
    let data = hold(&["a.txt"]);
    Drag::over(a.list().hwnd, Zone::List, &data, middle, false).drop();
    release();
    assert!(from.join("Album/a.txt").exists() && !from.join("a.txt").exists());
    println!("OK: przeniesienie na folder z listy");

    let data = hold(&["Album"]);
    let drag = Drag::over(a.list().hwnd, Zone::List, &data, middle, true);
    assert_eq!(drag.stay(), DROPEFFECT_NONE);
    drag.leave();
    release();
    println!("OK: folder nie trafia sam do siebie");

    // A tab in the background, without going there.
    a.open_tab(&text(&to), false);
    let (strip, other) = tab(1);
    let data = hold(&["b.txt"]);
    Drag::over(strip, Zone::Tabs, &data, other, false).drop();
    release();
    assert!(to.join("b.txt").exists() && !from.join("b.txt").exists());
    assert_eq!(a.current_tab(), 0);
    let data = hold(&["c.txt"]);
    Drag::over(strip, Zone::Tabs, &data, other, true).drop();
    release();
    assert!(to.join("c.txt").exists() && from.join("c.txt").exists());
    println!("OK: przeniesienie i kopiowanie na kartę");

    // The tab the files come from takes nothing. Another opens after a while.
    let data = hold(&["d.txt"]);
    let (_, own) = tab(0);
    let drag = Drag::over(strip, Zone::Tabs, &data, own, false);
    assert_eq!(drag.stay(), DROPEFFECT_NONE);
    drag.leave();
    let drag = Drag::over(strip, Zone::Tabs, &data, other, false);
    wait(200);
    drag.stay();
    assert_eq!(a.current_tab(), 0);
    wait(500);
    drag.stay();
    drag.leave();
    pump_until("tab opened", || a.list().path() == text(&to));
    let bottom = client(a.list().hwnd).bottom;
    let empty = POINT {
        x: 60,
        y: bottom - 60,
    };
    Drag::over(a.list().hwnd, Zone::List, &data, empty, false).drop();
    release();
    assert!(to.join("d.txt").exists() && !from.join("d.txt").exists());
    println!("OK: karta otwiera się pod plikami i przyjmuje je na liście");

    // Back to the first folder through the tree.
    pump_until("tree", || a.sidebar.caret_row().is_some());
    let row = a.sidebar.caret_row().unwrap();
    let point = POINT {
        x: a.px(90),
        y: row * a.px(32) + a.px(16),
    };
    assert_eq!(a.sidebar.folder_at(point), Some(text(&to)));
    let data = hold(&["c.txt"]);
    fs::remove_file(to.join("c.txt")).unwrap();
    Drag::over(a.sidebar.hwnd, Zone::Tree, &data, point, false).drop();
    release();
    assert!(to.join("c.txt").exists() && !from.join("c.txt").exists());
    println!("OK: przeniesienie na folder w drzewie");

    // From another window, with both kinds of sources.
    for ours in [true, false] {
        let name = if ours {
            "z naszego okna"
        } else {
            "z innego programu"
        };
        let many = root.join(name);
        fs::create_dir(&many).unwrap();
        for i in 0..1000 {
            fs::write(many.join(format!("{i}.txt")), "x").unwrap();
        }
        let data = shell::data(&[text(&many)])?;
        if ours {
            mark(&data);
        }
        let start = Instant::now();
        Drag::over(a.list().hwnd, Zone::List, &data, empty, true).drop();
        // The other program may delete its files now.
        assert_eq!(a.jobs.busy(), ours);
        pump_until("copied", || !a.jobs.busy());
        println!("INFO 1000 plików {name}: {:.0?}", start.elapsed());
        assert_eq!(fs::read_dir(to.join(name)).unwrap().count(), 1000);
    }
    println!("OK: pliki z innego okna");

    // The button makes a folder and asks for its name.
    a.action(CREATE)?;
    pump_until("new folder", || {
        selected(&a).ends_with("Nowy folder") && a.list().editing()
    });
    a.list().end_edit(false);
    assert!(to.join("Nowy folder").is_dir());
    let enabled = || unsafe { IsWindowEnabled(a.button(CREATE)) }.as_bool();
    assert!(enabled());
    a.list().open(RECENT);
    pump_until("recent", || a.list().path() == RECENT);
    assert!(!enabled());
    println!("OK: przycisk nowego folderu");
    std::mem::drop(a);
    finish(hwnd);
    Ok(())
}
