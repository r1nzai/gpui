// Modified from Zed's GPUI by r1nzai: see CHANGES.md.
use std::{cell::Cell, fmt::Debug, rc::Rc};

use gpui_util::collections::FxHashMap;

use crate::{FocusHandle, FocusId};

/// Represents a collection of focus handles using the tab-index APIs.
///
/// Every focusable element is inserted on every frame, while the tab order is only needed
/// when the user moves focus with tab. So insertion just appends the node, and the nodes
/// are sorted in place the first time the order is needed after an insertion.
#[derive(Debug, Default)]
pub(super) struct TabStopMap {
    current_path: TabStopPath,
    insertion_history: Vec<TabStopOperation>,
    /// Index into `nodes` of each focus handle's most recent insertion.
    by_id: FxHashMap<FocusId, usize>,
    nodes: Vec<TabStopNode>,
    sorted: bool,
    /// Where the open roving groups start in the insertion history, innermost last.
    roving_starts: Vec<usize>,
}

#[derive(Debug, Clone)]
pub(super) enum TabStopOperation {
    Insert(FocusHandle),
    Group(TabIndex),
    GroupEnd,
    /// What's inserted until the matching [`Self::RovingEnd`] is one tab stop.
    Roving,
    RovingEnd(RovingGroup),
}

/// A group that Tab enters once, where it was last: see
/// [`Window::with_roving_group`](crate::Window::with_roving_group). Keep it between frames.
#[derive(Clone, Debug, Default)]
pub struct RovingGroup {
    stop: Rc<Cell<Option<FocusId>>>,
}

/// Where the focus goes in a roving group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RovingStep {
    /// The one after, round to the first.
    Next,
    /// The one before, round to the last.
    Previous,
    /// The first.
    First,
    /// The last.
    Last,
}

impl TabStopOperation {
    fn focus_handle(&self) -> Option<&FocusHandle> {
        match self {
            TabStopOperation::Insert(focus_handle) => Some(focus_handle),
            TabStopOperation::Group(_)
            | TabStopOperation::GroupEnd
            | TabStopOperation::Roving
            | TabStopOperation::RovingEnd(_) => None,
        }
    }
}

type TabIndex = isize;

#[derive(Debug, Default, PartialEq, Eq, Clone, Ord, PartialOrd)]
struct TabStopPath(smallvec::SmallVec<[TabIndex; 6]>);

#[derive(Clone, Debug, Default)]
struct TabStopNode {
    /// Path to access the node in the tree
    /// The final node in the list is a leaf node corresponding to an actual focus handle,
    /// all other nodes are group nodes
    path: TabStopPath,
    /// index into the backing array of nodes. Corresponds to insertion order
    node_insertion_index: usize,

    /// Whether this node is a tab stop
    tab_stop: bool,

    /// The roving group it's in, by where that starts in the insertion history.
    roving: Option<usize>,
}

impl Ord for TabStopNode {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        let Self {
            path,
            node_insertion_index,
            tab_stop: _,
            roving: _,
        } = self;
        path.cmp(&other.path)
            .then(node_insertion_index.cmp(&other.node_insertion_index))
    }
}

impl PartialEq for TabStopNode {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for TabStopNode {}

impl PartialOrd for TabStopNode {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(&other))
    }
}

impl TabStopMap {
    pub(super) fn insert(&mut self, focus_handle: FocusHandle) {
        let mut path = self.current_path.clone();
        path.0.push(focus_handle.tab_index);
        self.by_id.insert(focus_handle.id, self.nodes.len());
        self.sorted = false;
        self.nodes.push(TabStopNode {
            node_insertion_index: self.insertion_history.len(),
            tab_stop: focus_handle.tab_stop,
            roving: None,
            path,
        });
        self.insertion_history
            .push(TabStopOperation::Insert(focus_handle));
    }

