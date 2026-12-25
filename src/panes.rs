// Up to four tabs side by side. Every pane has a list of its own, and the rest
// of the window works with the active one.
use crate::{App, CARD_RADIUS, client, disk::Sort, drop, list::List, places, theme};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::Ole::RevokeDragDrop,
        UI::{
            Controls::*,
            Input::KeyboardAndMouse::{ReleaseCapture, SetCapture},
            WindowsAndMessaging::*,
        },
    },
    core::{Result, w},
};

pub const FILE: &str = "panes.json";
// The buttons for one, two and three columns, and for four tiles.
pub const ONE: usize = 124;
pub const FOUR: usize = 127;
const GAP: i32 = 8;
const TITLE: i32 = 32;
const NARROWEST: i32 = 240;
const LOWEST: i32 = 130;
// The border beside the tree, after those between panes.
const TREE: usize = 5;
// Borders of two columns, of three, and of tiles across and down.
type Splits = [f32; 5];
const EVEN: Splits = [0.5, 1.0 / 3.0, 2.0 / 3.0, 0.5, 0.5];

// How folders are sorted, the same in all panes.
pub type Sorts = Rc<RefCell<HashMap<String, (Sort, bool)>>>;
type Saved = (Splits, Vec<usize>);

pub struct Panes {
    all: RefCell<Vec<Rc<List>>>,
    active: RefCell<Rc<List>>,
    sorts: Sorts,
    splits: Cell<Splits>,
    // The border held with the mouse.
    held: Cell<Option<usize>>,
    // Whether the lists already accept dragged files.
    open: Cell<bool>,
}
impl Panes {
    pub fn new(parent: HWND, font: HFONT, dpi: i32) -> Result<Self> {
        let sorts = Sorts::default();
        crate::looks::load(&sorts);
        let list = make(parent, font, dpi, &sorts)?;
        Ok(Self {
            all: RefCell::new(vec![list.clone()]),
            active: RefCell::new(list),
            sorts,
            splits: Cell::new(EVEN),
            held: Cell::default(),
            open: Cell::default(),
        })
    }
}

fn make(parent: HWND, font: HFONT, dpi: i32, sorts: &Sorts) -> Result<Rc<List>> {
    let style = LVS_REPORT | LVS_OWNERDATA | LVS_EDITLABELS | LVS_SHOWSELALWAYS;
    // Hidden until it gets its place, which is faster.
    unsafe {
        let list = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            WC_LISTVIEWW,
            w!("Pliki"),
            WS_CHILD | WS_TABSTOP | WINDOW_STYLE(style),
            0,
            0,
            0,
            0,
            Some(parent),
            Some(HMENU(112 as *mut _)),
            None,
            None,
        )?;
        SendMessageW(list, WM_SETFONT, Some(WPARAM(font.0 as usize)), None);
        let ink = Some(LPARAM(theme::INK.0 as isize));
        SendMessageW(list, LVM_SETTEXTCOLOR, None, ink);
        Ok(Rc::new(List::new(list, parent, dpi, sorts.clone())))
    }
}

// The middle of a border, far enough from both ends.
fn cut(from: i32, to: i32, part: f32, least: i32) -> i32 {
    let at = from + ((to - from) as f32 * part) as i32;
    at.min(to - least).max(from + least)
}

// Where the panes stand: columns, or tiles when there are four.
fn arrange(all: RECT, count: usize, splits: &Splits, px: impl Fn(i32) -> i32) -> Vec<RECT> {
    let half = px(GAP) / 2;
    let least = px(NARROWEST) + half;
    let column = |from: i32, to: i32| RECT {
        left: from,
        right: to,
        ..all
    };
    let (l, r) = (all.left, all.right);
    match count {
        2 => {
            let x = cut(l, r, splits[0], least);
            vec![column(l, x - half), column(x + half, r)]
        }
        3 => {
            let x = cut(l, r, splits[1], least).min(r - 2 * least - half);
            let y = cut(l, r, splits[2], least).max(x + least + half);
            vec![
                column(l, x - half),
                column(x + half, y - half),
                column(y + half, r),
            ]
        }
        4 => {
            let x = cut(l, r, splits[3], least);
            let y = cut(all.top, all.bottom, splits[4], px(LOWEST) + half);
            let mut tiles = Vec::new();
            for (top, bottom) in [(all.top, y - half), (y + half, all.bottom)] {
                for (left, right) in [(l, x - half), (x + half, r)] {
                    tiles.push(RECT {
                        left,
                        top,
                        right,
                        bottom,
                    });
                }
            }
            tiles
        }
        _ => vec![all],
    }
}

