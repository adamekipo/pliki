//! One native message loop per open tool. Only visible list cells request text.
use super::{
    rename::{Batch, Rules},
    *,
};
use std::{
    cell::RefCell,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::SystemTime,
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
            LibraryLoader::GetModuleHandleW,
            Ole::{DROPEFFECT_COPY, OleInitialize, OleUninitialize, RevokeDragDrop},
        },
        UI::{
            Controls::*, HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*, Shell::*,
            WindowsAndMessaging::*,
        },
    },
    core::{Error, PCWSTR, PWSTR, Result},
};
type Row = [String; 3];
thread_local! {static ROWS:RefCell<Vec<Row>>=const{RefCell::new(Vec::new())};}
thread_local! {static SIZES:RefCell<Vec<u64>>=const{RefCell::new(Vec::new())};}
// Let the list paint its text, focus and selection. Only draw a thin size bar
// along the bottom of the visible cells in the largest-files panel.
fn size_bar(h: HWND, event: &NMLVCUSTOMDRAW) -> u32 {
    let draw = &event.nmcd;
    SIZES.with_borrow(|sizes| {
        let Some(&max) = sizes.first().filter(|&&m| m > 0) else {
            return CDRF_DODEFAULT;
        };
        match draw.dwDrawStage {
            CDDS_PREPAINT => CDRF_NOTIFYITEMDRAW,
            CDDS_ITEMPREPAINT => CDRF_NOTIFYPOSTPAINT,
            CDDS_ITEMPOSTPAINT => {
                if let Some(&bytes) = sizes.get(draw.dwItemSpec) {
                    let mut r = RECT {
                        top: 2,
                        ..Default::default()
                    };
                    if send(
                        h,
                        LVM_GETSUBITEMRECT,
                        draw.dwItemSpec,
                        &mut r as *mut _ as isize,
                    ) != 0
                    {
                        r.top = r.bottom - 2;
                        r.right =
                            r.left + ((r.right - r.left) as f64 * bytes as f64 / max as f64) as i32;
                        crate::theme::fill(draw.hdc, &r, COLORREF(0xDB9F52));
                    }
                }
                CDRF_DODEFAULT
            }
            _ => CDRF_DODEFAULT,
        }
    })
}
const ACTION: u32 = WM_APP + 10;
const COMPLETED: u32 = WM_APP + 12;
const RESULT: u32 = WM_APP + 11;
const LIST: usize = 100;
const QUERY: usize = 20;
const SCOPE: usize = 21;
const BROWSE: usize = 22;
const REFRESH: usize = 23;
const OPEN: usize = 24;
const DRAG: usize = 25;
const SELECT: usize = 26;
const REMOVE: usize = 27;
const CLEAR: usize = 28;
const ZIP: usize = 29;
const FLAT: usize = 30;
const APPLY: usize = 31;
const LIMIT: usize = 32;
const UNIT: usize = 33;
const STATUS: usize = 34;
const CLASS: PCWSTR = w!("PlikiNarzędzia");
fn send(h: HWND, msg: u32, a: usize, b: isize) -> isize {
    unsafe { SendMessageW(h, msg, Some(WPARAM(a)), Some(LPARAM(b))).0 }
}
fn action(h: HWND, id: usize) {
    unsafe {
        let _ = PostMessageW(Some(h), ACTION, WPARAM(id), LPARAM(0));
    }
}
extern "system" fn proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_DESTROY => {
                PostQuitMessage(0);
                return LRESULT(0);
            }
            WM_COMMAND => {
                let id = w.0 & 65535;
                let code = (w.0 >> 16) as u32;
                if code == BN_CLICKED || code == EN_CHANGE || code == CBN_SELCHANGE {
                    action(h, id);
                }
                return LRESULT(0);
            }
            WM_NOTIFY if l.0 != 0 => {
                let hdr = &*(l.0 as *const NMHDR);
                if hdr.idFrom == LIST {
                    match hdr.code {
                        LVN_GETDISPINFOW => {
                            let item = &mut (*(l.0 as *mut NMLVDISPINFOW)).item;
                            if item.mask.contains(LVIF_TEXT)
                                && item.cchTextMax > 0
                                && !item.pszText.is_null()
                            {
                                let out = std::slice::from_raw_parts_mut(
                                    item.pszText.0,
                                    item.cchTextMax as usize,
                                );
                                out[0] = 0;
                                ROWS.with_borrow(|rows| {
                                    if let Some(text) = rows
                                        .get(item.iItem as usize)
                                        .and_then(|r| r.get(item.iSubItem as usize))
                                    {
                                        for (i, u) in
                                            text.encode_utf16().take(out.len() - 1).enumerate()
                                        {
                                            out[i] = u;
                                            out[i + 1] = 0;
                                        }
                                    }
                                });
                            }
                        }
                        NM_CUSTOMDRAW => {
                            return LRESULT(
                                size_bar(hdr.hwndFrom, &*(l.0 as *const NMLVCUSTOMDRAW)) as isize,
                            );
                        }
                        NM_DBLCLK => action(h, OPEN),
                        LVN_BEGINDRAG => action(h, DRAG),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        DefWindowProcW(h, msg, w, l)
    }
}
fn selected_indices(list: HWND) -> Vec<usize> {
    let mut ids = vec![];
    let mut pos = -1isize;
    loop {
        pos = send(list, LVM_GETNEXTITEM, pos as usize, LVNI_SELECTED as isize);
        if pos < 0 {
            break;
        }
        ids.push(pos as usize);
    }
    ids
}
fn select(list: HWND, pos: usize, on: bool) {
    let item = LVITEMW {
        stateMask: LVIS_SELECTED,
        state: if on {
            LVIS_SELECTED
        } else {
            Default::default()
        },
        ..Default::default()
    };
    send(list, LVM_SETITEMSTATE, pos, &item as *const _ as isize);
}
fn set(h: HWND, text: &str) {
    unsafe {
        let _ = SetWindowTextW(h, &HSTRING::from(text));
    }
}
fn choose(h: HWND, zip: bool) -> Result<String> {
    unsafe {
        let item = if zip {
            let save: IFileSaveDialog =
                CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
            save.SetTitle(w!("7-Zip · Zapisz archiwum"))?;
            save.SetDefaultExtension(w!("zip"))?;
            save.SetFileName(w!("Materiały.zip"))?;
            save.SetOptions((save.GetOptions()? | FOS_FORCEFILESYSTEM) & !FOS_OVERWRITEPROMPT)?;
            save.Show(Some(h))?;
            save.GetResult()?
        } else {
            let open: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            open.SetOptions(open.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)?;
            open.Show(Some(h))?;
            open.GetResult()?
        };
        Ok(crate::shell::take_string(
            item.GetDisplayName(SIGDN_FILESYSPATH)?,
        ))
    }
}
fn size(n: u64) -> String {
    let mut v = n as f64;
    for unit in ["B", "KB", "MB", "GB"] {
        if v < 1024. {
            return format!("{v:.1} {unit}");
        }
        v /= 1024.;
    }
    format!("{v:.1} TB")
}
fn row(path: &str, detail: String) -> Row {
    [
        crate::places::label(path).into(),
        Path::new(path)
            .parent()
            .unwrap_or_else(|| Path::new(""))
            .display()
            .to_string(),
        detail,
    ]
}
type Results = (u64, Vec<(String, u64)>, String);
struct Panel {
    h: HWND,
    list: HWND,
    font: HFONT,
    dpi: i32,
    mode: String,
    paths: Vec<String>,
    batch: Option<Batch>,
    names: Vec<String>,
    film: bool,
    scopes: Vec<String>,
    db: Option<Arc<index::Index>>,
    revision: u64,
    request: Arc<AtomicU64>,
    answers: mpsc::Receiver<Results>,
    queries: mpsc::Sender<(u64, Arc<index::Index>, String)>,
    modified: Option<SystemTime>,
}
impl Panel {
    fn ctl(&self, id: usize) -> HWND {
        unsafe { GetDlgItem(Some(self.h), id as i32).unwrap_or_default() }
    }
    fn checked(&self, id: usize) -> bool {
        send(self.ctl(id), BM_GETCHECK, 0, 0) == 1
    }
    fn text(&self, id: usize) -> String {
        crate::text(self.ctl(id))
    }
    fn status(&self, s: &str) {
        set(self.ctl(STATUS), s)
    }
    fn px(&self, n: i32) -> i32 {
        n * self.dpi / 96
    }
    #[allow(clippy::too_many_arguments)]
    fn child(
        &self,
        id: usize,
        class: PCWSTR,
        s: &str,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        height: i32,
    ) -> Result<HWND> {
        unsafe {
            let h = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                &HSTRING::from(s),
                WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style),
                self.px(x),
                self.px(y),
                self.px(w),
                self.px(height),
                Some(self.h),
                Some(HMENU(id as *mut _)),
                None,
                None,
            )?;
            send(h, WM_SETFONT, self.font.0 as usize, 0);
            Ok(h)
        }
    }
    fn button(&self, id: usize, s: &str, x: i32, y: i32, width: i32) -> Result<()> {
        self.child(id, w!("BUTTON"), s, WS_TABSTOP.0, x, y, width, 30)?;
        Ok(())
    }
    fn check(&self, id: usize, s: &str, x: i32, y: i32, width: i32) -> Result<()> {
        self.child(
            id,
            w!("BUTTON"),
            s,
            WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32,
            x,
            y,
            width,
            28,
        )?;
        Ok(())
    }
    fn edit(&self, id: usize, s: &str, x: i32, y: i32, width: i32) -> Result<()> {
        let h = self.child(
            id,
            w!("EDIT"),
            s,
            WS_TABSTOP.0 | WS_BORDER.0 | ES_AUTOHSCROLL as u32,
            x,
            y,
            width,
            26,
        )?;
        send(h, EM_SETMARGINS, 3, 5 | (5 << 16));
        Ok(())
    }
    fn label(&self, s: &str, x: i32, y: i32, width: i32) -> Result<()> {
        self.child(0, w!("STATIC"), s, 0, x, y, width, 23)?;
        Ok(())
    }
    fn combo(&self, id: usize, x: i32, width: i32, items: &[String], at: usize) -> Result<()> {
        let h = self.child(
            id,
            w!("COMBOBOX"),
            "",
            WS_TABSTOP.0 | WS_VSCROLL.0 | CBS_DROPDOWNLIST as u32,
            x,
            16,
            width,
            300,
        )?;
        for name in items {
            send(h, CB_ADDSTRING, 0, HSTRING::from(name).as_ptr() as isize);
        }
        send(h, CB_SETCURSEL, at, 0);
        Ok(())
    }
    fn rows(&self, rows: Vec<Row>) {
        let n = rows.len();
        ROWS.with_borrow_mut(|old| *old = rows);
        send(self.list, LVM_SETITEMCOUNT, n, LVSICF_NOSCROLL as isize);
        unsafe {
            let _ = InvalidateRect(Some(self.list), None, false);
        }
    }
    fn selected(&self) -> Vec<String> {
        selected_indices(self.list)
            .into_iter()
            .filter_map(|i| self.paths.get(i).cloned())
            .collect()
    }
    fn show_paths(&self) {
        self.rows(self.paths.iter().map(|p| row(p, String::new())).collect());
        self.status(&format!("Elementów: {}", self.paths.len()));
    }
    fn shelf(&mut self) {
        let stamp = fs::metadata(shelf_path()).and_then(|m| m.modified()).ok();
        if self.modified == stamp {
            return;
        }
        let Ok(next) = shelf() else { return };
        let selected = self.selected();
        self.modified = stamp;
        self.paths = next;
        self.show_paths();
        self.restore(selected);
    }
    fn restore(&self, selected: Vec<String>) {
        let keep: std::collections::HashSet<_> = selected.into_iter().collect();
        select(self.list, usize::MAX, false);
        for (i, p) in self.paths.iter().enumerate() {
            if keep.contains(p) {
                select(self.list, i, true);
            }
        }
    }
    fn preview(&mut self) {
        let Some(batch) = &self.batch else { return };
        let r = Rules {
            find: self.text(1),
            replace: self.text(2),
            prefix: self.text(3),
            suffix: self.text(4),
            number: self.checked(5),
            plain: self.checked(6),
            seo: self.checked(7),
        };
        let (names, conflict, n) = batch.preview(&r);
        self.rows(
            batch
                .names
                .iter()
                .zip(&names)
                .map(|((old, _), new)| [old.clone(), new.clone(), String::new()])
                .collect(),
        );
        unsafe {
            let _ = EnableWindow(self.ctl(APPLY), conflict.is_none() && n > 0);
        }
        if let Some(i) = conflict {
            self.status(&format!(
                "Konflikt lub błędna nazwa w wierszu {}: {}",
                i + 1,
                names[i]
            ));
            send(self.list, LVM_ENSUREVISIBLE, i, 0);
        } else {
            self.status(&format!("Do zmiany: {n} z {}", names.len()));
        }
        self.names = names;
    }
    fn query(&mut self) {
        if let Some(db) = &self.db {
            self.revision = db.revision();
            let id = self.request.fetch_add(1, Ordering::Relaxed) + 1;
            let _ = self.queries.send((id, db.clone(), self.text(QUERY)));
        }
    }
    fn scope(&mut self) {
        let i = send(self.ctl(SCOPE), CB_GETCURSEL, 0, 0) as usize;
        let db = index::get(self.scopes.get(i).map_or("", String::as_str));
        db.update();
        self.db = Some(db);
        self.query();
    }
    fn receive(&mut self) {
        while let Ok((id, results, status)) = self.answers.try_recv() {
            if self.request.load(Ordering::Relaxed) != id {
                continue;
            }
            let keep = self.selected();
            if self.mode == BIG {
                SIZES.with_borrow_mut(|sizes| *sizes = results.iter().map(|(_, n)| *n).collect());
            }
            let rows = results.iter().map(|(p, n)| row(p, size(*n))).collect();
            self.paths = results.into_iter().map(|(p, _)| p).collect();
            self.rows(rows);
            self.restore(keep);
            self.status(&format!(
                "{status}    ·    Wyniki: {} (maks. 500)",
                self.paths.len()
            ));
        }
    }
    fn setup(&mut self, dir: &str) -> Result<()> {
        let rename = self.mode == "rename";
        let top = if rename { 119 } else { 58 };
        self.list = self.child(
            LIST,
            w!("SysListView32"),
            "",
            WS_TABSTOP.0
                | WS_BORDER.0
                | LVS_REPORT
                | LVS_OWNERDATA
                | LVS_SHOWSELALWAYS
                | LVS_NOSORTHEADER,
            12,
            top,
            856,
            454 - top,
        )?;
        send(
            self.list,
            LVM_SETEXTENDEDLISTVIEWSTYLE,
            0,
            (LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER) as isize,
        );
        let cols = if rename {
            vec![("Nazwa", 405), ("Nowa nazwa", 420)]
        } else if matches!(self.mode.as_str(), BIG | "search") {
            vec![("Nazwa", 265), ("Lokalizacja", 443), ("Rozmiar", 118)]
        } else {
            vec![("Nazwa", 300), ("Lokalizacja", 525)]
        };
        for (i, (title, width)) in cols.into_iter().enumerate() {
            let text = HSTRING::from(title);
            let col = LVCOLUMNW {
                mask: LVCF_TEXT | LVCF_WIDTH,
                cx: self.px(width),
                pszText: PWSTR(text.as_ptr().cast_mut()),
                ..Default::default()
            };
            send(self.list, LVM_INSERTCOLUMNW, i, &col as *const _ as isize);
        }
        self.child(STATUS, w!("STATIC"), "", 0, 16, 464, 848, 24)?;
        match self.mode.as_str() {
            SHELF => {
                self.button(SELECT, "Zaznacz wszystko", 12, 13, 150)?;
                self.button(REMOVE, "Usuń z półki", 170, 13, 120)?;
                self.button(CLEAR, "Wyczyść półkę", 298, 13, 125)?;
                if files::seven_zip().is_some() {
                    self.check(FLAT, "Bez podfolderów", 490, 14, 164)?;
                    self.button(ZIP, "7-Zip · Spakuj do ZIP…", 660, 13, 208)?;
                }
                crate::drop::Target::register(self.list, crate::drop::Zone::Shelf)?;
                self.shelf();
                unsafe {
                    SetTimer(Some(self.h), 1, 400, None);
                }
            }
            format if FORMATS.contains(&format) => {
                self.label(&format!("Konwersja do {format}"), 12, 18, 500)?;
                self.show_paths();
                let paths = self.paths.clone();
                let output = format.to_ascii_lowercase();
                self.process(move || files::convert(&paths, &output, 0));
            }
            "rename" => {
                for (i, label) in ["Znajdź", "Zamień na", "Przed nazwą", "Po nazwie"]
                    .iter()
                    .enumerate()
                {
                    let x = 12 + i as i32 * 215;
                    self.label(label, x, 8, 207)?;
                    self.edit(i + 1, "", x, 32, 207)?;
                }
                self.check(5, "Numeracja", 12, 72, 136)?;
                self.check(6, "Usuń polskie znaki", 156, 72, 190)?;
                self.check(7, "SEO", 360, 72, 108)?;
                self.button(APPLY, "Zmień nazwy", 693, 70, 175)?;
                self.batch = Some(
                    Batch::read(dir, &self.paths).map_err(|e| Error::new(E_FAIL, e.to_string()))?,
                );
                self.preview();
            }
            "limit" => {
                self.film = files::movie(&self.paths[0]);
                self.label("Maksymalnie", 12, 18, 114)?;
                self.edit(LIMIT, if self.film { "10" } else { "200" }, 126, 16, 68)?;
                self.combo(
                    UNIT,
                    200,
                    70,
                    &["KB".into(), "MB".into()],
                    usize::from(self.film),
                )?;
                for (i, choice) in self.presets().iter().enumerate() {
                    self.button(50 + i, choice, 282 + i as i32 * 72, 14, 70)?;
                }
                self.button(APPLY, "Zmniejsz", 728, 14, 140)?;
                self.show_paths();
                self.status(
                    "Powstaną kopie. Przy małym limicie rozdzielczość może zostać zmniejszona.",
                );
            }
            _ => {
                self.label("Nazwa", 12, 19, 65)?;
                self.edit(QUERY, "", 80, 16, 221)?;
                self.scopes = vec![String::new()];
                if Path::new(dir).is_absolute() {
                    self.scopes.push(dir.into());
                }
                for d in index::roots() {
                    if !self.scopes.contains(&d) {
                        self.scopes.push(d);
                    }
                }
                let mut labels = self.scopes.clone();
                labels[0] = "Dyski lokalne".into();
                self.combo(
                    SCOPE,
                    310,
                    202,
                    &labels,
                    usize::from(
                        self.mode == BIG && labels.len() > 1 && Path::new(dir).is_absolute(),
                    ),
                )?;
                self.button(BROWSE, "Folder…", 520, 14, 88)?;
                self.button(REFRESH, "Odśwież", 615, 14, 92)?;
                self.button(OPEN, "Pokaż folder", 715, 14, 153)?;
                self.scope();
                unsafe {
                    SetTimer(Some(self.h), 1, 250, None);
                }
            }
        }
        Ok(())
    }
    fn presets(&self) -> &'static [&'static str] {
        if self.film {
            &["5 MB", "10 MB", "25 MB", "50 MB"]
        } else {
            &["100 KB", "200 KB", "500 KB", "1 MB", "5 MB", "10 MB"]
        }
    }

    fn process(&self, job: impl FnOnce() -> io::Result<()> + Send + 'static) {
        self.status("Trwa operacja…");
        let addr = self.h.0 as usize;
        unsafe {
            let _ = EnableWindow(self.h, false);
        }
        spawn(move || {
            let result = job();
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(addr as *mut _)),
                    COMPLETED,
                    WPARAM(usize::from(result.is_ok())),
                    LPARAM(0),
                );
            }
            result
        });
    }
    fn handle(&mut self, id: usize) {
        if !unsafe { IsWindowEnabled(self.h) }.as_bool() {
            return;
        }
        match id {
            1..=7 if self.batch.is_some() => self.preview(),
            50..=55 if self.mode == "limit" => {
                let Some(choice) = self.presets().get(id - 50) else {
                    return;
                };
                let (n, u) = choice.split_once(' ').unwrap();
                set(self.ctl(LIMIT), n);
                send(self.ctl(UNIT), CB_SETCURSEL, usize::from(u == "MB"), 0);
            }
            APPLY => {
                let paths = self.paths.clone();
                if self.mode == "rename" {
                    if !unsafe { IsWindowEnabled(self.ctl(APPLY)) }.as_bool() {
                        return;
                    }
                    let names = self.names.clone();
                    self.process(move || rename::commit(&paths, &names));
                } else if self.mode == "limit" {
                    let unit = if send(self.ctl(UNIT), CB_GETCURSEL, 0, 0) == 1 {
                        1e6
                    } else {
                        1e3
                    };
                    let bytes = self
                        .text(LIMIT)
                        .trim()
                        .replace(',', ".")
                        .parse::<f64>()
                        .unwrap_or(0.)
                        * unit;
                    if !bytes.is_finite() || bytes < 1000. {
                        self.status("Wpisz poprawny limit, minimum 1 KB.");
                        return;
                    }
                    let format = if self.film { "mp4" } else { "webp" };
                    self.process(move || files::convert(&paths, format, bytes as u64));
                }
            }
            SELECT => select(self.list, usize::MAX, true),
            REMOVE if self.mode == SHELF => change(Change::Remove(self.selected())),
            CLEAR if self.mode == SHELF => change(Change::Remove(self.paths.clone())),
            ZIP => {
                let mut paths = self.selected();
                if paths.is_empty() {
                    paths = self.paths.clone();
                }
                if paths.is_empty() {
                    return;
                }
                let flat = self.checked(FLAT);
                if let Ok(name) = choose(self.h, true) {
                    let mut out = PathBuf::from(name);
                    if !out
                        .extension()
                        .is_some_and(|s| s.eq_ignore_ascii_case("zip"))
                    {
                        out.as_mut_os_string().push(".zip");
                    }
                    self.process(move || files::zip(&paths, &out, flat));
                }
            }
            DRAG if self.mode == SHELF || self.db.is_some() => {
                let paths = self.selected();
                if !paths.is_empty()
                    && let Ok(data) = crate::shell::dragged(&paths)
                {
                    unsafe {
                        let _ = SHDoDragDrop(Some(self.list), &data, None, DROPEFFECT_COPY);
                    }
                }
            }
            QUERY => self.query(),
            SCOPE => self.scope(),
            REFRESH => {
                if let Some(db) = &self.db {
                    db.refresh();
                    db.update();
                    self.status("Odświeżanie…");
                }
            }
            BROWSE => {
                if let Ok(folder) = choose(self.h, false) {
                    let combo = self.ctl(SCOPE);
                    let pos = send(
                        combo,
                        CB_ADDSTRING,
                        0,
                        HSTRING::from(&folder).as_ptr() as isize,
                    );
                    self.scopes.push(folder);
                    send(combo, CB_SETCURSEL, pos as usize, 0);
                    self.scope();
                }
            }
            OPEN if self.db.is_some() => {
                if let Some(p) = self.selected().first().and_then(|p| Path::new(p).parent()) {
                    let folder = p.to_owned();
                    thread::spawn(move || {
                        if let Ok(mut child) = std::env::current_exe()
                            .and_then(|exe| std::process::Command::new(exe).arg(folder).spawn())
                        {
                            let _ = child.wait();
                        }
                    });
                }
            }
            _ => {}
        }
    }
    fn run(&mut self) {
        unsafe {
            let _ = ShowWindow(self.h, SW_SHOW);
            let _ = SetForegroundWindow(self.h);
            let _ = SetFocus(Some(match self.mode.as_str() {
                SHELF => self.list,
                "rename" => self.ctl(1),
                "limit" => self.ctl(LIMIT),
                _ => self.ctl(QUERY),
            }));
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                match msg.message {
                    ACTION if msg.hwnd == self.h => self.handle(msg.wParam.0),
                    COMPLETED if msg.hwnd == self.h => {
                        let _ = EnableWindow(self.h, true);
                        if FORMATS.contains(&self.mode.as_str())
                            || (msg.wParam.0 != 0 && self.mode != SHELF)
                        {
                            send(self.h, WM_CLOSE, 0, 0);
                        } else if msg.wParam.0 == 0 {
                            self.status(
                                "Operacja zatrzymana. Wcześniejsze wyniki pozostają na dysku.",
                            );
                        } else {
                            self.status("Gotowe");
                        }
                    }
                    RESULT if msg.hwnd == self.h => self.receive(),
                    WM_TIMER if msg.hwnd == self.h => {
                        if self.mode == SHELF {
                            self.shelf();
                        }
                        if let Some(db) = &self.db {
                            db.update();
                            if db.revision() != self.revision {
                                self.query();
                            }
                        }
                    }
                    WM_KEYDOWN if msg.wParam.0 == VK_ESCAPE.0 as usize => {
                        send(self.h, WM_CLOSE, 0, 0);
                    }
                    WM_KEYDOWN if msg.hwnd == self.list && msg.wParam.0 == VK_RETURN.0 as usize => {
                        self.handle(OPEN)
                    }
                    WM_KEYDOWN
                        if msg.hwnd == self.list
                            && crate::key_down(VK_CONTROL)
                            && msg.wParam.0 == VK_A.0 as usize =>
                    {
                        self.handle(SELECT)
                    }
                    WM_KEYDOWN
                        if msg.hwnd == self.list
                            && crate::key_down(VK_CONTROL)
                            && msg.wParam.0 == VK_C.0 as usize =>
                    {
                        let paths = self.selected();
                        if !paths.is_empty()
                            && let Err(e) = crate::jobs::to_clipboard(self.h, &paths, false)
                        {
                            report(e);
                        }
                    }
                    _ => {
                        if !IsDialogMessageW(self.h, &msg).as_bool() {
                            let _ = TranslateMessage(&msg);
                            DispatchMessageW(&msg);
                        }
                    }
                }
            }
            self.request.fetch_add(1, Ordering::Relaxed);
        }
    }
}
pub(super) fn run(mode: String, dir: String, paths: Vec<String>) -> Result<()> {
    unsafe {
        OleInitialize(None)?;
    }
    let result = open(mode, dir, paths);
    unsafe {
        OleUninitialize();
    }
    result
}
fn open(mode: String, dir: String, paths: Vec<String>) -> Result<()> {
    let title = match mode.as_str() {
        SHELF => "Półka",
        BIG => "Największe pliki",
        "rename" => "Zmień nazwy",
        "limit" if files::movie(&paths[0]) => "Zmniejsz do MP4",
        "limit" => "Zmniejsz do WebP",
        format if FORMATS.contains(&format) => "Konwersja",
        _ => "Szukaj plików",
    };
    unsafe {
        let instance = GetModuleHandleW(None)?.into();
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hbrBackground: GetSysColorBrush(COLOR_BTNFACE),
            lpszClassName: CLASS,
            ..Default::default()
        });
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
        let h = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            &HSTRING::from(format!("{title}  ·  Pliki")),
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            880,
            530,
            None,
            None,
            Some(instance),
            None,
        )?;
        let dpi = GetDpiForWindow(h) as i32;
        let fonts = crate::theme::Fonts::new(dpi);
        let mut area = RECT {
            right: 880 * dpi / 96,
            bottom: 498 * dpi / 96,
            ..Default::default()
        };
        AdjustWindowRectEx(&mut area, style, false, WINDOW_EX_STYLE(0))?;
        let _ = SetWindowPos(
            h,
            None,
            0,
            0,
            area.right - area.left,
            area.bottom - area.top,
            SWP_NOMOVE | SWP_NOZORDER,
        );
        crate::theme::at_once(h);
        let request = Arc::new(AtomicU64::new(0));
        let (queries, rx) = mpsc::channel::<(u64, Arc<index::Index>, String)>();
        let (tx, answers) = mpsc::channel();
        if matches!(mode.as_str(), BIG | "search") {
            let addr = h.0 as usize;
            let latest = request.clone();
            let big = mode == BIG;
            thread::spawn(move || {
                while let Ok(job) = rx.recv() {
                    let (id, db, text) = rx.try_iter().last().unwrap_or(job);
                    let stale = || latest.load(Ordering::Relaxed) != id;
                    let (rows, status) = db.query(&text, big, stale);
                    if !stale() && tx.send((id, rows, status)).is_ok() {
                        let _ =
                            PostMessageW(Some(HWND(addr as *mut _)), RESULT, WPARAM(0), LPARAM(0));
                    }
                }
            });
        }
        let mut panel = Panel {
            h,
            list: HWND::default(),
            font: fonts.ui,
            dpi,
            mode,
            paths,
            modified: None,
            batch: None,
            names: vec![],
            scopes: vec![],
            db: None,
            revision: 0,
            request,
            answers,
            queries,
            film: false,
        };
        panel.setup(&dir)?;
        #[cfg(test)]
        if PROBE.with(|p| p.get()) {
            check_panel(&mut panel);
            if panel.mode == SHELF {
                let _ = RevokeDragDrop(panel.list);
            }
            let _ = DestroyWindow(h);
            return Ok(());
        }
        panel.run();
        if panel.mode == SHELF {
            let _ = RevokeDragDrop(panel.list);
        }
        Ok(())
    }
}