    pub(super) fn begin_group(&mut self, tab_index: isize) {
        self.insertion_history
            .push(TabStopOperation::Group(tab_index));
        self.current_path.0.push(tab_index);
    }

    pub(super) fn end_group(&mut self) {
        self.insertion_history.push(TabStopOperation::GroupEnd);
        self.current_path.0.pop();
    }

    pub(super) fn clear(&mut self) {
        self.current_path.0.clear();
        self.insertion_history.clear();
        self.by_id.clear();
        self.nodes.clear();
        self.sorted = false;
        self.roving_starts.clear();
    }

    pub(super) fn next(&mut self, focused_id: Option<&FocusId>) -> Option<FocusHandle> {
        self.ensure_sorted();
        let start = focused_id
            .and_then(|id| self.by_id.get(id))
            .map_or(0, |position| position + 1);
        let node = self.nodes[start..]
            .iter()
            .chain(&self.nodes[..start])
            .find(|node| node.tab_stop)?;
        self.focus_handle_for_order(node)
    }

    pub(super) fn prev(&mut self, focused_id: Option<&FocusId>) -> Option<FocusHandle> {
        self.ensure_sorted();
        let end = focused_id
            .and_then(|id| self.by_id.get(id).copied())
            .unwrap_or(self.nodes.len());
        let node = self.nodes[..end]
            .iter()
            .rev()
            .chain(self.nodes[end..].iter().rev())
            .find(|node| node.tab_stop)?;
        self.focus_handle_for_order(node)
    }

    pub(super) fn begin_roving(&mut self) {
        self.roving_starts.push(self.insertion_history.len());
        self.insertion_history.push(TabStopOperation::Roving);
    }

    /// Leaves one tab stop among those inserted since the group began: the focused one, else the
    /// group's last, else the first.
    pub(super) fn end_roving(&mut self, group: &RovingGroup, focus: Option<FocusId>) {
        self.insertion_history
            .push(TabStopOperation::RovingEnd(group.clone()));
        let Some(start) = self.roving_starts.pop() else {
            return;
        };
        let first = self
            .nodes
            .partition_point(|node| node.node_insertion_index < start);
        let history = &self.insertion_history;
        let mut members: Vec<(&mut TabStopNode, FocusId)> = self.nodes[first..]
            .iter_mut()
            .filter(|node| node.tab_stop)
            .filter_map(|node| {
                let id = history[node.node_insertion_index].focus_handle()?.id;
                Some((node, id))
            })
            .collect();
        let stop = [focus, group.stop.get()]
            .into_iter()
            .flatten()
            .find(|id| members.iter().any(|(_, member)| member == id))
            .or(members.first().map(|(_, id)| *id));
        for (node, id) in &mut members {
            node.roving = Some(start);
            node.tab_stop = Some(*id) == stop;
        }
        group.stop.set(stop);
    }

    /// Where `step` goes from `focused` in its roving group.
    pub(super) fn rove(&mut self, focused: &FocusId, step: RovingStep) -> Option<FocusHandle> {
        self.ensure_sorted();
        let at = *self.by_id.get(focused)?;
        let group = self.nodes.get(at)?.roving?;
        let members: Vec<usize> = (0..self.nodes.len())
            .filter(|&i| self.nodes[i].roving == Some(group))
            .collect();
        let i = members.iter().position(|&i| i == at)?;
        let to = match step {
            RovingStep::Next => (i + 1) % members.len(),
            RovingStep::Previous => (i + members.len() - 1) % members.len(),
            RovingStep::First => 0,
            RovingStep::Last => members.len() - 1,
        };
        self.focus_handle_for_order(&self.nodes[members[to]])
    }

