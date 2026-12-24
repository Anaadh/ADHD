//! Split panes: a binary tree of side-by-side and stacked splits, behaving as herdr's do.
//!
//! A new split halves the focused pane and takes the focus, a divider stays between 10% and 90%,
//! a resize step is 5%, and closing a pane returns the focus to the pane it came from.

pub type PaneId = u32;

/// Space between two panes, in points. The divider that a drag moves fills it.
pub const GAP: f32 = 8.0;
/// How far one key press in resize mode moves a divider.
pub const STEP: f32 = 0.05;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    /// Side by side, with a vertical divider.
    Row,
    /// One above the other, with a horizontal divider.
    Column,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Left,
    Down,
    Up,
    Right,
}

impl Dir {
    fn axis(self) -> Axis {
        match self {
            Dir::Left | Dir::Right => Axis::Row,
            Dir::Up | Dir::Down => Axis::Column,
        }
    }

    /// Towards larger coordinates.
    fn forward(self) -> bool {
        matches!(self, Dir::Right | Dir::Down)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn inset(self, by: f32) -> Rect {
        Rect {
            x: self.x + by,
            y: self.y + by,
            w: (self.w - 2.0 * by).max(0.0),
            h: (self.h - 2.0 * by).max(0.0),
        }
    }

    /// Start and end along `axis`.
    fn span(self, axis: Axis) -> (f32, f32) {
        match axis {
            Axis::Row => (self.x, self.x + self.w),
            Axis::Column => (self.y, self.y + self.h),
        }
    }

    /// The two halves of a split and the divider between them.
    fn split(self, axis: Axis, ratio: f32) -> (Rect, Rect, Rect) {
        let (start, end) = self.span(axis);
        let first = ((end - start - GAP).max(0.0) * ratio).round();
        let part = |from: f32, to: f32| match axis {
            Axis::Row => Rect {
                x: from,
                w: (to - from).max(0.0),
                ..self
            },
            Axis::Column => Rect {
                y: from,
                h: (to - from).max(0.0),
                ..self
            },
        };
        let (a, b) = (start + first, start + first + GAP);
        (part(start, a), part(b, end), part(a, b))
    }
}

/// The gap between two panes, which a drag moves.
#[derive(Clone, Debug, PartialEq)]
pub struct Divider {
    /// The split it belongs to: from the root, `false` for the first child and `true` for the second.
    pub path: Vec<bool>,
    pub axis: Axis,
    pub rect: Rect,
    pub ratio: f32,
    /// The length the ratio divides, in points.
    pub len: f32,
}

#[derive(Clone, Debug, PartialEq)]
enum Node {
    Leaf(PaneId),
    Split {
        axis: Axis,
        ratio: f32,
        first: Box<Node>,
        second: Box<Node>,
    },
}

impl Node {
    fn ids(&self, out: &mut Vec<PaneId>) {
        match self {
            Node::Leaf(id) => out.push(*id),
            Node::Split { first, second, .. } => {
                first.ids(out);
                second.ids(out);
            }
        }
    }

    fn leaf_mut(&mut self, id: PaneId) -> Option<&mut Node> {
        match self {
            Node::Leaf(own) if *own == id => Some(self),
            Node::Leaf(_) => None,
            Node::Split { first, second, .. } => match first.leaf_mut(id) {
                Some(node) => Some(node),
                None => second.leaf_mut(id),
            },
        }
    }

    /// The tree without `id`; its sibling takes the space.
    fn without(self, id: PaneId) -> Option<Node> {
        match self {
            Node::Leaf(own) => (own != id).then_some(Node::Leaf(own)),
            Node::Split {
                axis,
                ratio,
                first,
                second,
            } => match (first.without(id), second.without(id)) {
                (Some(first), Some(second)) => Some(Node::Split {
                    axis,
                    ratio,
                    first: Box::new(first),
                    second: Box::new(second),
                }),
                (one, other) => one.or(other),
            },
        }
    }