#[cfg(test)]
thread_local! {static PROBE:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};}
#[cfg(test)]
fn check_panel(panel: &mut Panel) {
    match panel.mode.as_str() {
        "rename" => {
            let mut times = vec![];
            for n in 0..8 {
                let start = std::time::Instant::now();
                set(panel.ctl(3), &format!("x{n}"));
                panel.preview();
                times.push(start.elapsed());
                assert_eq!(send(panel.list, LVM_GETITEMCOUNT, 0, 0), 5000);
                assert!(panel.names[0].starts_with(&format!("x{n}")));
            }
            times.sort();
            println!("F2 native list, 5000 files: {:?}", times[4]);
        }
        "limit" => {
            panel.handle(53);
            assert_eq!(panel.text(LIMIT), "1");
            assert_eq!(send(panel.ctl(UNIT), CB_GETCURSEL, 0, 0), 1);
        }
        SHELF => {
            assert_eq!(panel.paths.len(), 1);
            panel.handle(SELECT);
            assert_eq!(panel.selected(), panel.paths);
        }
        BIG => {
            let now = std::time::Instant::now();
            while panel.paths.is_empty() {
                panel.receive();
                if panel.db.as_ref().unwrap().revision() != panel.revision {
                    panel.query();
                }
                assert!(now.elapsed().as_secs() < 10);
                thread::sleep(std::time::Duration::from_millis(5));
            }
            assert_eq!(panel.paths.len(), 500);
            set(panel.ctl(QUERY), "plik-0001");
            panel.query();
            while panel.paths.len() != 1 {
                panel.receive();
                assert!(now.elapsed().as_secs() < 10);
                thread::sleep(std::time::Duration::from_millis(5));
            }
        }
        _ => unreachable!(),
    }
}
#[test]
#[ignore = "uses an isolated test_workspace.ps1 -Large"]
fn native_controls() {
    let root = PathBuf::from(std::env::var_os("EXPLORER_TEST_ROOT").unwrap());
    assert!(root.join(".explorer-test-workspace").is_file());
    let dir = root.join("5000 plikow");
    let paths: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .map(|p| p.unwrap().path().display().to_string())
        .collect();
    for mode in ["rename", "limit", SHELF, BIG] {
        let dir = dir.display().to_string();
        let data = if mode == "rename" {
            paths.clone()
        } else {
            vec![paths[0].clone()]
        };
        if mode == SHELF {
            update_shelf(Change::Add(data.clone())).unwrap();
        }
        thread::spawn(move || {
            PROBE.with(|p| p.set(true));
            run(
                mode.into(),
                dir,
                if mode == SHELF || mode == BIG {
                    vec![]
                } else {
                    data
                },
            )
            .unwrap();
        })
        .join()
        .unwrap();
        if mode == SHELF {
            update_shelf(Change::Remove(vec![paths[0].clone()])).unwrap();
        }
    }
}