    fn ensure_sorted(&mut self) {
        if self.sorted {
            return;
        }
        // Nodes never compare equal, since their insertion indices differ, so an unstable
        // sort gives the same order as a stable one without allocating a scratch buffer.
        self.nodes.sort_unstable();
        self.by_id.clear();
        for (position, node) in self.nodes.iter().enumerate() {
            let Some(focus_handle) = self
                .insertion_history
                .get(node.node_insertion_index)
                .and_then(TabStopOperation::focus_handle)
            else {
                continue;
            };
            let latest = self.by_id.entry(focus_handle.id).or_insert(position);
            if self.nodes[*latest].node_insertion_index < node.node_insertion_index {
                *latest = position;
            }
        }
        self.sorted = true;
    }

    pub(super) fn apply(&mut self, op: &TabStopOperation, focus: Option<FocusId>) {
        match op {
            TabStopOperation::Insert(focus_handle) => self.insert(focus_handle.clone()),
            TabStopOperation::Group(tab_index) => self.begin_group(*tab_index),
            TabStopOperation::GroupEnd => self.end_group(),
            TabStopOperation::Roving => self.begin_roving(),
            TabStopOperation::RovingEnd(group) => self.end_roving(group, focus),
        }
    }

    pub(super) fn tab_stop_count(&self) -> usize {
        self.by_id
            .values()
            .filter(|index| self.nodes.get(**index).is_some_and(|node| node.tab_stop))
            .count()
    }

    fn focus_handle_for_order(&self, order: &TabStopNode) -> Option<FocusHandle> {
        let handle = self.insertion_history[order.node_insertion_index].focus_handle();
        debug_assert!(
            handle.is_some(),
            "The order node did not correspond to an element, this is a GPUI bug"
        );
        handle.cloned()
    }

    #[cfg(test)]
    pub(super) fn snapshot(
        &self,
        focus_index: impl Fn(FocusId) -> Option<usize>,
    ) -> Vec<TabStopSnapshot> {
        self.insertion_history
            .iter()
            .map(|op| match op {
                TabStopOperation::Insert(handle) => TabStopSnapshot::Insert(
                    focus_index(handle.id),
                    handle.tab_index,
                    handle.tab_stop,
                ),
                TabStopOperation::Group(index) => TabStopSnapshot::Group(*index),
                TabStopOperation::GroupEnd => TabStopSnapshot::End,
                TabStopOperation::Roving => TabStopSnapshot::Roving,
                TabStopOperation::RovingEnd(group) => {
                    TabStopSnapshot::RovingEnd(group.stop.get().and_then(&focus_index))
                }
            })
            .collect()
    }
}

#[cfg(test)]
#[derive(Debug, PartialEq)]
pub(crate) enum TabStopSnapshot {
    Group(isize),
    End,
    Insert(Option<usize>, isize, bool),
    Roving,
    RovingEnd(Option<usize>),
}

#[cfg(test)]
mod tests {
    use itertools::Itertools as _;

    use super::TabStopMap;
    use crate::{FocusHandle, FocusId, focus::FocusRegistry};