    fn swap(&mut self, a: PaneId, b: PaneId) {
        match self {
            Node::Leaf(id) if *id == a => *id = b,
            Node::Leaf(id) if *id == b => *id = a,
            Node::Leaf(_) => {}
            Node::Split { first, second, .. } => {
                first.swap(a, b);
                second.swap(a, b);
            }
        }
    }

    fn place(
        &self,
        area: Rect,
        path: &mut Vec<bool>,
        panes: &mut Vec<(PaneId, Rect)>,
        dividers: &mut Vec<Divider>,
    ) {
        match self {
            Node::Leaf(id) => panes.push((*id, area)),
            Node::Split {
                axis,
                ratio,
                first,
                second,
            } => {
                let (a, b, gap) = area.split(*axis, *ratio);
                let (start, end) = area.span(*axis);
                dividers.push(Divider {
                    path: path.clone(),
                    axis: *axis,
                    rect: gap,
                    ratio: *ratio,
                    len: (end - start - GAP).max(1.0),
                });
                path.push(false);
                first.place(a, path, panes, dividers);
                path.pop();
                path.push(true);
                second.place(b, path, panes, dividers);
                path.pop();
            }
        }
    }

    /// The path to `id`, with the axis of every split on the way.
    fn path_to(&self, id: PaneId) -> Option<Vec<(Axis, bool)>> {
        match self {
            Node::Leaf(own) => (*own == id).then(Vec::new),
            Node::Split {
                axis,
                first,
                second,
                ..
            } => {
                let (side, mut rest) = match first.path_to(id) {
                    Some(rest) => (false, rest),
                    None => (true, second.path_to(id)?),
                };
                rest.insert(0, (*axis, side));
                Some(rest)
            }
        }
    }

    fn ratio_mut(&mut self, path: &[bool]) -> Option<&mut f32> {
        match (self, path) {
            (Node::Split { ratio, .. }, []) => Some(ratio),
            (Node::Split { first, second, .. }, [side, rest @ ..]) => {
                if *side { second } else { first }.ratio_mut(rest)
            }
            (Node::Leaf(_), _) => None,
        }
    }
}

pub struct Layout {
    root: Node,
    focus: PaneId,
    /// Panes that had the focus before, oldest first.
    history: Vec<PaneId>,
    /// The focused pane fills the window.
    zoomed: bool,
}

impl Layout {
    /// One pane.
    pub fn new(id: PaneId) -> Layout {
        Layout {
            root: Node::Leaf(id),
            focus: id,
            history: Vec::new(),
            zoomed: false,
        }
    }

    pub fn focus(&self) -> PaneId {
        self.focus
    }

    pub fn zoomed(&self) -> bool {
        self.zoomed
    }

    pub fn ids(&self) -> Vec<PaneId> {
        let mut ids = Vec::new();
        self.root.ids(&mut ids);
        ids
    }

    /// Whether more than one pane is on screen, so panes need frames.
    pub fn framed(&self) -> bool {
        !self.zoomed && matches!(self.root, Node::Split { .. })
    }

    /// The panes on screen and the dividers between them.
    pub fn place(&self, area: Rect) -> (Vec<(PaneId, Rect)>, Vec<Divider>) {
        if self.zoomed {
            return (vec![(self.focus, area)], Vec::new());
        }
        self.place_all(area)
    }

    fn place_all(&self, area: Rect) -> (Vec<(PaneId, Rect)>, Vec<Divider>) {
        let (mut panes, mut dividers) = (Vec::new(), Vec::new());
        self.root
            .place(area, &mut Vec::new(), &mut panes, &mut dividers);
        (panes, dividers)
    }

    /// Focuses `id`. Moving to another pane ends the zoom.
    pub fn set_focus(&mut self, id: PaneId) {
        if id == self.focus || !self.ids().contains(&id) {
            return;
        }
        self.history.retain(|p| *p != id);
        self.history.push(self.focus);
        self.focus = id;
        self.zoomed = false;
    }

