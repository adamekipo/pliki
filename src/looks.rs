// How each folder was last shown: the size of icons and the order of files.
use crate::{RECENT, disk::Sort, panes::Sorts, places, zoom};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    path::Path,
};

pub const FILE: &str = "looks.json";
const LIMIT: usize = 1000;
const ORDER: [Sort; 4] = [Sort::Name, Sort::Time, Sort::Kind, Sort::Size];

// The size of icons, and a place in ORDER with the direction.
type Look = (Option<i32>, Option<(usize, bool)>);

#[derive(Default)]
struct Looks {
    all: HashMap<String, Look>,
    // What this window has to write down.
    changed: HashSet<String>,
}
thread_local! {
    static LOOKS: RefCell<Looks> = RefCell::default();
}

fn read() -> Vec<(String, Look)> {
    serde_json::from_slice(&places::load(FILE)).unwrap_or_default()
}

pub fn load(sorts: &Sorts) {
    let saved = read();
    let mut sorts = sorts.borrow_mut();
    for (path, (_, sort)) in &saved {
        if let Some((by, down)) = *sort
            && let Some(by) = ORDER.get(by)
        {
            sorts.insert(path.clone(), (*by, down));
        }
    }
    LOOKS.with_borrow_mut(|looks| looks.all = saved.into_iter().collect());
}

// A folder looks like the nearest one above it, until it is changed itself.
pub fn zoom(path: &str) -> i32 {
    if path == RECENT {
        return 0;
    }
    LOOKS.with_borrow(|looks| {
        let mut above = Path::new(path).ancestors().filter_map(Path::to_str);
        let found = above.find_map(|path| looks.all.get(path)?.0);
        found.filter(|size| zoom::known(*size)).unwrap_or(0)
    })
}

fn change(path: &str, with: impl FnOnce(&mut Look)) {
    LOOKS.with_borrow_mut(|looks| {
        with(looks.all.entry(path.into()).or_default());
        looks.changed.insert(path.into());
    });
}
pub fn set_zoom(path: &str, size: i32) {
    change(path, |look| look.0 = Some(size));
}
pub fn set_sort(path: &str, by: Sort, down: bool) {
    let place = ORDER.iter().position(|sort| *sort == by);
    change(path, |look| look.1 = place.map(|place| (place, down)));
}

// Another window may have written its own changes in the meantime.
pub fn save() {
    LOOKS.with_borrow_mut(|looks| {
        if looks.changed.is_empty() {
            return;
        }
        let mut all = read();
        all.retain(|(path, _)| !looks.changed.contains(path));
        let own = looks.changed.iter();
        all.extend(own.map(|path| (path.clone(), looks.all[path])));
        all.drain(..all.len().saturating_sub(LIMIT));
        if let Ok(bytes) = serde_json::to_vec(&all)
            && places::save(FILE, &bytes).is_ok()
        {
            looks.changed.clear();
        }
    });
}
