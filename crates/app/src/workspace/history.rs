//! Back and Forward: the notes and views a tab has shown, as in a web browser.
//!
//! Each tab has its own history, kept while the window is open. Switching tabs is not part of it.

use std::path::{Path, PathBuf};

use gpui_kit::{Pixels, Point};

use crate::editor::ViewMode;

/// How many places a tab remembers in each direction.
const LIMIT: usize = 100;

/// Something a tab showed, and where in it the reader was.
#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    File { path: PathBuf, mode: ViewMode, caret: usize, scroll: Point<Pixels> },
    View { kind: String, arg: Option<String> },
}

#[derive(Clone, Debug, Default)]
pub struct History {
    back: Vec<Place>,
    forward: Vec<Place>,
}

impl History {
    pub fn can_go(&self, back: bool) -> bool {
        !if back { &self.back } else { &self.forward }.is_empty()
    }

    /// The tab leaves `from` for something new, which ends the way forward.
    pub fn visit(&mut self, from: Place) {
        self.forward.clear();
        push(&mut self.back, from);
    }

    /// The place one step away, with `here` remembered in the other direction. Places `there` says
    /// are gone (a deleted note, a view whose plugin is off) are dropped on the way.
    pub fn step(&mut self, back: bool, here: Place, there: impl Fn(&Place) -> bool) -> Option<Place> {
        let (from, to) = if back { (&mut self.back, &mut self.forward) } else { (&mut self.forward, &mut self.back) };
        while let Some(place) = from.pop() {
            if there(&place) {
                push(to, here);
                return Some(place);
            }
        }
        None
    }

    /// Files moved from the first path to the second (vault paths): the history follows them.
    pub fn renamed(&mut self, root: &Path, moves: &[(String, String)]) {
        for place in self.back.iter_mut().chain(self.forward.iter_mut()) {
            match place {
                Place::File { path, .. } => {
                    if let Some((_, new)) = moves.iter().find(|(old, _)| root.join(old) == *path) {
                        *path = root.join(new);
                    }
                }
                Place::View { arg: Some(arg), .. } => {
                    if let Some((_, new)) = moves.iter().find(|(old, _)| old == arg) {
                        *arg = new.clone();
                    }
                }
                Place::View { .. } => {}
            }
        }
    }
}

fn push(list: &mut Vec<Place>, place: Place) {
    list.push(place);
    if list.len() > LIMIT {
        list.remove(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(n: &str) -> Place {
        Place::File { path: n.into(), mode: ViewMode::default(), caret: 0, scroll: Point::default() }
    }

    #[test]
    fn back_and_forward_retrace_the_way() {
        let mut h = History::default();
        assert!(!h.can_go(true) && !h.can_go(false));
        h.visit(p("a"));
        h.visit(p("b"));
        assert_eq!(h.step(true, p("c"), |_| true), Some(p("b")));
        assert_eq!(h.step(true, p("b"), |_| true), Some(p("a")));
        assert_eq!(h.step(true, p("a"), |_| true), None);
        assert_eq!(h.step(false, p("a"), |_| true), Some(p("b")));
        assert_eq!(h.step(false, p("b"), |_| true), Some(p("c")));
        assert!(!h.can_go(false));
    }

    #[test]
    fn a_new_visit_ends_the_way_forward() {
        let mut h = History::default();
        h.visit(p("a"));
        h.step(true, p("b"), |_| true);
        assert!(h.can_go(false));
        h.visit(p("a"));
        assert!(!h.can_go(false));
        assert!(h.can_go(true));
    }

    #[test]
    fn places_that_are_gone_are_skipped() {
        let mut h = History::default();
        h.visit(p("a"));
        h.visit(p("gone"));
        assert_eq!(h.step(true, p("c"), |x| *x != p("gone")), Some(p("a")));
        assert_eq!(h.step(false, p("a"), |_| true), Some(p("c")));
        // nothing left to go to: the tab stays, and nothing is added to the other side
        let mut h = History::default();
        h.visit(p("gone"));
        assert_eq!(h.step(true, p("c"), |_| false), None);
        assert!(!h.can_go(true) && !h.can_go(false));
    }

    #[test]
    fn renamed_files_stay_reachable() {
        let mut h = History::default();
        h.visit(p("/v/old.md"));
        h.visit(Place::View { kind: "app:image".into(), arg: Some("i.png".into()) });
        h.renamed(Path::new("/v"), &[("old.md".into(), "dir/new.md".into()), ("i.png".into(), "j.png".into())]);
        assert_eq!(h.step(true, p("x"), |_| true), Some(Place::View { kind: "app:image".into(), arg: Some("j.png".into()) }));
        assert_eq!(h.step(true, p("x"), |_| true), Some(p("/v/dir/new.md")));
    }

    #[test]
    fn a_long_history_forgets_its_start() {
        let mut h = History::default();
        for i in 0..LIMIT + 5 {
            h.visit(p(&i.to_string()));
        }
        assert_eq!(h.back.len(), LIMIT);
        assert_eq!(h.back[0], p("5"));
    }
}