    #[test]
    fn test_tab_handles() {
        let focus_map = FocusRegistry::default();
        let mut tab_index_map = TabStopMap::default();

        let focus_handles = [
            focus_map.allocate().tab_stop(true).tab_index(0),
            focus_map.allocate().tab_stop(true).tab_index(1),
            focus_map.allocate().tab_stop(true).tab_index(1),
            focus_map.allocate(),
            focus_map.allocate().tab_index(2),
            focus_map.allocate().tab_stop(true).tab_index(0),
            focus_map.allocate().tab_stop(true).tab_index(2),
        ];

        for handle in focus_handles.iter() {
            tab_index_map.insert(handle.clone());
        }
        let expected = [
            focus_handles[0].clone(),
            focus_handles[5].clone(),
            focus_handles[1].clone(),
            focus_handles[2].clone(),
            focus_handles[6].clone(),
        ];

        let mut prev = None;
        let mut found = vec![];
        for _ in 0..expected.len() {
            let handle = tab_index_map.next(prev.as_ref()).unwrap();
            prev = Some(handle.id);
            found.push(handle.id);
        }

        assert_eq!(
            found,
            expected.iter().map(|handle| handle.id).collect::<Vec<_>>()
        );

        // Select first tab index if no handle is currently focused.
        assert_eq!(tab_index_map.next(None), Some(expected[0].clone()));
        // Select last tab index if no handle is currently focused.
        assert_eq!(tab_index_map.prev(None), expected.last().cloned(),);

        assert_eq!(
            tab_index_map.next(Some(&expected[0].id)),
            Some(expected[1].clone())
        );
        assert_eq!(
            tab_index_map.next(Some(&expected[1].id)),
            Some(expected[2].clone())
        );
        assert_eq!(
            tab_index_map.next(Some(&expected[2].id)),
            Some(expected[3].clone())
        );
        assert_eq!(
            tab_index_map.next(Some(&expected[3].id)),
            Some(expected[4].clone())
        );
        assert_eq!(
            tab_index_map.next(Some(&expected[4].id)),
            Some(expected[0].clone())
        );

        // prev
        assert_eq!(tab_index_map.prev(None), Some(expected[4].clone()));
        assert_eq!(
            tab_index_map.prev(Some(&expected[0].id)),
            Some(expected[4].clone())
        );
        assert_eq!(
            tab_index_map.prev(Some(&expected[1].id)),
            Some(expected[0].clone())
        );
        assert_eq!(
            tab_index_map.prev(Some(&expected[2].id)),
            Some(expected[1].clone())
        );
        assert_eq!(
            tab_index_map.prev(Some(&expected[3].id)),
            Some(expected[2].clone())
        );
        assert_eq!(
            tab_index_map.prev(Some(&expected[4].id)),
            Some(expected[3].clone())
        );
    }

    #[test]
    fn test_tab_non_stop_filtering() {
        let focus_map = FocusRegistry::default();
        let mut tab_index_map = TabStopMap::default();

        // Check that we can query next from a non-stop tab
        let tab_non_stop_1 = focus_map.allocate().tab_stop(false).tab_index(1);
        let tab_stop_2 = focus_map.allocate().tab_stop(true).tab_index(2);
        tab_index_map.insert(tab_non_stop_1.clone());
        tab_index_map.insert(tab_stop_2.clone());
        let result = tab_index_map.next(Some(&tab_non_stop_1.id)).unwrap();
        assert_eq!(result.id, tab_stop_2.id);

        // Check that we skip over non-stop tabs
        let tab_stop_0 = focus_map.allocate().tab_stop(true).tab_index(0);
        let tab_non_stop_0 = focus_map.allocate().tab_stop(false).tab_index(0);
        tab_index_map.insert(tab_stop_0.clone());
        tab_index_map.insert(tab_non_stop_0);
        let result = tab_index_map.next(Some(&tab_stop_0.id)).unwrap();
        assert_eq!(result.id, tab_stop_2.id);
    }

    #[test]
    fn a_roving_group_is_one_tab_stop() {
        use super::{RovingGroup, RovingStep};
        let focus_map = FocusRegistry::default();
        let handles: Vec<_> = (0..5)
            .map(|_| focus_map.allocate().tab_stop(true))
            .collect();
        let id = |i: usize| handles[i].id;
        let group = RovingGroup::default();
        let mut map = TabStopMap::default();
        let mut draw = |focus: usize| {
            map.clear();
            map.insert(handles[0].clone());
            map.begin_roving();
            handles[1..4].iter().for_each(|h| map.insert(h.clone()));
            map.end_roving(&group, Some(id(focus)));
            map.insert(handles[4].clone());
        };
        draw(0);
        assert_eq!(group.stop.get(), Some(id(1)));
        draw(2);
        // Tab comes back to where the focus was last.
        draw(4);
        assert_eq!(group.stop.get(), Some(id(2)));

        let mut replayed = TabStopMap::default();
        for operation in &map.insertion_history {
            replayed.apply(operation, None);
        }
        for map in [&mut map, &mut replayed] {
            assert_eq!(map.next(Some(&id(0))).unwrap().id, id(2));
            assert_eq!(map.next(Some(&id(2))).unwrap().id, id(4));
            assert_eq!(map.prev(Some(&id(4))).unwrap().id, id(2));
            let mut rove = |from, step| map.rove(&id(from), step).map(|h| h.id);
            assert_eq!(rove(2, RovingStep::Next), Some(id(3)));
            assert_eq!(rove(3, RovingStep::Next), Some(id(1)));
            assert_eq!(rove(1, RovingStep::Previous), Some(id(3)));
            assert_eq!(rove(3, RovingStep::First), Some(id(1)));
            assert_eq!(rove(1, RovingStep::Last), Some(id(3)));
            assert_eq!(rove(0, RovingStep::Next), None);
        }
    }