    /// Halves the focused pane and focuses pane `new` in the new half, on the right or below.
    pub fn split(&mut self, axis: Axis, new: PaneId) {
        let old = self.focus;
        if let Some(leaf) = self.root.leaf_mut(old) {
            *leaf = Node::Split {
                axis,
                ratio: 0.5,
                first: Box::new(Node::Leaf(old)),
                second: Box::new(Node::Leaf(new)),
            };
        }
        self.zoomed = false;
        self.set_focus(new);
    }

    /// Removes a pane. Returns false when it was the last one, which stays in the tree.
    pub fn close(&mut self, id: PaneId) -> bool {
        let ids = self.ids();
        let Some(at) = ids.iter().position(|p| *p == id) else {
            return true;
        };
        let Some(root) = self.root.clone().without(id) else {
            return false;
        };
        self.root = root;
        self.history.retain(|p| *p != id);
        if self.focus == id {
            let beside = if at > 0 { ids[at - 1] } else { ids[1] };
            self.focus = self.history.pop().unwrap_or(beside);
            self.zoomed = false;
        }
        if matches!(self.root, Node::Leaf(_)) {
            self.zoomed = false;
        }
        true
    }

    /// The nearest pane beside the focused one; the one sharing the longer edge wins a tie.
    fn neighbour(&self, dir: Dir, area: Rect) -> Option<PaneId> {
        let (panes, _) = self.place_all(area);
        let from = panes.iter().find(|(id, _)| *id == self.focus)?.1;
        let along = dir.axis();
        let across = if along == Axis::Row {
            Axis::Column
        } else {
            Axis::Row
        };
        let (start, end) = from.span(along);
        let (low, high) = from.span(across);
        let mut best: Option<(f32, f32, PaneId)> = None;
        for (id, rect) in panes {
            let (s, e) = rect.span(along);
            let (l, h) = rect.span(across);
            let distance = if dir.forward() { s - end } else { start - e };
            let shared = high.min(h) - low.max(l);
            if id == self.focus || distance < 0.0 || shared <= 0.0 {
                continue;
            }
            if best.is_none_or(|(d, o, _)| distance < d || (distance == d && shared > o)) {
                best = Some((distance, shared, id));
            }
        }
        best.map(|(_, _, id)| id)
    }

    pub fn move_focus(&mut self, dir: Dir, area: Rect) {
        if let Some(id) = self.neighbour(dir, area) {
            self.set_focus(id);
        }
    }

    /// Focuses the next pane in tree order, or the previous one.
    pub fn cycle(&mut self, back: bool) {
        let ids = self.ids();
        let at = ids.iter().position(|p| *p == self.focus).unwrap_or(0);
        let step = if back { ids.len() - 1 } else { 1 };
        self.set_focus(ids[(at + step) % ids.len()]);
    }

    /// Exchanges the focused pane with its neighbour; the focus travels with it.
    pub fn swap(&mut self, dir: Dir, area: Rect) {
        if let Some(id) = self.neighbour(dir, area) {
            self.root.swap(self.focus, id);
            self.zoomed = false;
        }
    }

    /// Lets the focused pane fill the window. A lone pane already does.
    pub fn set_zoom(&mut self, on: bool) {
        self.zoomed = on && matches!(self.root, Node::Split { .. });
    }

