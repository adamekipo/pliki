// The folders on the left as plain data. Only rows in sight are ever drawn, so
// a branch with thousands of folders costs as much as a short one.
use super::*;

pub(super) const FAV: usize = 0;
pub(super) const LAST: usize = 1;
// Parents of the folders in sight stay at the top of the tree, one click away,
// however far it is scrolled. Known from code editors as sticky scroll.
const MOST: usize = 8;

#[derive(Default)]
pub(super) struct Node {
    pub parent: Option<usize>,
    // Empty for a plain heading.
    pub path: String,
    // Empty when the path says enough.
    name: String,
    pub kids: Vec<usize>,
    pub depth: i32,
    pub open: bool,
    // Has something inside, or has not been read yet.
    pub more: bool,
    pub asked: bool,
    // Being read, and changed again in the meantime.
    pub reading: bool,
    pub stale: bool,
}
impl Node {
    pub fn label(&self) -> &str {
        if self.name.is_empty() {
            places::label(&self.path)
        } else {
            &self.name
        }
    }
}

#[derive(Default)]
pub(super) struct Tree {
    pub nodes: Vec<Node>,
    pub rows: Vec<usize>,
    pub drives: usize,
    pub caret: Option<usize>,
    // The first row in sight, and how many fit.
    pub top: usize,
    pub page: usize,
}

// How many rows to pin, given the parents of the item at each visible place.
// The pinned rows cover the items below them, which changes the answer.
fn settle(parents: impl Fn(usize) -> usize, most: usize) -> usize {
    let mut count = 0;
    while count < most {
        let depth = parents(count);
        if depth < count {
            // The next folder belongs elsewhere, so leave its predecessor.
            return count - 1;
        }
        if depth == count {
            break;
        }
        count += 1;
    }
    count
}

impl Tree {
    pub fn add(&mut self, parent: Option<usize>, name: &str, path: String) -> usize {
        let id = self.nodes.len();
        self.nodes.push(Node {
            parent,
            path,
            name: name.into(),
            depth: parent.map_or(1, |parent| self.nodes[parent].depth + 1),
            ..Default::default()
        });
        if let Some(parent) = parent {
            self.nodes[parent].kids.push(id);
            self.nodes[parent].more = true;
        }
        id
    }
    // A drive or a folder on it.
    pub fn branch(&mut self, parent: usize, path: &str) -> usize {
        if let Some(id) = self.child(parent, path) {
            return id;
        }
        let name = if parent == self.drives {
            format!("Dysk {}", path.trim_end_matches('\\'))
        } else {
            String::new()
        };
        let id = self.add(Some(parent), &name, path.into());
        self.nodes[id].more = true;
        id
    }
    fn child(&self, parent: usize, path: &str) -> Option<usize> {
        let kids = &self.nodes[parent].kids;
        let exact = kids.iter().find(|id| self.nodes[**id].path == path);
        exact
            .or_else(|| {
                kids.iter()
                    .find(|id| places::same(&self.nodes[**id].path, path))
            })
            .copied()
    }
    // Folders that have been read, also those folded away since then.
    pub fn read(&self) -> Vec<usize> {
        let mut next = self.nodes[self.drives].kids.clone();
        let mut all = Vec::new();
        while let Some(id) = next.pop() {
            let node = &self.nodes[id];
            if node.asked {
                all.push(id);
            }
            next.extend(&node.kids);
        }
        all
    }
    // The folder is gone. When it held the chosen one, its parent takes over.
    pub fn cut(&mut self, id: usize) {
        let Some(parent) = self.nodes[id].parent else {
            return;
        };
        self.nodes[parent].kids.retain(|kid| *kid != id);
        let inside = |caret| caret == id || self.chain(caret).contains(&id);
        if self.caret.is_some_and(inside) {
            self.caret = Some(parent);
        }
    }
    // Whether the folder holds just what the tree already shows.
    pub fn same(&self, id: usize, folders: &[String]) -> bool {
        let node = &self.nodes[id];
        let kids = node.kids.iter().map(|kid| &self.nodes[*kid].path);
        node.more != folders.is_empty() && kids.eq(folders)
    }
    // Puts what was read from the disk in place of what was only assumed.
    pub fn fill(&mut self, id: usize, folders: Vec<String>) {
        let old = std::mem::take(&mut self.nodes[id].kids);
        let known: HashMap<String, usize> = (old.iter())
            .map(|kid| (key(&self.nodes[*kid].path), *kid))
            .collect();
        let mut seen = HashSet::new();
        for path in folders {
            let same = if known.is_empty() {
                None
            } else {
                known.get(&key(&path)).copied()
            };
            if let Some(kid) = same {
                self.nodes[id].kids.push(kid);
                seen.insert(kid);
            } else {
                let kid = self.add(Some(id), "", path);
                self.nodes[kid].more = true;
            }
        }
        // For instance a hidden folder that is open in the list.
        for kid in old.into_iter().filter(|kid| !seen.contains(kid)) {
            let name = disk::sort_key(self.nodes[kid].label());
            let nodes = &self.nodes;
            let at = nodes[id]
                .kids
                .partition_point(|k| disk::sort_key(nodes[*k].label()) < name);
            self.nodes[id].kids.insert(at, kid);
        }
        self.nodes[id].more = !self.nodes[id].kids.is_empty();
    }
    // Lists what is unfolded, keeping the same first row.
    pub fn unroll(&mut self) {
        let first = self.rows.get(self.top).copied();
        self.rows.clear();
        let mut next: Vec<usize> = (0..self.nodes.len().min(self.drives + 1))
            .filter(|id| self.nodes[*id].parent.is_none())
            .rev()
            .collect();
        while let Some(id) = next.pop() {
            self.rows.push(id);
            if self.nodes[id].open {
                next.extend(self.nodes[id].kids.iter().rev());
            }
        }
        if let Some(row) = first.and_then(|id| self.row_of(id)) {
            self.top = row;
        }
        self.top = self.top.min(self.last_top());
    }
    pub fn last_top(&self) -> usize {
        self.rows.len().saturating_sub(self.page.max(1))
    }
    pub fn row_of(&self, id: usize) -> Option<usize> {
        self.rows.iter().position(|row| *row == id)
    }
    pub fn chain(&self, id: usize) -> Vec<usize> {
        let above = |id: &usize| self.nodes[*id].parent;
        let mut chain: Vec<_> = std::iter::successors(above(&id), above).collect();
        chain.reverse();
        chain
    }
    // The parents to pin, and how many higher ones did not fit.
    pub fn sticky(&self) -> (Vec<usize>, i32) {
        let most = (self.page * 2 / 5).clamp(1, MOST);
        let seen = self.rows.iter().skip(self.top).take(most + 1);
        let chains: Vec<_> = seen.map(|id| self.chain(*id)).collect();
        let count = settle(|i| chains.get(i).map_or(0, Vec::len), most);
        let Some(chain) = chains.get(count) else {
            return (Vec::new(), 0);
        };
        // The nearest parents matter most when not all of them fit.
        let skip = if count == most {
            chain.len().saturating_sub(count)
        } else {
            0
        };
        let rows = chain.iter().skip(skip).take(count).copied().collect();
        (rows, skip as i32)
    }
    // Scrolls as little as needed, never leaving the row under the pinned ones.
    pub fn show(&mut self, id: usize) {
        let Some(row) = self.row_of(id) else {
            return;
        };
        self.top = self.top.min(row);
        self.top = self.top.max((row + 1).saturating_sub(self.page.max(1)));
        while self.top > 0 && row - self.top < self.sticky().0.len() {
            self.top -= 1;
        }
    }
    // Folding away the chosen folder leaves the choice on its parent.
    pub fn fold(&mut self, id: usize, open: bool) {
        self.nodes[id].open = open;
        if !open
            && self
                .caret
                .is_some_and(|caret| self.chain(caret).contains(&id))
        {
            self.caret = Some(id);
        }
        self.unroll();
    }
}

