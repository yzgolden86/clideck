//! Pure multi-tab and split-pane layout state.

use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PaneId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TabId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SplitId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitAxis {
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropEdge {
    Left,
    Right,
    Top,
    Bottom,
}

impl DropEdge {
    pub fn axis(self) -> SplitAxis {
        match self {
            Self::Left | Self::Right => SplitAxis::Horizontal,
            Self::Top | Self::Bottom => SplitAxis::Vertical,
        }
    }

    pub fn place_first(self) -> bool {
        matches!(self, Self::Left | Self::Top)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum PaneNode {
    Leaf {
        pane_id: PaneId,
        tabs: Vec<TabId>,
        active_tab: Option<TabId>,
    },
    Split {
        split_id: SplitId,
        axis: SplitAxis,
        ratio: f32,
        first: Box<PaneNode>,
        second: Box<PaneNode>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LayoutError {
    PaneNotFound(PaneId),
    TabNotFound(TabId),
    SplitNotFound(SplitId),
    DuplicateTab(TabId),
    DuplicatePane(PaneId),
    DuplicateSplit(SplitId),
}

impl fmt::Display for LayoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PaneNotFound(id) => write!(f, "pane {:?} not found", id),
            Self::TabNotFound(id) => write!(f, "tab {:?} not found", id),
            Self::SplitNotFound(id) => write!(f, "split {:?} not found", id),
            Self::DuplicateTab(id) => write!(f, "tab {:?} already exists", id),
            Self::DuplicatePane(id) => write!(f, "pane {:?} already exists", id),
            Self::DuplicateSplit(id) => write!(f, "split {:?} already exists", id),
        }
    }
}

impl std::error::Error for LayoutError {}

impl PaneNode {
    pub fn leaf(pane_id: PaneId) -> Self {
        Self::Leaf {
            pane_id,
            tabs: Vec::new(),
            active_tab: None,
        }
    }

    pub fn pane_id(&self) -> Option<PaneId> {
        match self {
            Self::Leaf { pane_id, .. } => Some(*pane_id),
            Self::Split { .. } => None,
        }
    }

    pub fn contains_pane(&self, pane_id: PaneId) -> bool {
        match self {
            Self::Leaf {
                pane_id: current, ..
            } => *current == pane_id,
            Self::Split { first, second, .. } => {
                first.contains_pane(pane_id) || second.contains_pane(pane_id)
            }
        }
    }

    pub fn contains_split(&self, split_id: SplitId) -> bool {
        match self {
            Self::Leaf { .. } => false,
            Self::Split { split_id: current, first, second, .. } => {
                *current == split_id || first.contains_split(split_id) || second.contains_split(split_id)
            }
        }
    }

    pub fn leaf_count(&self) -> usize {
        match self {
            Self::Leaf { .. } => 1,
            Self::Split { first, second, .. } => first.leaf_count() + second.leaf_count(),
        }
    }

    pub fn tab_count(&self) -> usize {
        match self {
            Self::Leaf { tabs, .. } => tabs.len(),
            Self::Split { first, second, .. } => first.tab_count() + second.tab_count(),
        }
    }

    pub fn open_tab(&mut self, pane_id: PaneId, tab_id: TabId) -> Result<(), LayoutError> {
        if self.find_tab(tab_id).is_some() {
            return Err(LayoutError::DuplicateTab(tab_id));
        }
        let (tabs, active_tab) = self
            .leaf_mut(pane_id)
            .ok_or(LayoutError::PaneNotFound(pane_id))?;
        tabs.push(tab_id);
        *active_tab = Some(tab_id);
        Ok(())
    }

    /// Close a tab. Empty descendants are collapsed into their sibling.
    pub fn close_tab(&mut self, pane_id: PaneId, tab_id: TabId) -> Result<bool, LayoutError> {
        if !self.contains_pane(pane_id) {
            return Err(LayoutError::PaneNotFound(pane_id));
        }
        if !self.contains_tab_in_pane(pane_id, tab_id) {
            return Err(LayoutError::TabNotFound(tab_id));
        }
        let replacement = close_tab_recursive(self, pane_id, tab_id);
        if let Some(node) = replacement {
            *self = node;
        } else {
            *self = Self::leaf(pane_id);
        }
        Ok(true)
    }

    pub fn focus_pane(&self, pane_id: PaneId) -> bool {
        self.contains_pane(pane_id)
    }

    pub fn split_pane(
        &mut self,
        pane_id: PaneId,
        split_id: SplitId,
        axis: SplitAxis,
        new_pane_id: PaneId,
    ) -> Result<(), LayoutError> {
        if self.contains_split(split_id) {
            return Err(LayoutError::DuplicateSplit(split_id));
        }
        if self.contains_pane(new_pane_id) {
            return Err(LayoutError::DuplicatePane(new_pane_id));
        }
        if !self.contains_pane(pane_id) {
            return Err(LayoutError::PaneNotFound(pane_id));
        }
        if replace_leaf_with_split(self, pane_id, split_id, axis, new_pane_id) {
            Ok(())
        } else {
            Err(LayoutError::PaneNotFound(pane_id))
        }
    }

    pub fn set_split_ratio(&mut self, split_id: SplitId, ratio: f32) -> Result<(), LayoutError> {
        let ratio = if ratio.is_finite() { ratio } else { 0.5 };
        if set_split_ratio_recursive(self, split_id, ratio.clamp(0.15, 0.85)) {
            Ok(())
        } else {
            Err(LayoutError::SplitNotFound(split_id))
        }
    }

    pub fn move_tab_to_pane(&mut self, tab_id: TabId, to: PaneId) -> Result<(), LayoutError> {
        if !self.contains_pane(to) {
            return Err(LayoutError::PaneNotFound(to));
        }
        let from = self
            .find_tab(tab_id)
            .ok_or(LayoutError::TabNotFound(tab_id))?;
        if from == to {
            return Ok(());
        }
        self.close_tab(from, tab_id)?;
        self.open_tab(to, tab_id)
    }

    pub fn reorder_tab_in_pane(
        &mut self,
        pane_id: PaneId,
        from_tab: TabId,
        to_tab: TabId,
    ) -> Result<bool, LayoutError> {
        if from_tab == to_tab {
            return Ok(false);
        }
        let (tabs, active_tab) = self
            .leaf_mut(pane_id)
            .ok_or(LayoutError::PaneNotFound(pane_id))?;
        let Some(from_idx) = tabs.iter().position(|t| *t == from_tab) else {
            return Err(LayoutError::TabNotFound(from_tab));
        };
        let Some(to_idx) = tabs.iter().position(|t| *t == to_tab) else {
            return Err(LayoutError::TabNotFound(to_tab));
        };
        let moved = tabs.remove(from_idx);
        tabs.insert(to_idx, moved);
        *active_tab = Some(from_tab);
        Ok(true)
    }

    /// Split `target_pane` along `edge` and dock an existing `tab_id` into the new pane,
    /// collapsing the source pane cleanly if `tab_id` was its only tab.
    pub fn split_existing_tab_to_edge(
        &mut self,
        tab_id: TabId,
        target_pane: PaneId,
        edge: DropEdge,
        split_id: SplitId,
        new_pane_id: PaneId,
    ) -> Result<bool, LayoutError> {
        if self.contains_split(split_id) {
            return Err(LayoutError::DuplicateSplit(split_id));
        }
        if self.contains_pane(new_pane_id) {
            return Err(LayoutError::DuplicatePane(new_pane_id));
        }
        if !self.contains_pane(target_pane) {
            return Err(LayoutError::PaneNotFound(target_pane));
        }
        let source_pane = self
            .find_tab(tab_id)
            .ok_or(LayoutError::TabNotFound(tab_id))?;
        if source_pane == target_pane && self.tabs(source_pane).is_some_and(|t| t.len() <= 1) {
            return Ok(false);
        }
        self.close_tab(source_pane, tab_id)?;
        if !self.contains_pane(target_pane) {
            return Err(LayoutError::PaneNotFound(target_pane));
        }
        replace_leaf_with_oriented_split(
            self,
            target_pane,
            split_id,
            edge.axis(),
            new_pane_id,
            edge.place_first(),
        );
        self.open_tab(new_pane_id, tab_id)?;
        Ok(true)
    }

    pub fn split_new_tab_to_edge(
        &mut self,
        tab_id: TabId,
        target_pane: PaneId,
        edge: DropEdge,
        split_id: SplitId,
        new_pane_id: PaneId,
    ) -> Result<(), LayoutError> {
        if self.find_tab(tab_id).is_some() {
            return Err(LayoutError::DuplicateTab(tab_id));
        }
        if self.contains_split(split_id) {
            return Err(LayoutError::DuplicateSplit(split_id));
        }
        if self.contains_pane(new_pane_id) {
            return Err(LayoutError::DuplicatePane(new_pane_id));
        }
        if !self.contains_pane(target_pane) {
            return Err(LayoutError::PaneNotFound(target_pane));
        }
        replace_leaf_with_oriented_split(
            self, target_pane, split_id, edge.axis(), new_pane_id, edge.place_first(),
        );
        self.open_tab(new_pane_id, tab_id)
    }

    /// Merge all tabs from `pane_id` into its sibling pane and remove the split.
    pub fn unsplit_pane_merge(&mut self, pane_id: PaneId) -> Result<Option<PaneId>, LayoutError> {
        if !self.contains_pane(pane_id) {
            return Err(LayoutError::PaneNotFound(pane_id));
        }
        if self.leaf_count() <= 1 {
            return Ok(None);
        }
        Ok(merge_into_sibling(self, pane_id))
    }

    pub fn next_tab(&mut self, pane_id: PaneId) -> Result<Option<TabId>, LayoutError> {
        self.rotate_tab(pane_id, 1)
    }
    pub fn prev_tab(&mut self, pane_id: PaneId) -> Result<Option<TabId>, LayoutError> {
        self.rotate_tab(pane_id, -1)
    }

    pub fn tabs(&self, pane_id: PaneId) -> Option<&[TabId]> {
        self.find_leaf(pane_id).map(|(tabs, _)| tabs)
    }
    pub fn active_tab(&self, pane_id: PaneId) -> Option<TabId> {
        self.find_leaf(pane_id)
            .and_then(|(_, active_tab)| active_tab)
    }

    pub fn activate_tab(&mut self, pane_id: PaneId, tab_id: TabId) -> Result<(), LayoutError> {
        let (tabs, active) = self.leaf_mut(pane_id).ok_or(LayoutError::PaneNotFound(pane_id))?;
        if !tabs.contains(&tab_id) {
            return Err(LayoutError::TabNotFound(tab_id));
        }
        *active = Some(tab_id);
        Ok(())
    }

    fn rotate_tab(
        &mut self,
        pane_id: PaneId,
        direction: i32,
    ) -> Result<Option<TabId>, LayoutError> {
        let (tabs, active_tab) = self
            .leaf_mut(pane_id)
            .ok_or(LayoutError::PaneNotFound(pane_id))?;
        if tabs.is_empty() {
            return Ok(None);
        }
        let current = active_tab
            .and_then(|tab| tabs.iter().position(|item| *item == tab))
            .unwrap_or(0);
        let next = (current as i32 + direction).rem_euclid(tabs.len() as i32) as usize;
        *active_tab = Some(tabs[next]);
        Ok(*active_tab)
    }

    fn find_leaf(&self, pane_id: PaneId) -> Option<(&[TabId], Option<TabId>)> {
        match self {
            Self::Leaf {
                pane_id: current,
                tabs,
                active_tab,
            } if *current == pane_id => Some((tabs.as_slice(), *active_tab)),
            Self::Leaf { .. } => None,
            Self::Split { first, second, .. } => first
                .find_leaf(pane_id)
                .or_else(|| second.find_leaf(pane_id)),
        }
    }

    fn leaf_mut(&mut self, pane_id: PaneId) -> Option<(&mut Vec<TabId>, &mut Option<TabId>)> {
        match self {
            Self::Leaf {
                pane_id: current,
                tabs,
                active_tab,
            } if *current == pane_id => Some((tabs, active_tab)),
            Self::Leaf { .. } => None,
            Self::Split { first, second, .. } => {
                first.leaf_mut(pane_id).or_else(|| second.leaf_mut(pane_id))
            }
        }
    }

    pub fn find_tab(&self, tab_id: TabId) -> Option<PaneId> {
        match self {
            Self::Leaf { pane_id, tabs, .. } => tabs.contains(&tab_id).then_some(*pane_id),
            Self::Split { first, second, .. } => {
                first.find_tab(tab_id).or_else(|| second.find_tab(tab_id))
            }
        }
    }

    fn contains_tab_in_pane(&self, pane_id: PaneId, tab_id: TabId) -> bool {
        self.find_leaf(pane_id)
            .is_some_and(|(tabs, _)| tabs.contains(&tab_id))
    }
}

fn replace_leaf_with_split(
    node: &mut PaneNode,
    pane_id: PaneId,
    split_id: SplitId,
    axis: SplitAxis,
    new_pane_id: PaneId,
) -> bool {
    replace_leaf_with_oriented_split(node, pane_id, split_id, axis, new_pane_id, false)
}

fn replace_leaf_with_oriented_split(
    node: &mut PaneNode,
    pane_id: PaneId,
    split_id: SplitId,
    axis: SplitAxis,
    new_pane_id: PaneId,
    place_new_first: bool,
) -> bool {
    match node {
        PaneNode::Leaf {
            pane_id: current, ..
        } if *current == pane_id => {
            let old = std::mem::replace(node, PaneNode::leaf(pane_id));
            let created = PaneNode::leaf(new_pane_id);
            let (first, second) = if place_new_first {
                (created, old)
            } else {
                (old, created)
            };
            *node = PaneNode::Split {
                split_id,
                axis,
                ratio: 0.5,
                first: Box::new(first),
                second: Box::new(second),
            };
            true
        }
        PaneNode::Leaf { .. } => false,
        PaneNode::Split { first, second, .. } => {
            replace_leaf_with_oriented_split(
                first,
                pane_id,
                split_id,
                axis,
                new_pane_id,
                place_new_first,
            ) || replace_leaf_with_oriented_split(
                second,
                pane_id,
                split_id,
                axis,
                new_pane_id,
                place_new_first,
            )
        }
    }
}

fn merge_into_sibling(node: &mut PaneNode, pane_id: PaneId) -> Option<PaneId> {
    let PaneNode::Split { first, second, .. } = node else {
        return None;
    };
    let (source, sibling) = if first.pane_id() == Some(pane_id) {
        (first, second)
    } else if second.pane_id() == Some(pane_id) {
        (second, first)
    } else {
        return merge_into_sibling(first, pane_id).or_else(|| merge_into_sibling(second, pane_id));
    };
    let PaneNode::Leaf { tabs, active_tab, .. } = source.as_mut() else {
        return None;
    };
    let destination = first_pane(sibling);
    let (destination_tabs, destination_active) = sibling.leaf_mut(destination)?;
    destination_tabs.append(tabs);
    if active_tab.is_some() {
        *destination_active = *active_tab;
    }
    *node = std::mem::replace(sibling.as_mut(), PaneNode::leaf(pane_id));
    Some(destination)
}

fn set_split_ratio_recursive(node: &mut PaneNode, split_id: SplitId, ratio: f32) -> bool {
    match node {
        PaneNode::Split {
            split_id: current,
            ratio: current_ratio,
            ..
        } if *current == split_id => {
            *current_ratio = ratio;
            true
        }
        PaneNode::Leaf { .. } => false,
        PaneNode::Split { first, second, .. } => {
            set_split_ratio_recursive(first, split_id, ratio)
                || set_split_ratio_recursive(second, split_id, ratio)
        }
    }
}

fn close_tab_recursive(node: &mut PaneNode, pane_id: PaneId, tab_id: TabId) -> Option<PaneNode> {
    match node {
        PaneNode::Leaf {
            pane_id: current,
            tabs,
            active_tab,
        } if *current == pane_id => {
            let index = tabs.iter().position(|item| *item == tab_id)?;
            tabs.remove(index);
            if *active_tab == Some(tab_id) {
                *active_tab = tabs.get(index.min(tabs.len().saturating_sub(1))).copied();
            }
            if tabs.is_empty() {
                None
            } else {
                Some(node.clone())
            }
        }
        PaneNode::Leaf { .. } => Some(node.clone()),
        PaneNode::Split { first, second, .. } => {
            if first.contains_pane(pane_id) {
                if let Some(replacement) = close_tab_recursive(first, pane_id, tab_id) {
                    **first = replacement;
                    Some(node.clone())
                } else {
                    Some((**second).clone())
                }
            } else if second.contains_pane(pane_id) {
                if let Some(replacement) = close_tab_recursive(second, pane_id, tab_id) {
                    **second = replacement;
                    Some(node.clone())
                } else {
                    Some((**first).clone())
                }
            } else {
                Some(node.clone())
            }
        }
    }
}

pub struct LayoutManager {
    root: PaneNode,
    focused_pane: PaneId,
}

impl LayoutManager {
    pub fn new(pane_id: PaneId) -> Self {
        Self {
            root: PaneNode::leaf(pane_id),
            focused_pane: pane_id,
        }
    }
    pub fn root(&self) -> &PaneNode {
        &self.root
    }
    pub fn focused_pane(&self) -> PaneId {
        self.focused_pane
    }
    pub fn open_tab(&mut self, tab_id: TabId) -> Result<(), LayoutError> {
        self.open_tab_in_pane(self.focused_pane, tab_id)
    }
    pub fn open_tab_in_pane(&mut self, pane_id: PaneId, tab_id: TabId) -> Result<(), LayoutError> {
        self.root.open_tab(pane_id, tab_id)
    }
    pub fn close_tab(&mut self, tab_id: TabId) -> Result<bool, LayoutError> {
        let pane = self.root.find_tab(tab_id).ok_or(LayoutError::TabNotFound(tab_id))?;
        let result = self.root.close_tab(pane, tab_id)?;
        if !self.root.contains_pane(self.focused_pane) {
            self.focused_pane = first_pane(&self.root);
        }
        Ok(result)
    }
    pub fn activate_tab(&mut self, tab_id: TabId) -> Result<(), LayoutError> {
        let pane = self.root.find_tab(tab_id).ok_or(LayoutError::TabNotFound(tab_id))?;
        self.root.activate_tab(pane, tab_id)?;
        self.focused_pane = pane;
        Ok(())
    }
    pub fn focus_pane(&mut self, pane_id: PaneId) -> Result<(), LayoutError> {
        if self.root.focus_pane(pane_id) {
            self.focused_pane = pane_id;
            Ok(())
        } else {
            Err(LayoutError::PaneNotFound(pane_id))
        }
    }
    pub fn split_pane(
        &mut self,
        axis: SplitAxis,
        split_id: SplitId,
        new_pane_id: PaneId,
    ) -> Result<(), LayoutError> {
        self.root
            .split_pane(self.focused_pane, split_id, axis, new_pane_id)
    }
    pub fn set_split_ratio(&mut self, split_id: SplitId, ratio: f32) -> Result<(), LayoutError> {
        self.root.set_split_ratio(split_id, ratio)
    }
    pub fn move_tab_to_pane(&mut self, tab_id: TabId, pane_id: PaneId) -> Result<(), LayoutError> {
        self.root.move_tab_to_pane(tab_id, pane_id)?;
        self.focused_pane = pane_id;
        Ok(())
    }
    pub fn reorder_tab_in_pane(
        &mut self,
        pane_id: PaneId,
        from_tab: TabId,
        to_tab: TabId,
    ) -> Result<bool, LayoutError> {
        let changed = self.root.reorder_tab_in_pane(pane_id, from_tab, to_tab)?;
        if changed {
            self.focused_pane = pane_id;
        }
        Ok(changed)
    }
    pub fn split_new_tab_to_edge(
        &mut self,
        tab_id: TabId,
        target_pane: PaneId,
        edge: DropEdge,
        split_id: SplitId,
        new_pane_id: PaneId,
    ) -> Result<(), LayoutError> {
        self.root.split_new_tab_to_edge(tab_id, target_pane, edge, split_id, new_pane_id)?;
        self.focused_pane = new_pane_id;
        Ok(())
    }
    pub fn split_existing_tab_to_edge(
        &mut self,
        tab_id: TabId,
        target_pane: PaneId,
        edge: DropEdge,
        split_id: SplitId,
        new_pane_id: PaneId,
    ) -> Result<bool, LayoutError> {
        let changed = self.root.split_existing_tab_to_edge(
            tab_id,
            target_pane,
            edge,
            split_id,
            new_pane_id,
        )?;
        if changed {
            self.focused_pane = new_pane_id;
        }
        Ok(changed)
    }
    pub fn unsplit_pane_merge(&mut self, pane_id: PaneId) -> Result<Option<PaneId>, LayoutError> {
        let dest = self.root.unsplit_pane_merge(pane_id)?;
        if let Some(dest) = dest {
            self.focused_pane = dest;
        }
        Ok(dest)
    }
    pub fn next_tab(&mut self) -> Result<Option<TabId>, LayoutError> {
        self.root.next_tab(self.focused_pane)
    }
    pub fn prev_tab(&mut self) -> Result<Option<TabId>, LayoutError> {
        self.root.prev_tab(self.focused_pane)
    }
}

fn first_pane(node: &PaneNode) -> PaneId {
    match node {
        PaneNode::Leaf { pane_id, .. } => *pane_id,
        PaneNode::Split { first, .. } => first_pane(first),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_ratio_is_clamped_and_tabs_rotate() {
        let mut layout = LayoutManager::new(PaneId(1));
        layout.open_tab(TabId(1)).unwrap();
        layout.open_tab(TabId(2)).unwrap();
        layout.set_split_ratio(SplitId(9), 0.1).unwrap_err();
        assert_eq!(layout.next_tab().unwrap(), Some(TabId(1)));
        assert_eq!(layout.prev_tab().unwrap(), Some(TabId(2)));
        layout
            .split_pane(SplitAxis::Horizontal, SplitId(9), PaneId(2))
            .unwrap();
        layout.set_split_ratio(SplitId(9), 2.0).unwrap();
        assert!(
            matches!(layout.root(), PaneNode::Split { ratio, .. } if (*ratio - 0.85).abs() < f32::EPSILON)
        );
    }

    #[test]
    fn closing_last_tab_collapses_empty_pane() {
        let mut layout = LayoutManager::new(PaneId(1));
        layout.open_tab(TabId(1)).unwrap();
        layout
            .split_pane(SplitAxis::Vertical, SplitId(2), PaneId(2))
            .unwrap();
        layout.close_tab(TabId(1)).unwrap();
        assert!(matches!(
            layout.root(),
            PaneNode::Leaf {
                pane_id: PaneId(2),
                ..
            }
        ));
    }

    #[test]
    fn moving_tabs_and_focusing_panes_work() {
        let mut layout = LayoutManager::new(PaneId(1));
        layout.open_tab(TabId(1)).unwrap();
        layout
            .split_pane(SplitAxis::Horizontal, SplitId(2), PaneId(2))
            .unwrap();
        layout.focus_pane(PaneId(2)).unwrap();
        layout.move_tab_to_pane(TabId(1), PaneId(2)).unwrap();
        assert_eq!(layout.root().tabs(PaneId(2)), Some([TabId(1)].as_slice()));
    }

    #[test]
    fn inactive_tabs_close_in_their_own_pane_and_activation_restores_focus() {
        let mut layout = LayoutManager::new(PaneId(1));
        layout.open_tab(TabId(1)).unwrap();
        layout.open_tab(TabId(2)).unwrap();
        layout.split_pane(SplitAxis::Horizontal, SplitId(3), PaneId(2)).unwrap();
        layout.focus_pane(PaneId(2)).unwrap();
        layout.open_tab(TabId(4)).unwrap();
        layout.activate_tab(TabId(1)).unwrap();
        layout.close_tab(TabId(4)).unwrap();
        assert_eq!(layout.focused_pane(), PaneId(1));
        assert_eq!(layout.root().active_tab(PaneId(1)), Some(TabId(1)));
        assert_eq!(layout.root().leaf_count(),1);
        assert_eq!(layout.root().tabs(PaneId(1)),Some([TabId(1),TabId(2)].as_slice()));
        layout.activate_tab(TabId(2)).unwrap();
        assert_eq!(layout.focused_pane(),PaneId(1));
        assert_eq!(layout.root().active_tab(PaneId(1)),Some(TabId(2)));
    }

    #[test]
    fn closing_inactive_tab_preserves_selected_tab() {
        let mut layout = LayoutManager::new(PaneId(1));
        layout.open_tab(TabId(1)).unwrap();
        layout.open_tab(TabId(2)).unwrap();
        layout.activate_tab(TabId(1)).unwrap();
        layout.close_tab(TabId(2)).unwrap();
        assert_eq!(layout.root().active_tab(PaneId(1)),Some(TabId(1)));
        assert_eq!(layout.root().tabs(PaneId(1)),Some([TabId(1)].as_slice()));
    }

    #[test]
    fn non_finite_split_ratios_reset_to_a_safe_center() {
        let mut layout = LayoutManager::new(PaneId(1));
        layout.split_pane(SplitAxis::Horizontal,SplitId(2),PaneId(2)).unwrap();
        for ratio in [f32::NAN,f32::INFINITY,f32::NEG_INFINITY] {
            layout.set_split_ratio(SplitId(2),ratio).unwrap();
            assert!(matches!(layout.root(),PaneNode::Split {ratio,..} if (*ratio-0.5).abs()<f32::EPSILON));
        }
    }

    #[test]
    fn drag_splitting_existing_tab_splits_same_and_cross_pane_and_merges_back() {
        let mut layout = LayoutManager::new(PaneId(1));
        layout.open_tab(TabId(1)).unwrap();
        // Cannot split a lone tab onto its own pane.
        assert!(
            !layout
                .split_existing_tab_to_edge(
                    TabId(1),
                    PaneId(1),
                    DropEdge::Right,
                    SplitId(10),
                    PaneId(2)
                )
                .unwrap()
        );
        layout.open_tab(TabId(2)).unwrap();
        // Drag Tab 2 onto Right edge of Pane 1 -> creates Pane 2 with Tab 2, Pane 1 keeps Tab 1.
        assert!(
            layout
                .split_existing_tab_to_edge(
                    TabId(2),
                    PaneId(1),
                    DropEdge::Right,
                    SplitId(10),
                    PaneId(2)
                )
                .unwrap()
        );
        assert_eq!(layout.focused_pane(), PaneId(2));
        assert_eq!(layout.root().leaf_count(), 2);
        assert_eq!(layout.root().tabs(PaneId(1)), Some([TabId(1)].as_slice()));
        assert_eq!(layout.root().tabs(PaneId(2)), Some([TabId(2)].as_slice()));

        // Drag Tab 2 onto Top edge of Pane 1 -> collapses Pane 2, places Tab 2 above Pane 1.
        assert!(
            layout
                .split_existing_tab_to_edge(
                    TabId(2),
                    PaneId(1),
                    DropEdge::Top,
                    SplitId(11),
                    PaneId(3)
                )
                .unwrap()
        );
        assert!(matches!(
            layout.root(),
            PaneNode::Split {
                axis: SplitAxis::Vertical,
                first,
                second,
                ..
            } if first.pane_id() == Some(PaneId(3)) && second.pane_id() == Some(PaneId(1))
        ));

        // Merge Pane 3 back into Pane 1 without losing any tab.
        assert_eq!(layout.unsplit_pane_merge(PaneId(3)).unwrap(), Some(PaneId(1)));
        assert_eq!(layout.root().leaf_count(), 1);
        assert_eq!(
            layout.root().tabs(PaneId(1)),
            Some([TabId(1), TabId(2)].as_slice())
        );

        // Reorder tabs within the pane.
        assert!(
            layout
                .reorder_tab_in_pane(PaneId(1), TabId(2), TabId(1))
                .unwrap()
        );
        assert_eq!(
            layout.root().tabs(PaneId(1)),
            Some([TabId(2), TabId(1)].as_slice())
        );
    }

    #[test]
    fn unsplit_merges_into_the_promoted_sibling_not_an_unrelated_first_pane() {
        let mut layout = LayoutManager::new(PaneId(1));
        layout.open_tab_in_pane(PaneId(1), TabId(1)).unwrap();
        layout.split_pane(SplitAxis::Horizontal, SplitId(1), PaneId(2)).unwrap();
        layout.open_tab_in_pane(PaneId(2), TabId(2)).unwrap();
        layout.focus_pane(PaneId(2)).unwrap();
        layout.split_pane(SplitAxis::Vertical, SplitId(2), PaneId(3)).unwrap();
        layout.open_tab_in_pane(PaneId(3), TabId(3)).unwrap();

        assert_eq!(layout.root().tabs(PaneId(2)), Some([TabId(2)].as_slice()));
        assert_eq!(layout.unsplit_pane_merge(PaneId(3)).unwrap(), Some(PaneId(2)));
        assert_eq!(layout.root().tabs(PaneId(1)), Some([TabId(1)].as_slice()));
        assert_eq!(layout.root().tabs(PaneId(2)), Some([TabId(2), TabId(3)].as_slice()));
        assert_eq!(layout.root().active_tab(PaneId(2)), Some(TabId(3)));
    }

    #[test]
    fn split_ids_are_unique_and_new_edge_split_validates_boundaries() {
        let mut layout = LayoutManager::new(PaneId(1));
        layout.open_tab(TabId(1)).unwrap();
        layout.split_pane(SplitAxis::Horizontal, SplitId(4), PaneId(2)).unwrap();
        assert_eq!(
            layout.split_pane(SplitAxis::Vertical, SplitId(4), PaneId(3)),
            Err(LayoutError::DuplicateSplit(SplitId(4)))
        );
        assert_eq!(layout.root().leaf_count(), 2);

        layout
            .split_new_tab_to_edge(TabId(2), PaneId(2), DropEdge::Left, SplitId(5), PaneId(3))
            .unwrap();
        assert_eq!(layout.root().tabs(PaneId(3)), Some([TabId(2)].as_slice()));
        assert_eq!(layout.root().leaf_count(), 3);
        let before = layout.root().clone();
        assert_eq!(
            layout.split_existing_tab_to_edge(TabId(2), PaneId(1), DropEdge::Right, SplitId(5), PaneId(4)),
            Err(LayoutError::DuplicateSplit(SplitId(5)))
        );
        assert_eq!(
            layout.split_new_tab_to_edge(TabId(4), PaneId(1), DropEdge::Right, SplitId(7), PaneId(3)),
            Err(LayoutError::DuplicatePane(PaneId(3)))
        );
        assert_eq!(
            layout.split_new_tab_to_edge(TabId(2), PaneId(1), DropEdge::Right, SplitId(6), PaneId(4)),
            Err(LayoutError::DuplicateTab(TabId(2)))
        );
        assert_eq!(
            layout.split_new_tab_to_edge(TabId(4), PaneId(99), DropEdge::Right, SplitId(7), PaneId(4)),
            Err(LayoutError::PaneNotFound(PaneId(99)))
        );
        assert_eq!(
            layout.split_new_tab_to_edge(TabId(4), PaneId(1), DropEdge::Right, SplitId(5), PaneId(4)),
            Err(LayoutError::DuplicateSplit(SplitId(5)))
        );
        assert_eq!(layout.root(), &before);
        assert_eq!(layout.focused_pane(), PaneId(3));
    }

    #[test]
    fn new_tab_edges_preserve_both_tabs_and_focus_the_new_pane() {
        for (edge, expected_axis, first_id) in [
            (DropEdge::Left, SplitAxis::Horizontal, PaneId(2)),
            (DropEdge::Right, SplitAxis::Horizontal, PaneId(1)),
            (DropEdge::Top, SplitAxis::Vertical, PaneId(2)),
            (DropEdge::Bottom, SplitAxis::Vertical, PaneId(1)),
        ] {
            let mut layout = LayoutManager::new(PaneId(1));
            layout.open_tab(TabId(7)).unwrap();
            layout.split_new_tab_to_edge(TabId(8), PaneId(1), edge, SplitId(1), PaneId(2)).unwrap();
            assert!(matches!(layout.root(), PaneNode::Split { axis, first, .. }
                if *axis == expected_axis && first.pane_id() == Some(first_id)));
            assert_eq!(layout.focused_pane(), PaneId(2));
            assert_eq!(layout.root().active_tab(PaneId(1)), Some(TabId(7)));
            assert_eq!(layout.root().active_tab(PaneId(2)), Some(TabId(8)));
        }
    }

    #[test]
    fn unsplit_preserves_tab_order_and_active_tab_in_a_promoted_subtree() {
        let mut layout = LayoutManager::new(PaneId(1));
        layout.open_tab(TabId(1)).unwrap();
        layout.open_tab(TabId(2)).unwrap();
        layout.split_new_tab_to_edge(TabId(3), PaneId(1), DropEdge::Right, SplitId(1), PaneId(2)).unwrap();
        layout.split_new_tab_to_edge(TabId(4), PaneId(2), DropEdge::Top, SplitId(2), PaneId(3)).unwrap();
        layout.activate_tab(TabId(1)).unwrap();
        assert_eq!(layout.unsplit_pane_merge(PaneId(1)), Ok(Some(PaneId(3))));
        assert_eq!(layout.focused_pane(), PaneId(3));
        assert_eq!(layout.root().tabs(PaneId(3)), Some([TabId(4), TabId(1), TabId(2)].as_slice()));
        assert_eq!(layout.root().active_tab(PaneId(3)), Some(TabId(1)));
        assert_eq!(layout.root().tabs(PaneId(2)), Some([TabId(3)].as_slice()));
        assert!(!layout.root().contains_split(SplitId(1)));
        assert!(layout.root().contains_split(SplitId(2)));
        assert_eq!(layout.unsplit_pane_merge(PaneId(1)), Err(LayoutError::PaneNotFound(PaneId(1))));
        layout.unsplit_pane_merge(PaneId(2)).unwrap();
        assert_eq!(layout.unsplit_pane_merge(PaneId(3)), Ok(None));
        assert_eq!(layout.root().tabs(PaneId(3)).unwrap().len(), 4);
    }
}