    #[must_use]
    struct TabStopMapTest {
        tab_map: TabStopMap,
        focus_map: FocusRegistry,
        expected: Vec<(usize, FocusId)>,
    }

    impl TabStopMapTest {
        #[must_use]
        fn new() -> Self {
            Self {
                tab_map: TabStopMap::default(),
                focus_map: FocusRegistry::default(),
                expected: Vec::default(),
            }
        }

        #[must_use]
        fn tab_non_stop(mut self, index: isize) -> Self {
            let handle = self.focus_map.allocate().tab_stop(false).tab_index(index);
            self.tab_map.insert(handle);
            self
        }

        #[must_use]
        fn tab_stop(mut self, index: isize, expected: usize) -> Self {
            let handle = self.focus_map.allocate().tab_stop(true).tab_index(index);
            self.expected.push((expected, handle.id));
            self.tab_map.insert(handle);
            self.expected.sort_by_key(|(expected, _)| *expected);
            self
        }

        #[must_use]
        fn tab_group(mut self, tab_index: isize, children: impl FnOnce(Self) -> Self) -> Self {
            self.tab_map.begin_group(tab_index);
            self = children(self);
            self.tab_map.end_group();
            self
        }

        fn traverse_tab_map(
            &mut self,
            traverse: impl Fn(&mut TabStopMap, Option<&FocusId>) -> Option<FocusHandle>,
        ) -> Vec<FocusId> {
            let mut last_focus_id = None;
            let mut found = vec![];
            for _ in 0..self.expected.len() {
                let handle = traverse(&mut self.tab_map, last_focus_id.as_ref()).unwrap();
                last_focus_id = Some(handle.id);
                found.push(handle.id);
            }
            found
        }

        fn assert(mut self) {
            let mut expected = self.expected.iter().map(|(_, id)| *id).collect_vec();

            // Check next order
            let forward_found = self.traverse_tab_map(|tab_map, prev| tab_map.next(prev));
            assert_eq!(forward_found, expected);

            // Test overflow. Last to first
            assert_eq!(
                self.tab_map
                    .next(forward_found.last())
                    .map(|handle| handle.id),
                expected.first().cloned()
            );

            // Check previous order
            let reversed_found = self.traverse_tab_map(|tab_map, prev| tab_map.prev(prev));
            expected.reverse();
            assert_eq!(reversed_found, expected);

            // Test overflow. First to last
            assert_eq!(
                self.tab_map
                    .prev(reversed_found.last())
                    .map(|handle| handle.id),
                expected.first().cloned(),
            );
        }
    }

    #[test]
    fn test_node_equality_agrees_with_ordering() {
        let tab_stop = super::TabStopNode {
            path: super::TabStopPath(smallvec::smallvec![0]),
            node_insertion_index: 0,
            tab_stop: true,
            roving: None,
        };
        let non_tab_stop = super::TabStopNode {
            tab_stop: false,
            ..tab_stop.clone()
        };

        assert_eq!(tab_stop.cmp(&non_tab_stop), std::cmp::Ordering::Equal);
        assert_eq!(tab_stop, non_tab_stop);
    }