#[test]
fn pinned_rows_follow_the_folder_below_them() {
    let count = |depths: &[usize], most| settle(|i| *depths.get(i).unwrap_or(&0), most);
    assert_eq!(count(&[0, 1, 1], 5), 0);
    // Deep inside: as many rows as parents.
    assert_eq!(count(&[4, 4, 4, 4, 4, 4], 9), 4);
    // The covered items may be parents themselves.
    assert_eq!(count(&[1, 2, 3, 4, 4, 4], 9), 4);
    // Too deep for the window.
    assert_eq!(count(&[8; 9], 3), 3);
    // The end of a branch, followed by a folder of a higher level.
    assert_eq!(count(&[3, 3, 1, 1], 9), 1);
    assert_eq!(count(&[], 9), 0);
}

#[test]
fn folders_read_later_keep_what_is_already_open() {
    let mut tree = Tree {
        page: 10,
        ..Default::default()
    };
    tree.add(None, "Ulubione", String::new());
    tree.add(None, "Ostatnie", "x".into());
    tree.drives = tree.add(None, "Dyski", String::new());
    let drive = tree.branch(tree.drives, r"E:\");
    let open = tree.branch(drive, r"E:\Projekt");
    tree.fold(tree.drives, true);
    tree.fold(drive, true);
    tree.caret = Some(open);
    let folders = (0..5000).map(|i| format!(r"E:\Folder {i:04}"));
    tree.fill(drive, folders.chain([r"E:\projekt".into()]).collect());
    tree.unroll();
    assert_eq!(tree.rows.len(), 4 + 5001);
    assert_eq!(tree.rows.last(), Some(&open));
    tree.show(open);
    let row = tree.row_of(open).unwrap() - tree.top;
    assert!(row < tree.page && row >= tree.sticky().0.len());
    // The rows in sight stay where they are.
    let first = tree.rows[tree.top];
    let kid = tree.branch(drive, r"E:\Folder 0001");
    tree.fill(kid, vec![r"E:\Folder 0001\A".into()]);
    tree.fold(kid, true);
    assert_eq!(tree.rows[tree.top], first);
    // Reading again keeps the open branches and drops what is gone.
    let again = vec![r"E:\Folder 0001".into(), r"E:\Nowy".into()];
    assert!(!tree.same(drive, &again));
    let old = tree.nodes[drive].kids.clone();
    for id in old.into_iter().filter(|id| *id != kid && *id != open) {
        tree.cut(id);
    }
    tree.fill(drive, again);
    tree.unroll();
    let paths: Vec<_> = tree.rows.iter().map(|id| tree.nodes[*id].label()).collect();
    let expected = [
        "Ulubione",
        "Ostatnie",
        "Dyski",
        "Dysk E:",
        "Folder 0001",
        "A",
        "Nowy",
        "Projekt",
    ];
    assert_eq!(paths, expected);
    tree.fold(open, true);
    let deep = tree.branch(open, r"E:\Projekt\A");
    tree.caret = Some(deep);
    tree.cut(open);
    assert_eq!(tree.caret, Some(drive));
    tree.fold(drive, false);
    assert_eq!((tree.caret, tree.top), (Some(drive), 0));
}