    /// Moves the focused pane's divider in `dir`: the divider on that side when there is one,
    /// else the one on the opposite side.
    pub fn resize(&mut self, dir: Dir) {
        let Some(path) = self.root.path_to(self.focus) else {
            return;
        };
        let nearest = |side: Option<bool>| {
            path.iter()
                .rposition(|(axis, s)| *axis == dir.axis() && side.is_none_or(|want| *s == want))
        };
        // The divider on the right or bottom edge is the one whose first child holds the pane.
        let Some(depth) = nearest(Some(!dir.forward())).or_else(|| nearest(None)) else {
            return;
        };
        let path: Vec<bool> = path[..depth].iter().map(|(_, side)| *side).collect();
        let step = if dir.forward() { STEP } else { -STEP };
        if let Some(ratio) = self.root.ratio_mut(&path).map(|r| *r + step) {
            self.set_ratio(&path, ratio);
        }
    }

    pub fn set_ratio(&mut self, path: &[bool], ratio: f32) {
        self.zoomed = false;
        if let Some(r) = self.root.ratio_mut(path) {
            *r = ratio.clamp(0.1, 0.9);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect {
        x: 0.0,
        y: 0.0,
        w: 1008.0,
        h: 508.0,
    };

    fn rect(l: &Layout, id: PaneId) -> Rect {
        l.place(AREA).0.into_iter().find(|p| p.0 == id).unwrap().1
    }

    /// Pane 0 on the left; 1 above 2 on the right, with 2 focused.
    fn three() -> Layout {
        let mut l = Layout::new(0);
        l.split(Axis::Row, 1);
        l.split(Axis::Column, 2);
        l
    }

    #[test]
    fn splits_halve_the_focused_pane() {
        let l = three();
        assert_eq!(
            rect(&l, 0),
            Rect {
                x: 0.0,
                y: 0.0,
                w: 500.0,
                h: 508.0
            }
        );
        assert_eq!(
            rect(&l, 1),
            Rect {
                x: 508.0,
                y: 0.0,
                w: 500.0,
                h: 250.0
            }
        );
        assert_eq!(
            rect(&l, 2),
            Rect {
                x: 508.0,
                y: 258.0,
                w: 500.0,
                h: 250.0
            }
        );
        assert_eq!(l.focus(), 2);
    }

    #[test]
    fn focus_moves_to_the_neighbour() {
        let mut l = three();
        l.move_focus(Dir::Up, AREA);
        assert_eq!(l.focus(), 1);
        l.move_focus(Dir::Left, AREA);
        assert_eq!(l.focus(), 0);
        l.move_focus(Dir::Left, AREA);
        assert_eq!(l.focus(), 0, "nothing further left");
        l.cycle(true);
        assert_eq!(l.focus(), 2, "wraps around");
    }

    #[test]
    fn closing_returns_to_the_previous_pane() {
        let mut l = three();
        l.set_focus(0);
        l.set_focus(2);
        assert!(l.close(2));
        assert_eq!(l.focus(), 0);
        assert_eq!(rect(&l, 1).h, 508.0, "the sibling takes the space");
        assert!(l.close(0));
        assert_eq!(l.focus(), 1);
        assert!(!l.close(1), "the last pane stays");
    }

    #[test]
    fn resize_moves_the_near_divider_and_clamps() {
        let mut l = three();
        l.resize(Dir::Left);
        assert_eq!(rect(&l, 0).w, 450.0);
        l.resize(Dir::Down); // Only the divider above pane 2 can move, so the pane shrinks.
        assert_eq!(rect(&l, 1).h, 275.0);
        for _ in 0..30 {
            l.resize(Dir::Left);
        }
        assert_eq!(rect(&l, 0).w, 100.0);
    }

    #[test]
    fn swap_and_zoom() {
        let mut l = three();
        l.swap(Dir::Left, AREA);
        assert_eq!((l.focus(), rect(&l, 2).x, rect(&l, 0).x), (2, 0.0, 508.0));
        l.set_zoom(true);
        assert_eq!(l.place(AREA), (vec![(2, AREA)], vec![]));
        l.cycle(false);
        assert!(!l.zoomed());
        let mut one = Layout::new(0);
        one.set_zoom(true);
        assert!(!one.zoomed(), "a lone pane has nothing to zoom over");
    }
}