impl App {
    // The list that the rest of the window works with.
    pub fn list(&self) -> Rc<List> {
        self.panes.active.borrow().clone()
    }
    pub fn lists(&self) -> Vec<Rc<List>> {
        self.panes.all.borrow().clone()
    }
    pub fn list_of(&self, hwnd: HWND) -> Option<Rc<List>> {
        let all = self.panes.all.borrow();
        all.iter().find(|list| list.hwnd == hwnd).cloned()
    }
    pub fn pane_count(&self) -> usize {
        self.panes.all.borrow().len()
    }
    // What is being dragged out of any pane.
    pub fn dragged(&self) -> Vec<String> {
        let lists = self.lists();
        let all = lists.iter().map(|list| list.dragged.borrow().clone());
        all.into_iter().find(|p| !p.is_empty()).unwrap_or_default()
    }

    // Panes on screen. Three columns need a wide window.
    pub fn cards(&self) -> Vec<(Rc<List>, RECT)> {
        let mut lists = self.lists();
        let room = self.areas().card;
        let px = |n| self.px(n);
        if lists.len() == 3 && room.right - room.left < 3 * px(NARROWEST + GAP) {
            // The active one always stays.
            let last = lists[2].hwnd == self.list().hwnd;
            lists.remove(if last { 1 } else { 2 });
        }
        let places = arrange(room, lists.len(), &self.panes.splits.get(), px);
        lists.into_iter().zip(places).collect()
    }
    pub fn active_card(&self) -> RECT {
        let active = self.list().hwnd;
        let cards = self.cards();
        let found = cards.iter().find(|(list, _)| list.hwnd == active);
        found.map_or(self.areas().card, |(_, card)| *card)
    }
    pub fn layout_panes(&self) {
        let cards = self.cards();
        let active = self.list().hwnd;
        let many = self.pane_count() > 1;
        for list in self.lists() {
            if !cards.iter().any(|(shown, _)| shown.hwnd == list.hwnd) {
                unsafe {
                    let _ = ShowWindow(list.hwnd, SW_HIDE);
                }
            }
        }
        for (list, card) in &cards {
            let mut area = theme::inset(*card, self.px(8), self.px(6));
            if many {
                area.top = card.top + self.px(TITLE);
            }
            if list.hwnd == active {
                area.bottom -= self.filter_height();
            }
            list.stand(&area, many);
        }
        self.layout_filter();
        self.repaint_panes();
    }
    pub fn repaint_panes(&self) {
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), Some(&self.areas().card), false);
        }
    }
    pub fn paint_panes(&self, dc: HDC) {
        let cards = self.cards();
        let radius = self.px(CARD_RADIUS);
        let active = self.list().hwnd;
        let many = self.pane_count() > 1;
        for (list, card) in &cards {
            let chosen = list.hwnd == active;
            if !many || !chosen {
                theme::shape(dc, card, radius, theme::PAPER, theme::FROST);
            } else {
                let edge = self.px(2);
                theme::framed(dc, card, radius, theme::PAPER, theme::FROST, edge);
            }
            if many {
                let title = RECT {
                    left: card.left + self.px(14),
                    top: card.top + self.px(4),
                    right: card.right - self.px(14),
                    bottom: card.top + self.px(TITLE - 2),
                };
                let color = if chosen {
                    theme::ACCENT_INK
                } else {
                    theme::MUTED
                };
                let name = self.pane_name(list.hwnd);
                theme::label(dc, &name, &title, self.fonts.group, color, DT_LEFT);
            }
        }
    }

    // Which pane is active
    pub fn activate(&self, hwnd: HWND) {
        if self.list().hwnd == hwnd {
            return;
        }
        let Some(list) = self.list_of(hwnd) else {
            return;
        };
        self.show_filter(false);
        self.hide_preview();
        let shown = self.cards().iter().any(|(list, _)| list.hwnd == hwnd);
        let old = self.panes.active.replace(list);
        old.repaint();
        if !shown {
            self.layout_panes();
        }
        self.address();
        self.repaint_tabs();
        self.repaint_panes();
        self.repaint_views();
    }
    // Tab goes through the panes and then the tree, Shift+Tab goes back.
    pub fn next_part(&self, tree: bool, back: bool) {
        let cards = self.cards();
        let active = self.list().hwnd;
        let now = if tree {
            cards.len()
        } else {
            let place = cards.iter().position(|(list, _)| list.hwnd == active);
            place.unwrap_or(0)
        };
        let all = cards.len() + 1;
        let next = (now + if back { all - 1 } else { 1 }) % all;
        match cards.get(next) {
            Some((list, _)) => {
                self.activate(list.hwnd);
                self.focus_list();
            }
            None => self.sidebar.take_focus(),
        }
    }
    pub fn show_panes(&self, want: usize) {
        if !(1..=4).contains(&want) || want == self.pane_count() {
            return self.focus_list();
        }
        self.show_filter(false);
        self.hide_preview();
        let mut new = Vec::new();
        while self.pane_count() < want {
            let Some(list) = self.add_pane() else {
                break;
            };
            let tab = self.spare_tab();
            self.assign_tab(tab, list.hwnd);
            new.push((tab, list));
        }
        while self.pane_count() > want {
            let active = self.list().hwnd;
            let lists = self.lists();
            let last = lists.iter().rfind(|list| list.hwnd != active);
            let Some(last) = last else {
                break;
            };
            self.free_tab(last);
            self.drop_pane(last.hwnd);
        }
        // The lists open their folders once they have a size.
        self.layout();
        for (tab, list) in new {
            self.fill_pane(tab, &list);
        }
        self.repaint_views();
        self.repaint_tabs();
        self.focus_list();
    }
    fn add_pane(&self) -> Option<Rc<List>> {
        let list = make(self.hwnd, self.fonts.tree, self.dpi, &self.panes.sorts).ok()?;
        self.panes.all.borrow_mut().push(list.clone());
        if self.panes.open.get() {
            let _ = drop::Target::register(list.hwnd, drop::Zone::List);
        }
        Some(list)
    }
    // Files can be dropped on the lists from now on.
    pub fn open_panes(&self) {
        self.panes.open.set(true);
        for list in self.lists() {
            let _ = drop::Target::register(list.hwnd, drop::Zone::List);
        }
    }
    // A pane that lost its last tab. Another one becomes active.
    pub fn remove_pane(&self, hwnd: HWND) {
        let lists = self.lists();
        if lists.len() < 2 {
            return;
        }
        let index = lists.iter().position(|list| list.hwnd == hwnd);
        if self.list().hwnd == hwnd {
            let index = index.unwrap_or(0);
            let beside = if index > 0 { index - 1 } else { 1 };
            self.activate(lists[beside].hwnd);
        }
        self.drop_pane(hwnd);
        self.layout();
        self.repaint_views();
        self.focus_list();
    }
    fn drop_pane(&self, hwnd: HWND) {
        // Kept alive until its window is gone.
        let old = self.list_of(hwnd);
        self.panes.all.borrow_mut().retain(|list| list.hwnd != hwnd);
        unsafe {
            let _ = RevokeDragDrop(hwnd);
            let _ = DestroyWindow(hwnd);
        }
        std::mem::drop(old);
    }

    // Between two runs
    pub fn save_panes(&self) {
        let lists = self.lists();
        let tabs = lists.iter().filter_map(|list| self.tab_of(list.hwnd));
        let saved: Saved = (self.panes.splits.get(), tabs.collect());
        if let Ok(bytes) = serde_json::to_vec(&saved) {
            let _ = places::save(FILE, &bytes);
        }
    }
    // Back to one pane, for a new set of tabs.
    pub fn single_pane(&self) {
        let active = self.list().hwnd;
        for list in self.lists() {
            if list.hwnd != active {
                self.drop_pane(list.hwnd);
            }
        }
    }
    // The active pane already has its tab.
    pub fn restore_panes(&self, count: usize, current: usize) {
        let saved = serde_json::from_slice(&places::load(FILE));
        let Ok((splits, mut tabs)): serde_json::Result<Saved> = saved else {
            return;
        };
        if splits.iter().all(|part| (0.0..=1.0).contains(part)) {
            self.panes.splits.set(splits);
        }
        let mut seen = std::collections::HashSet::new();
        tabs.retain(|tab| *tab < count && seen.insert(*tab));
        if !(2..=4).contains(&tabs.len()) {
            return;
        }
        if !tabs.contains(&current) {
            tabs[0] = current;
        }
        let first = self.list();
        let mut order = Vec::new();
        for tab in tabs {
            if tab == current {
                order.push((tab, first.clone()));
            } else if let Some(list) = self.add_pane() {
                self.assign_tab(tab, list.hwnd);
                order.push((tab, list));
            }
        }
        *self.panes.all.borrow_mut() = order.iter().map(|(_, list)| list.clone()).collect();
        self.layout();
        for (tab, list) in order {
            if tab != current {
                self.fill_pane(tab, &list);
            }
        }
    }

    // The borders between panes
    fn borders(&self) -> Vec<(usize, RECT)> {
        let cards: Vec<_> = self.cards().into_iter().map(|(_, card)| card).collect();
        let more = self.px(3);
        let room = self.areas().card;
        let tree = RECT {
            left: room.left - 2 * more,
            right: room.left + more,
            ..room
        };
        let across = |a: &RECT, b: &RECT| RECT {
            left: a.right - more,
            right: b.left + more,
            top: a.top,
            bottom: self.areas().card.bottom,
        };
        let mut borders = match cards.len() {
            2 => vec![(0, across(&cards[0], &cards[1]))],
            3 => vec![
                (1, across(&cards[0], &cards[1])),
                (2, across(&cards[1], &cards[2])),
            ],
            4 => vec![
                (3, across(&cards[0], &cards[1])),
                (
                    4,
                    RECT {
                        left: cards[0].left,
                        top: cards[0].bottom - more,
                        right: cards[1].right,
                        bottom: cards[2].top + more,
                    },
                ),
            ],
            _ => Vec::new(),
        };
        borders.push((TREE, tree));
        borders
    }
    pub fn border_at(&self, point: POINT) -> Option<usize> {
        let borders = self.borders();
        let over = |(_, area): &&(usize, RECT)| unsafe { PtInRect(area, point) }.as_bool();
        borders.iter().find(over).map(|(index, _)| *index)
    }
    pub fn border_cursor(&self) -> Option<windows::core::PCWSTR> {
        let mut point = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut point);
            let _ = ScreenToClient(self.hwnd, &mut point);
        }
        let border = self.panes.held.get().or_else(|| self.border_at(point))?;
        Some(if border == 4 { IDC_SIZENS } else { IDC_SIZEWE })
    }
    // A press on the window itself: a border, or the edge and title of a pane.
    pub fn press_panes(&self, point: POINT) -> bool {
        if let Some(border) = self.border_at(point) {
            self.panes.held.set(Some(border));
            unsafe {
                SetCapture(self.hwnd);
            }
            return true;
        }
        let cards = self.cards();
        let inside = |card: &RECT| unsafe { PtInRect(card, point) }.as_bool();
        let Some((list, _)) = cards.iter().find(|(_, card)| inside(card)) else {
            return false;
        };
        if cards.len() > 1 {
            self.activate(list.hwnd);
            self.focus_list();
        }
        true
    }
    // A double click brings back the usual place. False when not on a border.
    pub fn reset_border(&self, point: POINT) -> bool {
        let Some(border) = self.border_at(point) else {
            return false;
        };
        if border == TREE {
            crate::place::usual_side();
        } else {
            let mut splits = self.panes.splits.get();
            splits[border] = EVEN[border];
            self.panes.splits.set(splits);
        }
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
        self.layout();
        true
    }
    pub fn drag_border(&self, point: POINT) {
        let Some(border) = self.panes.held.get() else {
            return;
        };
        if border == TREE {
            if crate::place::set_side(self.hwnd, self.dpi, point.x) {
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
                self.layout();
                unsafe {
                    let _ = UpdateWindow(self.hwnd);
                }
            }
            return;
        }
        let all = self.areas().card;
        let (at, from, to) = if border == 4 {
            (point.y, all.top, all.bottom)
        } else {
            (point.x, all.left, all.right)
        };
        let mut splits = self.panes.splits.get();
        splits[border] = ((at - from) as f32 / (to - from).max(1) as f32).clamp(0.0, 1.0);
        if splits != self.panes.splits.replace(splits) {
            self.layout_panes();
            unsafe {
                let _ = UpdateWindow(self.hwnd);
            }
        }
    }
    pub fn release_border(&self) {
        if self.panes.held.take().is_some() {
            unsafe {
                let _ = ReleaseCapture();
            }
        }
    }

    // The buttons. A narrow window has one, which opens a menu.
    pub fn all_pane_buttons(&self) -> bool {
        client(self.hwnd).right >= self.px(1000)
    }
    pub fn pane_button(&self, id: usize) {
        if self.all_pane_buttons() {
            return self.show_panes(id + 1 - ONE);
        }
        let mut area = RECT::default();
        unsafe {
            let _ = GetWindowRect(self.button(id), &mut area);
        }
        let point = POINT {
            x: area.left,
            y: area.bottom + self.px(4),
        };
        let chosen = crate::menu::panes(self.hwnd, point, self.pane_count());
        self.show_panes(if chosen == 0 {
            self.pane_count()
        } else {
            chosen
        });
    }
    // A picture of the layout made of small plates.
    pub fn draw_panes(&self, dc: HDC, area: &RECT, count: usize, color: COLORREF, back: COLORREF) {
        let (w, h) = (self.px(17), self.px(13));
        let left = (area.left + area.right - w) / 2;
        let top = (area.top + area.bottom - h) / 2;
        let gap = self.px(2);
        let (across, down) = if count == 4 {
            (2, 2)
        } else {
            (count as i32, 1)
        };
        for row in 0..down {
            for column in 0..across {
                let x = |n: i32| left + n * (w + gap) / across;
                let y = |n: i32| top + n * (h + gap) / down;
                let plate = RECT {
                    left: x(column),
                    top: y(row),
                    right: x(column + 1) - gap,
                    bottom: y(row + 1) - gap,
                };
                theme::shape(dc, &plate, self.px(1), color, back);
            }
        }
    }
}

#[test]
fn panes_fill_the_card() {
    let all = RECT {
        left: 256,
        top: 100,
        right: 1256,
        bottom: 700,
    };
    for count in 1..=4 {
        for part in [0.0, 0.3, 0.5, 1.0] {
            let cards = arrange(all, count, &[part; 5], |n| n);
            assert_eq!(cards.len(), count);
            assert_eq!((cards[0].left, cards[0].top), (all.left, all.top));
            let last = cards[count - 1];
            assert_eq!((last.right, last.bottom), (all.right, all.bottom));
            for card in &cards {
                assert!(count == 1 || card.right - card.left >= NARROWEST);
                assert!(card.bottom - card.top >= LOWEST);
            }
            if count == 3 {
                assert_eq!(cards[1].left - cards[0].right, GAP);
                assert_eq!(cards[2].left - cards[1].right, GAP);
            }
        }
    }
}