    #[test]
    fn test_insert_after_sorting() {
        let focus_map = FocusRegistry::default();
        let mut tab_index_map = TabStopMap::default();
        let second = focus_map.allocate().tab_stop(true).tab_index(1);
        let first = focus_map.allocate().tab_stop(true).tab_index(0);

        tab_index_map.insert(second.clone());
        assert_eq!(tab_index_map.next(None), Some(second.clone()));

        tab_index_map.insert(first.clone());
        assert_eq!(tab_index_map.next(None), Some(first.clone()));
        assert_eq!(tab_index_map.next(Some(&first.id)), Some(second.clone()));
        assert_eq!(tab_index_map.prev(Some(&first.id)), Some(second));
    }

    #[test]
    fn test_with_disabled_tab_stop() {
        TabStopMapTest::new()
            .tab_stop(0, 0)
            .tab_non_stop(1)
            .tab_stop(2, 1)
            .tab_stop(3, 2)
            .assert();
    }

    #[test]
    fn test_with_multiple_disabled_tab_stops() {
        TabStopMapTest::new()
            .tab_non_stop(0)
            .tab_stop(1, 0)
            .tab_non_stop(3)
            .tab_stop(3, 1)
            .tab_non_stop(4)
            .assert();
    }

    #[test]
    fn test_tab_group_functionality() {
        TabStopMapTest::new()
            .tab_stop(0, 0)
            .tab_stop(0, 1)
            .tab_group(2, |t| t.tab_stop(0, 2).tab_stop(1, 3))
            .tab_stop(3, 4)
            .tab_stop(4, 5)
            .assert()
    }

    #[test]
    fn test_sibling_groups() {
        TabStopMapTest::new()
            .tab_stop(0, 0)
            .tab_stop(1, 1)
            .tab_group(2, |test| test.tab_stop(0, 2).tab_stop(1, 3))
            .tab_stop(3, 4)
            .tab_stop(4, 5)
            .tab_group(6, |test| test.tab_stop(0, 6).tab_stop(1, 7))
            .tab_stop(7, 8)
            .tab_stop(8, 9)
            .assert();
    }

    #[test]
    fn test_nested_group() {
        TabStopMapTest::new()
            .tab_stop(0, 0)
            .tab_stop(1, 1)
            .tab_group(2, |t| {
                t.tab_group(0, |t| t.tab_stop(0, 2).tab_stop(1, 3))
                    .tab_stop(1, 4)
            })
            .tab_stop(3, 5)
            .tab_stop(4, 6)
            .assert();
    }

    #[test]
    fn test_sibling_nested_groups() {
        TabStopMapTest::new()
            .tab_stop(0, 0)
            .tab_stop(1, 1)
            .tab_group(2, |builder| {
                builder
                    .tab_stop(0, 2)
                    .tab_stop(2, 5)
                    .tab_group(1, |builder| builder.tab_stop(0, 3).tab_stop(1, 4))
                    .tab_group(3, |builder| builder.tab_stop(0, 6).tab_stop(1, 7))
            })
            .tab_stop(3, 8)
            .tab_stop(4, 9)
            .assert();
    }

    #[test]
    fn test_sibling_nested_groups_out_of_order() {
        TabStopMapTest::new()
            .tab_stop(9, 9)
            .tab_stop(8, 8)
            .tab_group(7, |builder| {
                builder
                    .tab_stop(0, 2)
                    .tab_stop(2, 5)
                    .tab_group(3, |builder| builder.tab_stop(1, 7).tab_stop(0, 6))
                    .tab_group(1, |builder| builder.tab_stop(0, 3).tab_stop(1, 4))
            })
            .tab_stop(3, 0)
            .tab_stop(4, 1)
            .assert();
    }
}
