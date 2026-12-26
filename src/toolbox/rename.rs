use super::*;
use std::collections::HashSet;
#[derive(Default)]
pub(super) struct Rules {
    pub find: String,
    pub replace: String,
    pub prefix: String,
    pub suffix: String,
    pub number: bool,
    pub plain: bool,
    pub seo: bool,
}
impl Rules {
    fn apply(&self, source: &str, folder: bool, i: usize) -> String {
        let at = source
            .rfind('.')
            .filter(|&n| n > 0 && !folder)
            .unwrap_or(source.len());
        let (stem, ext) = source.split_at(at);
        let mut name = self.prefix.clone();
        if self.find.is_empty() {
            name.push_str(stem);
        } else {
            name.push_str(&stem.replace(&self.find, &self.replace));
        }
        name.push_str(&self.suffix);
        if self.number {
            use std::fmt::Write;
            let _ = write!(name, "-{:03}", i + 1);
        }
        if self.seo {
            let folded = crate::disk::fold(&name);
            name = folded
                .split(|c: char| !c.is_ascii_alphanumeric())
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("-");
        } else if self.plain {
            name = name
                .chars()
                .map(|c| match c {
                    'Ą' => 'A',
                    'Ć' => 'C',
                    'Ę' => 'E',
                    'Ł' => 'L',
                    'Ń' => 'N',
                    'Ó' => 'O',
                    'Ś' => 'S',
                    'Ź' | 'Ż' => 'Z',
                    'ą' => 'a',
                    'ć' => 'c',
                    'ę' => 'e',
                    'ł' => 'l',
                    'ń' => 'n',
                    'ó' => 'o',
                    'ś' => 's',
                    'ź' | 'ż' => 'z',
                    _ => c,
                })
                .collect();
        }
        if name.is_empty() || name.ends_with([' ', '.']) {
            return String::new();
        }
        name.push_str(ext);
        name
    }
}
pub(super) struct Batch {
    pub names: Vec<(String, bool)>,
    occupied: HashSet<String>,
}
impl Batch {
    pub fn read(dir: &str, paths: &[String]) -> io::Result<Self> {
        let mut occupied = HashSet::new();
        let mut folders = HashSet::new();
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().to_lowercase();
            if entry.file_type()?.is_dir() {
                folders.insert(name.clone());
            }
            occupied.insert(name);
        }
        let mut names = vec![];
        for path in paths {
            let name = crate::places::label(path).to_owned();
            let key = name.to_lowercase();
            if !occupied.contains(&key) {
                return Err(io::Error::other(format!("Brak pliku: {path}")));
            }
            names.push((name, folders.contains(&key)));
        }
        Ok(Self { names, occupied })
    }
    pub fn preview(&self, rules: &Rules) -> (Vec<String>, Option<usize>, usize) {
        let mut seen = HashSet::with_capacity(self.names.len());
        let (mut conflict, mut count) = (None, 0);
        let out = self
            .names
            .iter()
            .enumerate()
            .map(|(i, (old, folder))| {
                let new = rules.apply(old, *folder, i);
                let lower = new.to_lowercase();
                if !crate::menu::valid_name(&new)
                    || (&new != old && self.occupied.contains(&lower))
                    || !seen.insert(lower)
                {
                    conflict.get_or_insert(i);
                }
                count += usize::from(&new != old);
                new
            })
            .collect();
        (out, conflict, count)
    }
}
pub(super) fn commit(paths: &[String], names: &[String]) -> io::Result<()> {
    let mut changes = vec![];
    for (p, name) in paths.iter().zip(names) {
        if crate::places::label(p) == name {
            continue;
        }
        let dest = Path::new(p).with_file_name(name);
        if !crate::menu::valid_name(name) || dest.try_exists()? || !Path::new(p).try_exists()? {
            return Err(io::Error::other(format!(
                "Konflikt lub brak pliku: {p} → {name}"
            )));
        }
        changes.push((p, dest));
    }
    for (i, (src, dst)) in changes.iter().enumerate() {
        if !crate::copy::rename(src, &dst.to_string_lossy()) {
            return Err(io::Error::other(format!(
                "Zmieniono {i} nazw. Nie udało się zmienić: {src}"
            )));
        }
    }
    Ok(())
}
