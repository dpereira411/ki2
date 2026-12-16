//! KiCad's schematic screen index ordering support.
//!
//! `EE_RTREE` uses the KiCad RTree implementation with three dimensions
//! `(item type, x, y)`, eight maximum branches per node, and four minimum
//! branches. Its iterator is depth-first in branch order. The order is an
//! implementation detail, but KiCad's netlist exporter currently preserves it
//! when collecting duplicate symbol units.

use crate::model::{
    FillType, LabelKind, LibDrawItem, MirrorAxis, Property, SchItem, Screen, ShapeKind, Symbol,
};

const MAX_BRANCHES: usize = 8;
const MIN_BRANCHES: usize = 4;
const IU_PER_MM: f64 = 10_000.0;
// First two coordinate characters from KiCad's `newstroke_font` entries for
// printable ASCII U+0020..U+007E, converted to glyph advance units.
const STROKE_GLYPH_WIDTHS: [u8; 95] = [
    16, 10, 16, 21, 20, 24, 26, 10, 14, 14, 16, 26, 10, 26, 10, 22, 20, 20, 20, 20, 20, 20, 20, 20,
    20, 20, 10, 10, 26, 26, 26, 18, 27, 18, 21, 21, 21, 19, 18, 21, 22, 10, 16, 21, 17, 24, 22, 22,
    21, 22, 21, 20, 16, 22, 18, 24, 20, 18, 20, 14, 14, 14, 12, 16, 8, 19, 19, 18, 19, 18, 12, 19,
    19, 10, 10, 17, 11, 28, 19, 19, 19, 19, 13, 17, 12, 19, 16, 22, 17, 16, 17, 14, 20, 14, 15,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Rect {
    pub min: [i32; 3],
    pub max: [i32; 3],
}

impl Rect {
    fn combine(self, other: Self) -> Self {
        Self {
            min: std::array::from_fn(|axis| self.min[axis].min(other.min[axis])),
            max: std::array::from_fn(|axis| self.max[axis].max(other.max[axis])),
        }
    }

    fn spherical_volume(self) -> f64 {
        let radius_squared = (0..3)
            .map(|axis| {
                let half_extent = (f64::from(self.max[axis]) - f64::from(self.min[axis])) * 0.5;
                half_extent * half_extent
            })
            .sum::<f64>();
        // KiCad stores the 3D unit-sphere volume in a `float` lookup table and
        // promotes that rounded value to double for the volume calculation.
        let radius = radius_squared.sqrt();
        radius * radius * radius * f64::from(4.188790_f32)
    }

    fn overlaps(self, other: Self) -> bool {
        (0..3).all(|axis| self.min[axis] <= other.max[axis] && other.min[axis] <= self.max[axis])
    }
}

#[derive(Clone, Copy, Debug)]
enum Child {
    Node(usize),
    Data(usize),
}

#[derive(Clone, Copy, Debug)]
struct Branch {
    rect: Rect,
    child: Child,
}

#[derive(Clone, Debug)]
struct Node {
    level: usize,
    branches: Vec<Branch>,
}

/// A focused port of KiCad's insertion, removal, split, and iterator behavior.
/// The caller supplies KiCad-coordinate rectangles and stable item indices.
#[derive(Clone, Debug)]
pub(crate) struct ScreenRTree {
    nodes: Vec<Node>,
    root: usize,
}

impl Default for ScreenRTree {
    fn default() -> Self {
        Self {
            nodes: vec![Node {
                level: 0,
                branches: Vec::new(),
            }],
            root: 0,
        }
    }
}

impl ScreenRTree {
    pub(crate) fn insert(&mut self, rect: Rect, data: usize) {
        if let Some(new_node) = self.insert_at(
            self.root,
            Branch {
                rect,
                child: Child::Data(data),
            },
            0,
        ) {
            let old_root = self.root;
            let root = self.new_node(self.nodes[old_root].level + 1);
            let old_cover = self.cover(old_root);
            let new_cover = self.cover(new_node);
            self.nodes[root].branches.push(Branch {
                rect: old_cover,
                child: Child::Node(old_root),
            });
            self.nodes[root].branches.push(Branch {
                rect: new_cover,
                child: Child::Node(new_node),
            });
            self.root = root;
        }
    }

    /// Remove an item by its indexed rectangle and data identity. Returns false
    /// when KiCad's type-and-bounds search cannot find that item.
    pub(crate) fn remove(&mut self, rect: Rect, data: usize) -> bool {
        let mut orphaned = Vec::new();
        if !self.remove_from(self.root, rect, data, &mut orphaned) {
            return false;
        }

        // KiCad prepends each underfilled node to its reinsertion list, so
        // ancestor nodes are reinserted before descendant nodes. Preserve each
        // node's branch order while replaying that list.
        for (level, branches) in orphaned {
            for branch in branches {
                if let Some(new_node) = self.insert_at(self.root, branch, level) {
                    let old_root = self.root;
                    let root = self.new_node(self.nodes[old_root].level + 1);
                    let old_cover = self.cover(old_root);
                    let new_cover = self.cover(new_node);
                    self.nodes[root].branches.push(Branch {
                        rect: old_cover,
                        child: Child::Node(old_root),
                    });
                    self.nodes[root].branches.push(Branch {
                        rect: new_cover,
                        child: Child::Node(new_node),
                    });
                    self.root = root;
                }
            }
        }

        if self.nodes[self.root].level > 0 && self.nodes[self.root].branches.len() == 1 {
            let Child::Node(child) = self.nodes[self.root].branches[0].child else {
                unreachable!("an internal root points to child nodes")
            };
            self.root = child;
        }
        true
    }

    pub(crate) fn iter(&self) -> Vec<usize> {
        let mut items = Vec::new();
        self.walk(self.root, &mut items);
        items
    }

    pub(crate) fn overlapping(&self, rect: Rect) -> Vec<usize> {
        let mut items = Vec::new();
        self.collect_overlapping(self.root, rect, &mut items);
        items
    }

    // upstream: RTree::Iterator (begin + FindNextData stack traversal)
    // parity_status: partial
    // local_kind: upstream-native
    // divergence: empty-leaf descent is guarded where upstream dereferences
    // branch[0] unchecked (undefined behavior there)
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn overlapping_upstream(&self, rect: Rect) -> Vec<usize> {
        let mut items = Vec::new();
        if self.nodes[self.root].branches.is_empty() {
            return items;
        }
        let is_leaf = |node: usize| self.nodes[node].level == 0;
        let overlaps = |node: usize, index: usize| {
            rect.overlaps(self.nodes[node].branches[index].rect)
        };
        // Stack of (node, branch index); top of stack is the current element.
        let mut stack: Vec<(usize, usize)> = vec![(self.root, 0)];
        if !(is_leaf(self.root) && overlaps(self.root, 0)) {
            self.find_next_data(rect, &mut stack);
        }
        while let Some(&(node, branch_index)) = stack.last() {
            if let Child::Data(data) = self.nodes[node].branches[branch_index].child {
                items.push(data);
            }
            self.find_next_data(rect, &mut stack);
        }
        items
    }

    fn find_next_data(&self, rect: Rect, stack: &mut Vec<(usize, usize)>) {
        while let Some((node, branch_index)) = stack.pop() {
            let next_branch = branch_index + 1;
            if self.nodes[node].level == 0 {
                if let Some(index) = (next_branch..self.nodes[node].branches.len())
                    .find(|&index| rect.overlaps(self.nodes[node].branches[index].rect))
                {
                    stack.push((node, index));
                    return;
                }
            } else {
                if let Some(index) = (next_branch..self.nodes[node].branches.len())
                    .find(|&index| rect.overlaps(self.nodes[node].branches[index].rect))
                {
                    stack.push((node, index));
                }
                let Child::Node(next_level) = self.nodes[node].branches[branch_index].child
                else {
                    continue;
                };
                stack.push((next_level, 0));
                if self.nodes[next_level].level == 0
                    && !self.nodes[next_level].branches.is_empty()
                    && rect.overlaps(self.nodes[next_level].branches[0].rect)
                {
                    return;
                }
            }
        }
    }

    fn collect_overlapping(&self, node: usize, rect: Rect, items: &mut Vec<usize>) {
        for branch in &self.nodes[node].branches {
            if !branch.rect.overlaps(rect) {
                continue;
            }

            match branch.child {
                Child::Data(data) => items.push(data),
                Child::Node(child) => self.collect_overlapping(child, rect, items),
            }
        }
    }

    fn walk(&self, node: usize, items: &mut Vec<usize>) {
        for branch in &self.nodes[node].branches {
            match branch.child {
                Child::Data(data) => items.push(data),
                Child::Node(child) => self.walk(child, items),
            }
        }
    }

    fn new_node(&mut self, level: usize) -> usize {
        let index = self.nodes.len();
        self.nodes.push(Node {
            level,
            branches: Vec::with_capacity(MAX_BRANCHES),
        });
        index
    }

    fn cover(&self, node: usize) -> Rect {
        let mut branches = self.nodes[node].branches.iter();
        let Some(first) = branches.next() else {
            return Rect {
                min: [0; 3],
                max: [0; 3],
            };
        };
        branches.fold(first.rect, |rect, branch| rect.combine(branch.rect))
    }

    /// Returns the sibling node when the selected node split.
    fn insert_at(&mut self, node: usize, branch: Branch, target_level: usize) -> Option<usize> {
        if self.nodes[node].level > target_level {
            let selected = self.pick_branch(node, branch.rect);
            let Child::Node(child) = self.nodes[node].branches[selected].child else {
                return None;
            };
            if let Some(sibling) = self.insert_at(child, branch, target_level) {
                let old_cover = self.cover(child);
                self.nodes[node].branches[selected].rect = old_cover;
                let sibling_cover = self.cover(sibling);
                self.add_branch(
                    node,
                    Branch {
                        rect: sibling_cover,
                        child: Child::Node(sibling),
                    },
                )
            } else {
                self.nodes[node].branches[selected].rect = self.nodes[node].branches[selected]
                    .rect
                    .combine(branch.rect);
                None
            }
        } else if self.nodes[node].level == target_level {
            self.add_branch(node, branch)
        } else {
            None
        }
    }

    fn pick_branch(&self, node: usize, rect: Rect) -> usize {
        let mut best_index = 0;
        let mut best_growth = f64::INFINITY;
        let mut best_area = f64::INFINITY;
        for (index, branch) in self.nodes[node].branches.iter().enumerate() {
            let area = branch.rect.spherical_volume();
            let growth = branch.rect.combine(rect).spherical_volume() - area;
            if growth < best_growth || (growth == best_growth && area < best_area) {
                best_index = index;
                best_growth = growth;
                best_area = area;
            }
        }
        best_index
    }

    /// Adds a branch, returning the sibling created by a split.
    fn add_branch(&mut self, node: usize, branch: Branch) -> Option<usize> {
        if self.nodes[node].branches.len() < MAX_BRANCHES {
            self.nodes[node].branches.push(branch);
            None
        } else {
            Some(self.split_node(node, branch))
        }
    }

    fn split_node(&mut self, node: usize, extra: Branch) -> usize {
        let level = self.nodes[node].level;
        let mut branches = std::mem::take(&mut self.nodes[node].branches);
        branches.push(extra);

        let mut cover = branches[0].rect;
        for branch in &branches[1..] {
            cover = cover.combine(branch.rect);
        }
        let cover_area = cover.spherical_volume();
        let areas = branches
            .iter()
            .map(|branch| branch.rect.spherical_volume())
            .collect::<Vec<_>>();

        let mut seed0 = 0;
        let mut seed1 = 0;
        let mut worst = -cover_area - 1.0;
        for a in 0..branches.len() - 1 {
            for b in a + 1..branches.len() {
                let waste = branches[a]
                    .rect
                    .combine(branches[b].rect)
                    .spherical_volume()
                    - areas[a]
                    - areas[b];
                if waste >= worst {
                    worst = waste;
                    seed0 = a;
                    seed1 = b;
                }
            }
        }

        let mut groups = [Vec::new(), Vec::new()];
        let mut covers = [None, None];
        let mut taken = vec![false; branches.len()];
        let mut partition = vec![usize::MAX; branches.len()];
        let classify = |index: usize,
                        group: usize,
                        groups: &mut [Vec<Branch>; 2],
                        covers: &mut [Option<Rect>; 2],
                        taken: &mut [bool],
                        partition: &mut [usize]| {
            let rect = branches[index].rect;
            covers[group] = Some(covers[group].map_or(rect, |existing| existing.combine(rect)));
            groups[group].push(branches[index]);
            taken[index] = true;
            partition[index] = group;
        };
        classify(
            seed0,
            0,
            &mut groups,
            &mut covers,
            &mut taken,
            &mut partition,
        );
        classify(
            seed1,
            1,
            &mut groups,
            &mut covers,
            &mut taken,
            &mut partition,
        );

        while groups[0].len() + groups[1].len() < branches.len()
            && groups[0].len() < branches.len() - MIN_BRANCHES
            && groups[1].len() < branches.len() - MIN_BRANCHES
        {
            let mut chosen = None;
            let mut chosen_group = 0;
            let mut biggest_diff = -1.0;
            for index in 0..branches.len() {
                if taken[index] {
                    continue;
                }
                let rect = branches[index].rect;
                let growth0 = covers[0]
                    .expect("seeded group")
                    .combine(rect)
                    .spherical_volume()
                    - covers[0].expect("seeded group").spherical_volume();
                let growth1 = covers[1]
                    .expect("seeded group")
                    .combine(rect)
                    .spherical_volume()
                    - covers[1].expect("seeded group").spherical_volume();
                let (group, diff) = if growth1 - growth0 >= 0.0 {
                    (0, growth1 - growth0)
                } else {
                    (1, growth0 - growth1)
                };
                if diff > biggest_diff
                    || (diff == biggest_diff && groups[group].len() < groups[chosen_group].len())
                {
                    chosen = Some(index);
                    chosen_group = group;
                    biggest_diff = diff;
                }
            }
            classify(
                chosen.expect("at least one unassigned branch"),
                chosen_group,
                &mut groups,
                &mut covers,
                &mut taken,
                &mut partition,
            );
        }

        if groups[0].len() + groups[1].len() < branches.len() {
            let group = usize::from(groups[0].len() >= branches.len() - MIN_BRANCHES);
            for index in 0..branches.len() {
                if !taken[index] {
                    classify(
                        index,
                        group,
                        &mut groups,
                        &mut covers,
                        &mut taken,
                        &mut partition,
                    );
                }
            }
        }

        // KiCad's LoadNodes() iterates the original branch buffer and appends
        // each branch to its selected partition. Classification order only
        // determines membership; it does not determine the node's branch order.
        let mut ordered_groups = [Vec::new(), Vec::new()];
        for (index, branch) in branches.into_iter().enumerate() {
            ordered_groups[partition[index]].push(branch);
        }
        self.nodes[node].branches = std::mem::take(&mut ordered_groups[0]);
        let sibling = self.new_node(level);
        self.nodes[sibling].branches = std::mem::take(&mut ordered_groups[1]);
        sibling
    }

    fn remove_from(
        &mut self,
        node: usize,
        rect: Rect,
        data: usize,
        orphaned: &mut Vec<(usize, Vec<Branch>)>,
    ) -> bool {
        if self.nodes[node].level == 0 {
            let found = self.nodes[node].branches.iter().position(|branch| {
                branch.rect.overlaps(rect) && matches!(branch.child, Child::Data(id) if id == data)
            });
            if let Some(index) = found {
                self.nodes[node].branches.swap_remove(index);
                return true;
            }
            return false;
        }

        for index in 0..self.nodes[node].branches.len() {
            if !self.nodes[node].branches[index].rect.overlaps(rect) {
                continue;
            }
            let Child::Node(child) = self.nodes[node].branches[index].child else {
                continue;
            };
            if !self.remove_from(child, rect, data, orphaned) {
                continue;
            }

            if self.nodes[child].branches.len() < MIN_BRANCHES {
                let removed = self.nodes[node].branches.swap_remove(index);
                let Child::Node(orphan) = removed.child else {
                    unreachable!("internal branches point to nodes")
                };
                let level = self.nodes[orphan].level;
                orphaned.insert(0, (level, self.nodes[orphan].branches.clone()));
            } else {
                self.nodes[node].branches[index].rect = self.cover(child);
            }
            return true;
        }
        false
    }
}

/// A point-queryable screen index built from the same item rectangles used by
/// the parser's symbol-order projection.
#[derive(Debug)]
pub(crate) struct ScreenItemIndex {
    tree: ScreenRTree,
    cached_item_order: std::cell::RefCell<Option<std::rc::Rc<Vec<usize>>>>,
}

impl ScreenItemIndex {
    pub(crate) fn new(screen: &Screen) -> Self {
        Self {
            tree: build_screen_rtree(screen),
            cached_item_order: std::cell::RefCell::new(None),
        }
    }

    /// upstream: EE_RTREE::Overlapping( BOX2I ) / Overlapping( KICAD_T, BOX2I )
    /// parity_status: partial
    /// local_kind: upstream-native
    /// divergence: query/native max edges follow the local index-rect
    ///   convention (inclusive integer edges) rather than BOX2I GetRight
    /// local_only_reason: none
    /// replaced_by: none
    /// remove_when: none
    pub(crate) fn overlapping_bbox(
        &self,
        item_type: Option<i32>,
        min_x: i32,
        min_y: i32,
        max_x: i32,
        max_y: i32,
    ) -> Vec<usize> {
        let type_min = item_type.unwrap_or(i32::MIN);
        let type_max = item_type.unwrap_or(i32::MAX);
        self.tree.overlapping_upstream(Rect {
            min: [type_min, min_x, min_y],
            max: [type_max, max_x, max_y],
        })
    }

    /// Return items whose typed index rectangles overlap a point, in R-tree traversal order.
    pub(crate) fn overlapping_at(&self, item_type: i32, at: [f64; 2]) -> Vec<usize> {
        let x = ki_round(at[0] * IU_PER_MM);
        let y = ki_round(at[1] * IU_PER_MM);
        self.tree.overlapping(Rect {
            min: [item_type, x, y],
            max: [item_type, x, y],
        })
    }

    /// Return the full traversal order used by the schematic screen's indexed item collection.
    /// Memoized: the tree is immutable after construction, so the walk is
    /// computed once and shared.
    pub(crate) fn item_order(&self) -> std::rc::Rc<Vec<usize>> {
        if let Some(order) = self.cached_item_order.borrow().as_ref() {
            return order.clone();
        }
        let order = std::rc::Rc::new(self.tree.iter());
        *self.cached_item_order.borrow_mut() = Some(order.clone());
        order
    }

    /// Clone the index tree, insert additional items in the given order, and
    /// return upstream-iterator traversal order of the queried data indices.
    /// With no inserts the clone is skipped and the cached tree is queried
    /// directly (identical order).
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn traversal_with_inserts(
        &self,
        inserts: &[(Rect, usize)],
        query: Rect,
    ) -> Vec<usize> {
        if inserts.is_empty() {
            return self.tree.overlapping_upstream(query);
        }
        let mut tree = self.tree.clone();
        for (rect, data) in inserts {
            tree.insert(*rect, *data);
        }
        tree.overlapping_upstream(query)
    }

}

/// Return screen symbol indices in the projected order of KiCad's initial
/// screen index and the symbol remove/reinsert passes on the CLI load
/// path: end-of-parse and helper-loader `UpdateLocalLibSymbolLinks()`
/// (linked/file field values), then one applied-value pass per sheet-path
/// occurrence (`UpdateAllScreenReferences` + `SCH_SCREEN::Update`).
/// Verified against native EE_RTREE rectangles and insert sequences
/// captured under LLDB on complex_hierarchy_shared (whose shared screens
/// are churned once per occurrence), the 31-project kicadsexpr corpus,
/// and the video BOM `--sort-field Value` equivalence-class order.
pub(crate) fn symbol_iteration_order(screen: &Screen) -> Vec<usize> {
    build_screen_rtree(screen)
        .iter()
        .into_iter()
        .filter(|index| matches!(screen.items[*index], SchItem::Symbol(_)))
        .collect()
}

/// Full projected EE_RTREE traversal (all item types) after the CLI
/// load insert/remove/reinsert replay — the order
/// `CONNECTION_GRAPH::updateItemConnectivity()` walks screen items
/// upstream, and therefore the order items land in subgraphs.
pub(crate) fn screen_item_traversal_order(screen: &Screen) -> Vec<usize> {
    build_screen_rtree(screen).iter().into_iter().collect()
}

fn build_screen_rtree(screen: &Screen) -> ScreenRTree {
    let mut tree = ScreenRTree::default();
    // KiCad parses schematic symbols before linking their embedded library
    // symbols. The initial screen index therefore contains the 400 mil dummy
    // symbol body; UpdateLocalLibSymbolLinks removes each symbol using that
    // original box and reinserts it after assigning the real library body.
    let initial_rects = screen
        .items
        .iter()
        .map(|item| {
            indexed_item_rect_inner(
                item,
                true,
                false,
                screen.text_offset_ratio,
                screen.default_wire_width_iu,
                screen.default_bus_width_iu,
            )
        })
        .collect::<Vec<_>>();
    let linked_rects = screen
        .items
        .iter()
        .map(|item| {
            indexed_item_rect_inner(
                item,
                false,
                false,
                screen.text_offset_ratio,
                screen.default_wire_width_iu,
                screen.default_bus_width_iu,
            )
        })
        .collect::<Vec<_>>();
    // The helper-loader pass runs after UpdateSymbolInstanceData, so symbol
    // rectangles there use instance-applied field values instead of file values
    let applied_rects = screen
        .items
        .iter()
        .map(|item| {
            indexed_item_rect_inner(
                item,
                false,
                true,
                screen.text_offset_ratio,
                screen.default_wire_width_iu,
                screen.default_bus_width_iu,
            )
        })
        .collect::<Vec<_>>();
    for (index, rect) in initial_rects.iter().copied().enumerate() {
        // KiCad calls UpdateLocalLibSymbolLinks before resolveGroups. Group
        // objects are appended to the screen (and therefore the R-tree) only
        // after every symbol has been removed and reinserted with its library
        // geometry. Including them here can change R-tree splits and the final
        // symbol traversal order even though groups are not symbols.
        if !matches!(screen.items[index], SchItem::Group(_)) {
            tree.insert(rect, index);
        }
    }

    // Upstream CLI load (`EESCHEMA_HELPERS::LoadSchematic()`) replays symbol
    // remove/reinsert passes in this order per screen:
    //   1. `SCH_IO_KICAD_SEXPR_PARSER::ParseSchematic()` end-of-parse
    //      `UpdateLocalLibSymbolLinks()` (linked/file field values);
    //   2. the helpers loop `UpdateLocalLibSymbolLinks()` over all screens
    //      (still linked/file values: instance application runs after it);
    //   3. `SCH_SHEET_PATH::UpdateAllScreenReferences()` once per sheet-path
    //      occurrence of this screen (loader stamps the count on the
    //      screen): it rewrites each symbol's reference text from its
    //      instance and `SCH_SCREEN::Update()` removes/reinserts it, so
    //      these passes carry applied field values. A screen shared by
    //      several sheet paths is churned once per path.
    // Each pass replays symbol reinsertion in the tree's current traversal
    // order, so every pass starts from the previous pass's reshaped tree.
    let mut current_rects = initial_rects.clone();
    let mut passes: Vec<&Vec<Rect>> = vec![&linked_rects, &linked_rects];
    for _ in 0..screen.sheet_path_occurrences.max(1) {
        passes.push(&applied_rects);
    }
    let passes: &[&Vec<Rect>] = &passes;
    for pass_rects in passes {
        let symbols_now = tree
            .iter()
            .into_iter()
            .filter(|index| matches!(screen.items[*index], SchItem::Symbol(_)))
            .collect::<Vec<_>>();
        for index in symbols_now {
            tree.remove(current_rects[index], index);
            tree.insert(pass_rects[index], index);
            current_rects[index] = pass_rects[index];
        }
    }

    for (index, rect) in linked_rects.iter().copied().enumerate() {
        if matches!(screen.items[index], SchItem::Group(_)) {
            tree.insert(rect, index);
        }
    }

    tree
}

// upstream: EE_RTREE::insert plus SCH_IO_KICAD_SEXPR_PARSER::resolveGroups
// parity_status: partial
// local_kind: upstream-native
// divergence: two-point line boxes follow the integer-IU SCH_LINE formula; non-line boxes and
// effective loaded widths remain reduced projections, though item types and group insertion timing
// match the KiCad enum and parser sequence
#[cfg_attr(not(test), allow(dead_code))]
fn indexed_item_rect(item: &SchItem, before_library_link: bool) -> Rect {
    // Standalone screens carry the SCHEMATIC_SETTINGS default ratio.
    indexed_item_rect_inner(item, before_library_link, false, 0.15, 1524, 3048)
}

// upstream: BOX2::Inflate(delta, delta) integer semantics incl. the
// deflate clamp when the box size would go negative
fn inflate_box_iu(min: [i32; 2], max: [i32; 2], delta: i32) -> ([i32; 2], [i32; 2]) {
    let mut pos = min;
    let mut size = [max[0] - min[0], max[1] - min[1]];
    for axis in 0..2 {
        if size[axis] < -2 * delta {
            pos[axis] += size[axis] / 2;
            size[axis] = 0;
        } else {
            pos[axis] -= delta;
            size[axis] += 2 * delta;
        }
    }
    (pos, [pos[0] + size[0], pos[1] + size[1]])
}

// upstream: BITMAP_BASE::GetSize() pixel dimensions from the
//   decoded image (wxImage); empty/absent data yields (0, 0)
// parity_status: partial
// local_kind: upstream-native
// divergence: dimension probing via the image crate instead of
//   wxImage; PPI metadata handling beyond the parser's legacy
//   scale folding is not applied
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn image_pixel_dimensions(image: &crate::model::Image) -> (u32, u32) {
    let Some(data) = image.data.as_ref() else {
        return (0, 0);
    };
    use base64::Engine as _;
    use image::GenericImageView as _;
    let Ok(decoded) = base64::engine::general_purpose::STANDARD.decode(data.as_bytes()) else {
        return (0, 0);
    };
    image::load_from_memory(&decoded)
        .map(|img| img.dimensions())
        .unwrap_or((0, 0))
}

fn indexed_item_rect_inner(
    item: &SchItem,
    before_library_link: bool,
    applied_values: bool,
    text_offset_ratio: f64,
    default_wire_width_iu: i32,
    default_bus_width_iu: i32,
) -> Rect {
    if let Some((line, is_bus, is_polyline)) = match item {
        SchItem::Wire(line) => Some((line, false, false)),
        SchItem::Bus(line) => Some((line, true, false)),
        SchItem::Polyline(line) if line.points.len() == 2 => Some((line, false, true)),
        _ => None,
    } {
        let start = line.points.first().copied().unwrap_or([0.0, 0.0]);
        let end = line.points.last().copied().unwrap_or(start);
        // upstream: SCH_LINE::GetPenWidth() — explicit stroke width wins;
        // otherwise the effective netclass wire/bus width (which is -1
        // when the project leaves it unset, propagated through the
        // integer bbox/inflate arithmetic below). Two-point polylines are
        // converted by the parser to LAYER_NOTES lines, whose pen falls
        // back to SCHEMATIC_SETTINGS::m_DefaultLineWidth (6 mil default).
        let pen_width = line
            .stroke
            .as_ref()
            .and_then(|stroke| stroke.width)
            .filter(|width| *width > 0.0)
            .map(|width| ki_round(width * IU_PER_MM))
            .unwrap_or(if is_polyline {
                1524
            } else if is_bus {
                default_bus_width_iu
            } else {
                default_wire_width_iu
            });
        let half_width = pen_width / 2;
        let start = [
            ki_round(start[0] * IU_PER_MM),
            ki_round(start[1] * IU_PER_MM),
        ];
        let end = [ki_round(end[0] * IU_PER_MM), ki_round(end[1] * IU_PER_MM)];

        // SCH_LINE::GetBoundingBox() uses integer half-width truncation and adds
        // one IU to its right and bottom edges; EE_RTREE then inflates by the
        // full pen width. Keep those operations in integer IU order.
        let (min, max) = inflate_box_iu(
            [
                start[0].min(end[0]) - half_width,
                start[1].min(end[1]) - half_width,
            ],
            [
                start[0].max(end[0]) + half_width + 1,
                start[1].max(end[1]) + half_width + 1,
            ],
            pen_width,
        );
        return Rect {
            min: [60, min[0], min[1]],
            max: [60, max[0], max[1]],
        };
    }

    if let SchItem::BusEntry(entry) = item {
        // The s-expression parser stores (height, width) as the x/y size
        // components. KiCad rounds the position and size independently to IU,
        // adds them in integer coordinates, normalizes, then applies the
        // integer half-pen + 1 bbox expansion and full-pen R-tree expansion.
        let start = [
            ki_round(entry.at[0] * IU_PER_MM),
            ki_round(entry.at[1] * IU_PER_MM),
        ];
        let size = [
            ki_round(entry.size[0] * IU_PER_MM),
            ki_round(entry.size[1] * IU_PER_MM),
        ];
        let end = [start[0] + size[0], start[1] + size[1]];
        // upstream: SCH_BUS_WIRE_ENTRY::GetPenWidth() — explicit stroke
        // width wins; otherwise effective netclass wire width (-1 when
        // the project leaves it unset).
        let pen = entry
            .stroke
            .as_ref()
            .and_then(|stroke| stroke.width)
            .filter(|width| *width > 0.0)
            .map(|width| ki_round(width * IU_PER_MM))
            .unwrap_or(default_wire_width_iu);
        let bbox_inflate = pen / 2 + 1;
        let (min, max) = inflate_box_iu(
            [
                start[0].min(end[0]) - bbox_inflate,
                start[1].min(end[1]) - bbox_inflate,
            ],
            [
                start[0].max(end[0]) + bbox_inflate,
                start[1].max(end[1]) + bbox_inflate,
            ],
            pen,
        );
        return Rect {
            min: [58, min[0], min[1]],
            max: [58, max[0], max[1]],
        };
    }

    if let SchItem::Image(image) = item {
        // upstream: BITMAP_BASE::GetBoundingBox() inflates a default
        //   BOX2I at the origin by GetSize()/2 — the bitmap position
        //   is never applied, so empty bitmaps index as a point at
        //   the origin and sized bitmaps as an origin-centered box
        //   (EE_RTREE then inflates by the zero bitmap pen width)
        let (width_px, height_px) = image_pixel_dimensions(image);
        let scaling = (254000.0 / 300.0) * image.scale;
        let size_x = ki_round(width_px as f64 * scaling);
        let size_y = ki_round(height_px as f64 * scaling);
        let half_x = size_x / 2;
        let half_y = size_y / 2;
        return Rect {
            min: [61, -half_x, -half_y],
            max: [61, half_x, half_y],
        };
    }

    if let SchItem::Junction(junction) = item {
        // SCH_JUNCTION::GetBoundingBox() uses the integer radius from
        // GetEffectiveShape(); odd diameters truncate during integer division.
        let center = [
            ki_round(junction.at[0] * IU_PER_MM),
            ki_round(junction.at[1] * IU_PER_MM),
        ];
        // upstream: SCH_JUNCTION::getEffectiveShape() treats a
        //   stored diameter of 0 as "use the schematic settings
        //   size" (DEFAULT_JUNCTION_DIAM 36 mil on the CLI load
        //   path, where the runtime m_JunctionSize cache is never
        //   recomputed from junction_size_choice)
        let diameter = junction
            .diameter
            .map(|diameter| ki_round(diameter * IU_PER_MM))
            .filter(|diameter| *diameter != 0)
            .unwrap_or(9_144);
        let radius = (diameter / 2).max(1);
        return Rect {
            min: [56, center[0] - radius, center[1] - radius],
            max: [56, center[0] + radius, center[1] + radius],
        };
    }

    let (kind, bounds) = match item {
        SchItem::Junction(_) => unreachable!("junction index rectangle returned above"),
        SchItem::Wire(_) | SchItem::Bus(_) => {
            unreachable!("two-point line index rectangle returned above")
        }
        SchItem::Polyline(value) if value.points.len() == 2 => {
            unreachable!("two-point polyline index rectangle returned above")
        }
        SchItem::NoConnect(value) => {
            // SCH_NO_CONNECT::GetBoundingBox uses integer `(pen + size) / 2`
            // before EE_RTREE adds the full pen width once more.
            let pen = ki_round(index_pen_width(item) * IU_PER_MM);
            let size = ki_round(value.size * IU_PER_MM);
            let delta = (pen + size) / 2;
            (
                57,
                Some(Bounds::point(value.at).inflate(f64::from(delta) / IU_PER_MM)),
            )
        }
        SchItem::BusEntry(_) => unreachable!("bus-entry index rectangle returned above"),
        // Two-point line items are handled above with exact integer-IU bounds.
        SchItem::Polyline(value) => (
            50,
            Bounds::from_points(value.points.iter().copied())
                .map(|bounds| bounds.inflate(stroke_width(value.stroke.as_ref()) * 0.5)),
        ),
        SchItem::Label(value) => {
            let kind = match value.kind {
                LabelKind::Local => 64,
                LabelKind::Global => 65,
                LabelKind::Hierarchical => 66,
                LabelKind::Directive => 68,
            };
            (kind, label_bounds(value, text_offset_ratio))
        }
        SchItem::Text(value) => (
            if matches!(value.kind, crate::model::TextKind::TextBox) {
                53
            } else {
                52
            },
            text_bounds(
                [value.at[0], value.at[1]],
                &value.text,
                value.effects.as_ref(),
                value.visible,
            )
            .map(|bounds| rotate_box_corners(bounds, [value.at[0], value.at[1]], -value.at[2])),
        ),
        SchItem::TextBox(value) => (
            53,
            Bounds::from_points([value.at, value.end])
                .map(|bounds| bounds.inflate(stroke_width(value.stroke.as_ref()) * 0.5)),
        ),
        SchItem::Table(value) => (62, table_bounds(value)),
        SchItem::Image(value) => (61, Some(Bounds::point(value.at))),
        SchItem::Shape(value) => {
            let kind = if value.kind == ShapeKind::RuleArea {
                67
            } else {
                50
            };
            (
                kind,
                shape_bounds(
                    value.kind,
                    value.points.as_slice(),
                    value.radius,
                    value
                        .fill
                        .as_ref()
                        .is_some_and(fill_contributes_to_arc_bounds),
                    stroke_width(value.stroke.as_ref()),
                ),
            )
        }
        SchItem::Symbol(value) => (
            69,
            if before_library_link {
                symbol_initial_bounds(value)
            } else if applied_values {
                symbol_bounds_with(value, false)
            } else {
                symbol_bounds(value)
            },
        ),
        SchItem::Sheet(value) => (72, sheet_bounds(value)),
        // resolveGroups appends empty SCH_GROUP items before filling their
        // membership. EE_RTREE therefore indexes the default empty box after
        // SCH_GROUP::GetBoundingBox inflates it by 10 mil.
        SchItem::Group(_) => (70, Some(Bounds::point([0.0, 0.0]).inflate(0.254))),
    };

    let bounds = bounds.unwrap_or_else(|| Bounds::point([0.0, 0.0]));
    let (min_x, min_y, max_x, max_y) = bounds.integer_edges();
    // EE_RTREE::insert inflates GetBoundingBox() by the item's full pen width.
    // This is separate from the half-stroke already included in most shape
    // bounding boxes and varies by item type (many items report zero).
    let inflate = ki_round(index_pen_width(item) * IU_PER_MM);
    Rect {
        min: [kind, min_x - inflate, min_y - inflate],
        max: [kind, max_x + inflate, max_y + inflate],
    }
}

#[derive(Clone, Copy, Debug)]
struct Bounds {
    min_x: f64,
    min_y: f64,
    max_x: f64,
    max_y: f64,
}

impl Bounds {
    fn point(point: [f64; 2]) -> Self {
        Self {
            min_x: point[0],
            min_y: point[1],
            max_x: point[0],
            max_y: point[1],
        }
    }

    fn from_points(points: impl IntoIterator<Item = [f64; 2]>) -> Option<Self> {
        let mut points = points.into_iter();
        let first = points.next()?;
        let mut bounds = Self {
            min_x: first[0],
            min_y: first[1],
            max_x: first[0],
            max_y: first[1],
        };
        for point in points {
            bounds.include(point);
        }
        Some(bounds)
    }

    fn include(&mut self, point: [f64; 2]) {
        self.min_x = self.min_x.min(point[0]);
        self.min_y = self.min_y.min(point[1]);
        self.max_x = self.max_x.max(point[0]);
        self.max_y = self.max_y.max(point[1]);
    }

    fn merge(&mut self, other: Self) {
        self.min_x = self.min_x.min(other.min_x);
        self.min_y = self.min_y.min(other.min_y);
        self.max_x = self.max_x.max(other.max_x);
        self.max_y = self.max_y.max(other.max_y);
    }

    fn inflate(mut self, amount: f64) -> Self {
        self.min_x -= amount;
        self.min_y -= amount;
        self.max_x += amount;
        self.max_y += amount;
        self
    }

    fn integer_edges(self) -> (i32, i32, i32, i32) {
        (
            (self.min_x * IU_PER_MM).round() as i32,
            (self.min_y * IU_PER_MM).round() as i32,
            (self.max_x * IU_PER_MM).round() as i32,
            (self.max_y * IU_PER_MM).round() as i32,
        )
    }
}

fn integerized_bounds(bounds: Bounds) -> Bounds {
    let (min_x, min_y, max_x, max_y) = bounds.integer_edges();
    Bounds {
        min_x: f64::from(min_x) / IU_PER_MM,
        min_y: f64::from(min_y) / IU_PER_MM,
        max_x: f64::from(max_x) / IU_PER_MM,
        max_y: f64::from(max_y) / IU_PER_MM,
    }
}

fn stroke_width(stroke: Option<&crate::model::Stroke>) -> f64 {
    stroke
        .and_then(|stroke| stroke.width)
        .unwrap_or(0.0)
        .max(0.0)
}

// upstream: EE_RTREE::insert() / SCH_ITEM::GetPenWidth()
// parity_status: partial
// local_kind: local-only-transitional
// divergence: effective screen/project widths are inferred from parsed fields and defaults
// local_only_reason: reproduces indexed bounds before native schematic ownership exists
// replaced_by: direct SCH_ITEM::GetPenWidth() on parsed native item state
// remove_when: screen indexing uses native item objects and owning schematic settings
fn index_pen_width(item: &SchItem) -> f64 {
    match item {
        SchItem::Junction(_)
        | SchItem::Table(_)
        | SchItem::Image(_)
        | SchItem::Symbol(_)
        | SchItem::Group(_) => match item {
            SchItem::Table(value) => value.default_line_width.max(0.0),
            _ => 0.0,
        },
        SchItem::Polyline(value) if value.points.len() == 2 => {
            line_pen_width(value.stroke.as_ref(), false)
        }
        SchItem::Polyline(value) => stroke_width(value.stroke.as_ref()),
        SchItem::TextBox(value) => stroke_width(value.stroke.as_ref()),
        SchItem::Shape(value) => stroke_width(value.stroke.as_ref()),
        // upstream: SCH_NO_CONNECT::GetPenWidth() returns the schematic's
        // m_DefaultLineWidth (6 mil default) once the screen is attached to
        // its schematic, which the CLI load path does before parsing items;
        // the 1 IU fallback only applies to a detached screen. Native
        // EE_RTREE rectangles captured under LLDB show the 1524 IU pen.
        SchItem::NoConnect(_) => 0.1524,
        SchItem::BusEntry(value) => value
            .stroke
            .as_ref()
            .and_then(|stroke| stroke.width)
            .filter(|width| *width > 0.0)
            .unwrap_or(0.1524),
        SchItem::Wire(value) | SchItem::Bus(value) => {
            line_pen_width(value.stroke.as_ref(), matches!(item, SchItem::Bus(_)))
        }
        SchItem::Label(value) => text_pen_width(value.effects.as_ref()),
        SchItem::Text(value) => text_pen_width(value.effects.as_ref()),
        // upstream: SCH_SHEET::GetPenWidth() returns the border width when
        // set (even a sub-mil value such as 0.0006 mm), otherwise the
        // schematic default line width.
        SchItem::Sheet(value) => {
            if value.border_width > 0.0 {
                value.border_width
            } else {
                0.1524
            }
        }
    }
}

fn line_pen_width(stroke: Option<&crate::model::Stroke>, is_bus: bool) -> f64 {
    stroke
        .and_then(|stroke| stroke.width)
        .filter(|width| *width > 0.0)
        .unwrap_or(if is_bus { 0.3048 } else { 0.1524 })
}

fn text_pen_width(effects: Option<&crate::model::TextEffects>) -> f64 {
    let size = effects
        .and_then(|effects| effects.font_size)
        .unwrap_or([1.27, 1.27]);
    let requested = effects.and_then(|effects| effects.thickness).unwrap_or(0.0);
    if requested > 1.0 / IU_PER_MM {
        return requested;
    }
    let base = if effects.is_some_and(|effects| effects.bold) {
        ki_round(size[0] * IU_PER_MM / 5.0)
    } else {
        ki_round(size[0] * IU_PER_MM / 8.0)
    };
    let max_width = ki_round(size[0].min(size[1]) * IU_PER_MM * 0.25);
    f64::from(base.min(max_width).max(0)) / IU_PER_MM
}

// upstream: SCH_LABEL_BASE::GetSpinStyle()
// parity_status: partial
// local_kind: upstream-native
// divergence: local angles are normalized to 0/90 by the parser, so a
//   serialized 270-degree label reads as vertical here (upstream compares
//   against ANGLE_VERTICAL exactly); the stored Label::spin (derived from
//   the normalized angle alone at parse time) is not used for bounds
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn derived_label_spin(label: &crate::model::Label) -> crate::model::LabelSpin {
    let vertical = label.angle.rem_euclid(360.0).rem_euclid(180.0) == 90.0;
    let right = matches!(
        label.effects.as_ref().map(|e| e.h_justify),
        Some(crate::model::TextHJustify::Right)
    );
    match (vertical, right) {
        (true, true) => crate::model::LabelSpin::Bottom,
        (true, false) => crate::model::LabelSpin::Up,
        (false, true) => crate::model::LabelSpin::Left,
        (false, false) => crate::model::LabelSpin::Right,
    }
}

fn label_bounds(label: &crate::model::Label, text_offset_ratio: f64) -> Option<Bounds> {
    let text = text_bounds(label.at, &label.text, label.effects.as_ref(), label.visible)?;
    let text_height = label
        .effects
        .as_ref()
        .and_then(|effects| effects.font_size)
        .unwrap_or([1.27, 1.27])[1];
    let pen = text_pen_width(label.effects.as_ref());
    let text_offset = text_height * text_offset_ratio;
    let mut bounds = match label.kind {
        LabelKind::Local => {
            let shifted = Bounds {
                min_x: text.min_x,
                min_y: text.min_y - text_offset,
                max_x: text.max_x,
                max_y: text.max_y - text_offset,
            }
            .inflate(pen);
            let angle = label.angle;
            let rotate_corner = |point: [f64; 2]| {
                let relative = [point[0] - label.at[0], point[1] - label.at[1]];
                let rotated = rotate(relative, angle);
                [label.at[0] + rotated[0], label.at[1] + rotated[1]]
            };
            let mut rotated = Bounds::from_points([
                rotate_corner([shifted.min_x, shifted.min_y]),
                rotate_corner([shifted.max_x, shifted.max_y]),
            ])?;
            rotated.merge(Bounds::point(label.at));
            rotated
        }
        LabelKind::Hierarchical => {
            // upstream: SCH_HIERLABEL::GetBodyBoundingBox() in integer IU:
            //   height = GetTextHeight() + penWidth + GetTextOffset()
            //   length = GetTextBox().GetWidth() + height
            //   spin shifts origin by DANGLING_SYMBOL_SIZE and height/2
            //   (integer division), box normalized. Float composition
            //   differs by 1 IU on some labels (measured vs native rects).
            let text_height_iu = ki_round(text_height * IU_PER_MM);
            let pen_iu = ki_round(pen * IU_PER_MM);
            let margin_iu = ki_round(text_offset_ratio * text_height_iu as f64);
            let height = text_height_iu + pen_iu + margin_iu;
            let (text_min_x, _, text_max_x, _) = text.integer_edges();
            let length = (text_max_x - text_min_x) + height;
            let dangling_iu = 3048; // DANGLING_SYMBOL_SIZE 12 mil
            let anchor = [
                ki_round(label.at[0] * IU_PER_MM),
                ki_round(label.at[1] * IU_PER_MM),
            ];
            let (origin, delta) = match derived_label_spin(label) {
                crate::model::LabelSpin::Left => (
                    [anchor[0] + dangling_iu, anchor[1] - height / 2],
                    [-length, height],
                ),
                crate::model::LabelSpin::Up => (
                    [anchor[0] - height / 2, anchor[1] + dangling_iu],
                    [height, -length],
                ),
                crate::model::LabelSpin::Right => (
                    [anchor[0] - dangling_iu, anchor[1] - height / 2],
                    [length, height],
                ),
                crate::model::LabelSpin::Bottom => (
                    [anchor[0] - height / 2, anchor[1] - dangling_iu],
                    [height, length],
                ),
            };
            let corner = [origin[0] + delta[0], origin[1] + delta[1]];
            Bounds {
                min_x: (origin[0].min(corner[0])) as f64 / IU_PER_MM,
                min_y: (origin[1].min(corner[1])) as f64 / IU_PER_MM,
                max_x: (origin[0].max(corner[0])) as f64 / IU_PER_MM,
                max_y: (origin[1].max(corner[1])) as f64 / IU_PER_MM,
            }
        }
        LabelKind::Global => {
            let margin = text_height * 0.375;
            let half_height = text_height * 0.5 + margin;
            let x = (text.max_x - text.min_x) + 2.0 * margin + pen + 3.0 / IU_PER_MM;
            let y = half_height + pen + 3.0 / IU_PER_MM;
            let rotation = match derived_label_spin(label) {
                crate::model::LabelSpin::Right => 0.0,
                crate::model::LabelSpin::Up => 90.0,
                crate::model::LabelSpin::Left => 180.0,
                crate::model::LabelSpin::Bottom => 270.0,
            };
            transform_bounds(
                Bounds {
                    min_x: label.at[0] - x,
                    min_y: label.at[1] - y,
                    max_x: label.at[0],
                    max_y: label.at[1] + y,
                },
                |point| {
                    let relative = [point[0] - label.at[0], point[1] - label.at[1]];
                    let rotated = rotate(relative, rotation);
                    [label.at[0] + rotated[0], label.at[1] + rotated[1]]
                },
            )
        }
        LabelKind::Directive => {
            let pin_length = label.pin_length.unwrap_or(2.54);
            let symbol_size = 0.508;
            Bounds::from_points([
                [label.at[0] - symbol_size, label.at[1]],
                [
                    label.at[0] + symbol_size,
                    label.at[1] + pin_length + symbol_size,
                ],
            ])?
        }
    };

    if matches!(label.kind, LabelKind::Local | LabelKind::Global) {
        let offset = text_offset + pen;
        let delta = match derived_label_spin(label) {
            crate::model::LabelSpin::Up | crate::model::LabelSpin::Bottom => [-offset, 0.0],
            _ => [0.0, -offset],
        };
        for property in &label.properties {
            if property.visible {
                if let Some(field) = property_bounds(property) {
                    bounds.merge(Bounds {
                        min_x: field.min_x + delta[0],
                        min_y: field.min_y + delta[1],
                        max_x: field.max_x + delta[0],
                        max_y: field.max_y + delta[1],
                    });
                }
            }
        }
    }
    Some(bounds)
}

// upstream: SCH_SHAPE::GetBoundingBox() -> EDA_SHAPE::getBoundingBox()
// parity_status: partial
// local_kind: local-only-transitional
// divergence: integer points and upstream arc midpoint state are reconstructed from parsed values
// local_only_reason: reconstructs parsed shape bounds before native screen ownership exists
// replaced_by: native SCH_SHAPE bounds during screen indexing
// remove_when: parsed shapes are indexed from native schematic objects
fn shape_bounds(
    kind: ShapeKind,
    points: &[[f64; 2]],
    radius: Option<f64>,
    filled: bool,
    stroke_width: f64,
) -> Option<Bounds> {
    let mut bounds = match kind {
        ShapeKind::Arc => arc_bounds_from_three_points(points, filled)
            .or_else(|| Bounds::from_points(points.iter().copied()))?,
        _ => Bounds::from_points(points.iter().copied())?,
    };
    if kind == ShapeKind::Circle {
        if let Some(radius) = radius {
            let center = points.first().copied().unwrap_or([0.0, 0.0]);
            bounds.merge(Bounds::from_points([
                [center[0] - radius, center[1] - radius],
                [center[0] + radius, center[1] + radius],
            ])?);
        }
    }
    Some(bounds.inflate(shape_bbox_stroke_margin(stroke_width)))
}

// upstream: EDA_SHAPE::computeArcBBox() and EDA_SHAPE::SetArcGeometry()
// parity_status: partial
// local_kind: upstream-native
// divergence: none for library arcs (parser applies the pre-20230122
//   adjustment); schematic three-point arcs have no upstream gate
fn arc_bounds_from_three_points(points: &[[f64; 2]], filled: bool) -> Option<Bounds> {
    if points.len() < 3 {
        return None;
    }
    let start = point_to_iu(points[0]);
    let mid = point_to_iu(points[1]);
    let end = point_to_iu(points[2]);
    let center = calc_arc_center_ius(start, mid, end);
    Some(arc_bounds_ius(start, end, center, Some(mid), filled))
}

// upstream: parseSymbolArc() legacy angle normalization -> EDA_SHAPE::computeArcBBox()
// parity_status: partial
// local_kind: upstream-native
// divergence: angles are derived from quantized endpoint geometry rather than parser EDA_ANGLE fields
fn arc_bounds_from_center(points: &[[f64; 2]], center: [f64; 2], filled: bool) -> Option<Bounds> {
    if points.len() < 2 {
        return None;
    }
    let mut start = point_to_iu(points[0]);
    let mut end = point_to_iu(points[1]);
    let center = point_to_iu(center);
    let start_angle = arc_angle(start, center);
    let end_angle = arc_angle(end, center);
    if normalized_end_angle(start_angle, end_angle) - start_angle > 180.0 {
        std::mem::swap(&mut start, &mut end);
    }
    Some(arc_bounds_ius(start, end, center, None, filled))
}

// upstream: VECTOR2I construction from parsed schematic coordinates
// parity_status: partial
// local_kind: local-only-transitional
// divergence: parsed millimeters stand in for the parser's quantized native coordinates
// local_only_reason: bounds projection consumes the shared millimeter model
// replaced_by: native VECTOR2I coordinates on parsed schematic items
// remove_when: screen indexing uses native schematic objects
fn point_to_iu(point: [f64; 2]) -> [i32; 2] {
    [
        ki_round(point[0] * IU_PER_MM),
        ki_round(point[1] * IU_PER_MM),
    ]
}

// upstream: EDA_SHAPE::computeArcBBox()
// parity_status: partial
// local_kind: upstream-native
// divergence: uses the local arc center and radius projection
fn arc_bounds_ius(
    start: [i32; 2],
    end: [i32; 2],
    center: [i32; 2],
    mid: Option<[i32; 2]>,
    filled: bool,
) -> Bounds {
    let start_angle = arc_angle(start, center);
    let end_angle = arc_angle(end, center);
    let sweep_end = normalized_end_angle(start_angle, end_angle);
    let mut actual_start = start;
    let mut actual_end = end;
    let mut actual_start_angle = start_angle;
    let mut actual_end_angle = sweep_end;

    if let Some(mid) = mid {
        if arc_midpoint_requires_swap(start, end, center, mid) {
            actual_start = end;
            actual_end = start;
            actual_start_angle = end_angle;
            actual_end_angle = normalized_end_angle(end_angle, start_angle);
        }
    }

    let mut bounds = Bounds::from_points([
        [
            f64::from(actual_start[0]) / IU_PER_MM,
            f64::from(actual_start[1]) / IU_PER_MM,
        ],
        [
            f64::from(actual_end[0]) / IU_PER_MM,
            f64::from(actual_end[1]) / IU_PER_MM,
        ],
    ])
    .expect("arc endpoints are always present");
    if filled {
        bounds.include([
            f64::from(center[0]) / IU_PER_MM,
            f64::from(center[1]) / IU_PER_MM,
        ]);
    }

    let mut radius =
        f64::from(actual_start[0] - center[0]).hypot(f64::from(actual_start[1] - center[1]));
    if radius > f64::from(i32::MAX) / 2.0 {
        radius = f64::from(i32::MAX) / 2.0;
    }
    let radius = ki_round(radius).max(1);
    for (angle, point) in [
        (0.0, [center[0] + radius, center[1]]),
        (90.0, [center[0], center[1] + radius]),
        (180.0, [center[0] - radius, center[1]]),
        (270.0, [center[0], center[1] - radius]),
    ] {
        if angle_strictly_inside(actual_start_angle, actual_end_angle, angle) {
            bounds.include([
                f64::from(point[0]) / IU_PER_MM,
                f64::from(point[1]) / IU_PER_MM,
            ]);
        }
    }
    bounds
}

// upstream: EDA_SHAPE::CalcArcAngles()
// parity_status: partial
// local_kind: upstream-native
// divergence: normalized floating degrees replace EDA_ANGLE storage
fn arc_angle(point: [i32; 2], center: [i32; 2]) -> f64 {
    f64::from(point[1] - center[1])
        .atan2(f64::from(point[0] - center[0]))
        .to_degrees()
        .rem_euclid(360.0)
}

// upstream: EDA_SHAPE::CalcArcAngles() end-angle normalization
// parity_status: same
// local_kind: upstream-native
// divergence: none for normalized angle ordering
fn normalized_end_angle(start: f64, mut end: f64) -> f64 {
    if end == start {
        return start + 360.0;
    }
    if end < start {
        end += 360.0;
    }
    end
}

// upstream: EDA_SHAPE::IsAnyFill() and parsed FILL_T mapping
// parity_status: same
// local_kind: upstream-native
// divergence: none; `none` is the only no-fill model value
fn fill_contributes_to_arc_bounds(fill: &crate::model::Fill) -> bool {
    fill.fill_type != FillType::None
}

// upstream: EDA_SHAPE::GetArcMid() and SetArcGeometry() endpoint swap test
// parity_status: partial
// local_kind: upstream-native
// divergence: native arcs may retain cached midpoint data before this calculation
fn arc_midpoint_requires_swap(
    start: [i32; 2],
    end: [i32; 2],
    center: [i32; 2],
    serialized_mid: [i32; 2],
) -> bool {
    let start_angle = arc_angle(start, center);
    let mut end_angle = arc_angle(end, center);
    if end_angle == start_angle {
        end_angle += 360.0;
    }
    while end_angle < start_angle {
        end_angle += 360.0;
    }
    let generated_mid = rotate_arc_iupoint_about(start, center, -(end_angle - start_angle) / 2.0);
    let midpoint_distance = squared_distance(generated_mid, serialized_mid);
    let center_distance = squared_distance(generated_mid, center);
    midpoint_distance > center_distance
}

// upstream: VECTOR2D::SquaredEuclideanNorm() in EDA_SHAPE::SetArcGeometry()
// parity_status: partial
// local_kind: upstream-native
// divergence: native double coordinates are represented as i32 IU inputs
fn squared_distance(left: [i32; 2], right: [i32; 2]) -> f64 {
    let dx = f64::from(left[0]) - f64::from(right[0]);
    let dy = f64::from(left[1]) - f64::from(right[1]);
    dx * dx + dy * dy
}

// upstream: kimath::RotatePoint(VECTOR2I&, VECTOR2I&, EDA_ANGLE)
// parity_status: partial
// local_kind: upstream-native
// divergence: screen-index coordinates are bounded to the model's i32 IU range
fn rotate_arc_iupoint_about(point: [i32; 2], center: [i32; 2], angle: f64) -> [i32; 2] {
    let angle = angle.rem_euclid(360.0);
    let offset = [point[0] - center[0], point[1] - center[1]];
    let rotated = if angle == 0.0 {
        offset
    } else if angle == 90.0 {
        [offset[1], -offset[0]]
    } else if angle == 180.0 {
        [-offset[0], -offset[1]]
    } else if angle == 270.0 {
        [-offset[1], offset[0]]
    } else {
        let radians = angle.to_radians();
        let (sin, cos) = radians.sin_cos();
        [
            ki_round(f64::from(offset[1]) * sin + f64::from(offset[0]) * cos),
            ki_round(f64::from(offset[1]) * cos - f64::from(offset[0]) * sin),
        ]
    };
    [rotated[0] + center[0], rotated[1] + center[1]]
}

// upstream: EDA_SHAPE::computeArcBBox() cardinal-angle predicates
// parity_status: same
// local_kind: upstream-native
// divergence: none for normalized degrees
fn angle_strictly_inside(start: f64, end: f64, candidate: f64) -> bool {
    let candidate = if candidate < start {
        candidate + 360.0
    } else {
        candidate
    };
    start < candidate && candidate < end
}

// upstream: kimath::CalcArcCenter(VECTOR2I, VECTOR2I, VECTOR2I)
// parity_status: partial
// local_kind: upstream-native
// divergence: coordinate saturation uses Rust casts after the source-equivalent clamp
fn calc_arc_center_ius(start: [i32; 2], mid: [i32; 2], end: [i32; 2]) -> [i32; 2] {
    let start = [f64::from(start[0]), f64::from(start[1])];
    let mid = [f64::from(mid[0]), f64::from(mid[1])];
    let end = [f64::from(end[0]), f64::from(end[1])];
    let center = calc_arc_center_float(start, mid, end);
    center.map(|coordinate| {
        ki_round(coordinate.clamp(f64::from(i32::MIN + 100), f64::from(i32::MAX - 100)))
    })
}

// upstream: kimath::CalcArcCenter(VECTOR2D, VECTOR2D, VECTOR2D)
// parity_status: partial
// local_kind: upstream-native
// divergence: uncertainty model still needs differential coverage on degenerate arcs
fn calc_arc_center_float(start: [f64; 2], mid: [f64; 2], end: [f64; 2]) -> [f64; 2] {
    let y21 = mid[1] - start[1];
    let mut x21 = mid[0] - start[0];
    let y32 = end[1] - mid[1];
    let mut x32 = end[0] - mid[0];
    if (x21 == 0.0 && y32 == 0.0) || (y21 == 0.0 && x32 == 0.0) {
        return [(start[0] + end[0]) / 2.0, (start[1] + end[1]) / 2.0];
    }
    if x21 == 0.0 {
        x21 = f64::EPSILON;
    }
    if x32 == 0.0 {
        x32 = -f64::EPSILON;
    }
    let mut a_slope = y21 / x21;
    let mut b_slope = y32 / x32;
    let da_slope = a_slope * (0.5 / y21).hypot(0.5 / x21);
    let db_slope = b_slope * (0.5 / y32).hypot(0.5 / x32);
    if a_slope == b_slope {
        if start == end {
            return [(start[0] + mid[0]) / 2.0, (start[1] + mid[1]) / 2.0];
        }
        a_slope += f64::EPSILON;
        b_slope -= f64::EPSILON;
    }
    if a_slope == 0.0 {
        a_slope = 1e-10;
    }
    if b_slope == 0.0 {
        b_slope = 1e-10;
    }

    let ab_start_end_y = a_slope * b_slope * (start[1] - end[1]);
    let dab_start_end_y = ab_start_end_y
        * ((da_slope / a_slope).powi(2)
            + (db_slope / b_slope).powi(2)
            + (std::f64::consts::FRAC_1_SQRT_2 / (start[1] - end[1])).powi(2))
        .sqrt();
    let b_start_mid_x = b_slope * (start[0] + mid[0]);
    let db_start_mid_x = b_start_mid_x
        * ((db_slope / b_slope).powi(2)
            + (std::f64::consts::FRAC_1_SQRT_2 / (start[0] + mid[0])).powi(2))
        .sqrt();
    let a_mid_end_x = a_slope * (mid[0] + end[0]);
    let da_mid_end_x = a_mid_end_x
        * ((da_slope / a_slope).powi(2)
            + (std::f64::consts::FRAC_1_SQRT_2 / (mid[0] + end[0])).powi(2))
        .sqrt();
    let twice_diff = 2.0 * (b_slope - a_slope);
    let dtwice_diff = 2.0 * (db_slope * db_slope + da_slope * da_slope).sqrt();
    let numerator_x = ab_start_end_y + b_start_mid_x - a_mid_end_x;
    let dnumerator_x =
        (dab_start_end_y.powi(2) + db_start_mid_x.powi(2) + da_mid_end_x.powi(2)).sqrt();
    let center_x = numerator_x / twice_diff;
    let dcenter_x = center_x
        * ((dnumerator_x / numerator_x).powi(2) + (dtwice_diff / twice_diff).powi(2)).sqrt();
    let numerator_y = (start[0] + mid[0]) / 2.0 - center_x;
    let dnumerator_y = (1.0 / 8.0 + dcenter_x * dcenter_x).sqrt();
    let first_y = numerator_y / a_slope;
    let dfirst_y =
        first_y * ((dnumerator_y / numerator_y).powi(2) + (da_slope / a_slope).powi(2)).sqrt();
    let center_y = first_y + (start[1] + mid[1]) / 2.0;
    let dcenter_y = (dfirst_y * dfirst_y + 1.0 / 8.0).sqrt();
    let rounded_100 = [
        ((center_x + 50.0) / 100.0).floor() * 100.0,
        ((center_y + 50.0) / 100.0).floor() * 100.0,
    ];
    let rounded_10 = [
        ((center_x + 5.0) / 10.0).floor() * 10.0,
        ((center_y + 5.0) / 10.0).floor() * 10.0,
    ];
    if (rounded_100[0] - center_x).abs() < dcenter_x
        && (rounded_100[1] - center_y).abs() < dcenter_y
    {
        rounded_100
    } else if (rounded_10[0] - center_x).abs() < dcenter_x
        && (rounded_10[1] - center_y).abs() < dcenter_y
    {
        rounded_10
    } else {
        [center_x, center_y]
    }
}

// upstream: kimath::CalcArcCenter( VECTOR2D, VECTOR2D, EDA_ANGLE )
// parity_status: partial
// local_kind: upstream-native
// divergence: f64 IU inputs; the integer overload rounds/clamps like
//   calc_arc_center_ius instead of constructing VECTOR2I directly
fn calc_arc_center_from_chord_float(
    start: [f64; 2],
    end: [f64; 2],
    angle_deg: f64,
) -> [f64; 2] {
    let (mut start, mut end, mut angle) = (start, end, angle_deg);
    if angle < 0.0 {
        std::mem::swap(&mut start, &mut end);
        angle = -angle;
    }
    if angle > 180.0 {
        std::mem::swap(&mut start, &mut end);
        angle = 360.0 - angle;
    }
    let chord_vec = [end[0] - start[0], end[1] - start[1]];
    let chord = chord_vec[0].hypot(chord_vec[1]);
    let r = (chord / 2.0) / (angle / 2.0).to_radians().sin();
    let d_squared = r * r - chord * chord / 4.0;
    let d = if d_squared > 0.0 { d_squared.sqrt() } else { 0.0 };
    let resize = |len: f64| {
        let scale = len / chord;
        [chord_vec[0] * scale, chord_vec[1] * scale]
    };
    let vc = resize(chord / 2.0);
    let vec2 = resize(d);
    // RotatePoint( vec2, -ANGLE_90 ): (x, y) -> (-y, x)
    let rotated = [-vec2[1], vec2[0]];
    [
        start[0] + vc[0] + rotated[0],
        start[1] + vc[1] + rotated[1],
    ]
}

fn calc_arc_center_from_chord_ius(start: [i32; 2], end: [i32; 2], angle_deg: f64) -> [i32; 2] {
    let start = [f64::from(start[0]), f64::from(start[1])];
    let end = [f64::from(end[0]), f64::from(end[1])];
    let center = calc_arc_center_from_chord_float(start, end, angle_deg);
    center.map(|coordinate| {
        ki_round(coordinate.clamp(f64::from(i32::MIN + 100), f64::from(i32::MAX - 100)))
    })
}

// upstream: SCH_IO_KICAD_SEXPR_PARSER::parseSymbolArc() adjustment for
//   m_requiredVersion <= 20230121, applied after SetArcGeometry(start, mid, end)
// parity_status: partial
// local_kind: upstream-native
// divergence: the version gate stays with the caller (parser file version);
//   millimeter points stand in for upstream VECTOR2I parse points, quantized
//   back to IU here exactly as bounds reconstruction does
pub(crate) fn legacy_library_arc_adjustment_mm(
    start_mm: [f64; 2],
    mid_mm: [f64; 2],
    end_mm: [f64; 2],
) -> Option<([f64; 2], [f64; 2], [f64; 2])> {
    let start = point_to_iu(start_mm);
    let mid = point_to_iu(mid_mm);
    let end = point_to_iu(end_mm);
    let center = calc_arc_center_ius(start, mid, end);
    // SetArcGeometry() may swap the endpoints when the serialized midpoint
    // lies on the complementary arc; the legacy branch then sees the
    // post-swap endpoints.
    let (start, end) = if arc_midpoint_requires_swap(start, end, center, mid) {
        (end, start)
    } else {
        (start, end)
    };
    let start_angle = arc_angle(start, center);
    let end_angle = normalized_end_angle(start_angle, arc_angle(end, center));
    let arc_angle_deg = end_angle - start_angle;
    let to_mm = |p: [i32; 2]| [f64::from(p[0]) / IU_PER_MM, f64::from(p[1]) / IU_PER_MM];
    if arc_angle_deg > 180.0 {
        // Change arc to its complement (360deg - arc_angle): swap ends and
        // recompute the center from the swapped chord.
        let new_center = calc_arc_center_from_chord_ius(end, start, 360.0 - arc_angle_deg);
        Some((to_mm(end), to_mm(start), to_mm(new_center)))
    } else if arc_angle_deg == 180.0 {
        let new_center = calc_arc_center_from_chord_ius(start, end, 179.5);
        Some((to_mm(start), to_mm(end), to_mm(new_center)))
    } else {
        None
    }
}

// upstream: EDA_SHAPE::getBoundingBox()
// parity_status: partial
// local_kind: upstream-native
// divergence: width is reconstructed from parsed millimeters instead of native IU
fn shape_bbox_stroke_margin(width_mm: f64) -> f64 {
    f64::from(ki_round(width_mm.max(0.0) * IU_PER_MM) / 2) / IU_PER_MM
}

// upstream: EDA_TEXT::GetTextBox() horizontal justification adjustment
// parity_status: partial
// local_kind: local-only-transitional
// divergence: stroke-font text metrics still use a fixed ASCII advance table and do not parse
//   KiCad markup or select embedded/outline fonts
// local_only_reason: projects parsed text bounds into the screen R-tree before live text owners exist
// replaced_by: EDA_TEXT::GetTextBox() on live schematic text and symbol-field objects
// remove_when: screen indexing uses the native-shaped text owner and font metrics
fn text_bounds(
    at: [f64; 2],
    text: &str,
    effects: Option<&crate::model::TextEffects>,
    visible: bool,
) -> Option<Bounds> {
    if !visible {
        return Some(Bounds::point(at));
    }
    let size = effects
        .and_then(|effects| effects.font_size)
        .unwrap_or([1.27, 1.27]);
    let size_x = ki_round(size[0] * IU_PER_MM);
    let size_y = ki_round(size[1] * IU_PER_MM);
    let lines = if text.is_empty() {
        Vec::new()
    } else {
        text.split('\n').collect::<Vec<_>>()
    };
    let text_width = lines
        .iter()
        .map(|line| stroke_text_width(line, size_x))
        .max()
        .unwrap_or(0);

    // EDA_TEXT selects an automatic stroke width when thickness is unset or
    // <= 1 IU, then FONT::StringBoundaryLimits inflates by 1.5 times that pen.
    let requested_pen = effects.and_then(|effects| effects.thickness).unwrap_or(0.0);
    let mut pen_width = if requested_pen <= 1.0 / IU_PER_MM {
        let base = if effects.is_some_and(|effects| effects.bold) {
            ki_round(f64::from(size_x) / 5.0)
        } else {
            ki_round(f64::from(size_x) / 8.0)
        };
        let max_width = ki_round(f64::from(size_x.min(size_y)) * 0.25);
        base.min(max_width)
    } else {
        ki_round(requested_pen * IU_PER_MM)
    };
    if pen_width < 0 {
        pen_width = 0;
    }
    let inflate = ki_round(f64::from(pen_width) * 1.5);
    let width = text_width + 2 * inflate;
    // EDA_TEXT::GetTextBox uses the first line's glyph height, then adds
    // GetInterline() for each later line. The stroke font's default metrics
    // use a 1.68 pitch adjusted by the legacy 0.9583 factor.
    let glyph_extent_y = if lines.is_empty() { 0 } else { size_y };
    let interline = if lines.len() > 1 {
        ki_round(f64::from(size_y) * 1.68 * 0.9583 * f64::from((lines.len() - 1) as u32))
    } else {
        0
    };
    let line_extent_y = glyph_extent_y + 2 * inflate;
    let fudge = ki_round(f64::from(line_extent_y) * 0.17);
    let height = line_extent_y + interline + fudge;
    let italic_offset = italic_text_offset(effects, size_y);

    let (left, right) = match effects.map(|effects| effects.h_justify).unwrap_or_default() {
        crate::model::TextHJustify::Left => (0, width),
        crate::model::TextHJustify::Right => {
            let left = -(width - italic_offset);
            (left, left + width)
        }
        // EDA_TEXT::GetTextBox positions centered text using integer division,
        // not a half-IU floating offset. Keep the same quantization here: a
        // one-IU edge difference can change R-tree split and traversal order.
        crate::model::TextHJustify::Center => {
            let left = -((width - italic_offset) / 2);
            (left, left + width)
        }
    };
    let (top, bottom) = match effects.map(|effects| effects.v_justify).unwrap_or_default() {
        crate::model::TextVJustify::Top => (-fudge, height - fudge),
        crate::model::TextVJustify::Bottom => (-height + fudge, fudge),
        crate::model::TextVJustify::Center => (-height / 2, height - height / 2),
    };
    let at_x = ki_round(at[0] * IU_PER_MM);
    let at_y = ki_round(at[1] * IU_PER_MM);
    Bounds::from_points([
        [
            f64::from(at_x + left) / IU_PER_MM,
            f64::from(at_y + top) / IU_PER_MM,
        ],
        [
            f64::from(at_x + right) / IU_PER_MM,
            f64::from(at_y + bottom) / IU_PER_MM,
        ],
    ])
}

// upstream: EDA_TEXT::GetTextBox() italicOffset calculation
// parity_status: partial
// local_kind: upstream-native
// divergence: font height is taken from the reduced parsed text effects
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn italic_text_offset(effects: Option<&crate::model::TextEffects>, size_y: i32) -> i32 {
    if effects.is_some_and(|effects| effects.italic) {
        // KiCad's `ITALIC_TILT` is 1/8; GetTextBox applies it to the vertical font size.
        ki_round(f64::from(size_y) / 8.0)
    } else {
        0
    }
}

fn stroke_text_width(text: &str, size_x: i32) -> i32 {
    let mut cursor_x = 0i32;
    for character in text.chars() {
        let codepoint = character as usize;
        let index = if (32..=126).contains(&codepoint) {
            codepoint - 32
        } else {
            ('?' as usize) - 32
        };
        let width = f64::from(STROKE_GLYPH_WIDTHS[index]) / 21.0;
        cursor_x += ki_round(f64::from(size_x) * width);
    }

    // KiCad's STROKE_FONT::GetTextAsGlyphs always ends the text box 0.2 em
    // before the final cursor, including for an empty string. StringBoundaryLimits
    // then inflates that box by the effective pen width.
    (cursor_x - ki_round(f64::from(size_x) * 0.2)).abs()
}

fn ki_round(value: f64) -> i32 {
    value.round() as i32
}

fn property_bounds(property: &Property) -> Option<Bounds> {
    let at = property.at?;
    property_bounds_at(property, at)
}

// upstream: SCH_FIELD::GetBoundingBox() -> EDA_TEXT::GetTextBox() -> GetShownText(true)
// parity_status: partial
// local_kind: local-only-transitional
// divergence: uses reduced text metrics and projected field-value text; live schematic/variant
//   text resolution remains unmodeled
// local_only_reason: projects the field rectangles used by the parsed-screen R-tree
// replaced_by: native SCH_FIELD and EDA_TEXT bounds during screen indexing
// remove_when: the local screen index uses live schematic field objects
fn property_bounds_at(property: &Property, at: [f64; 2]) -> Option<Bounds> {
    let text = if property.show_name {
        format!("{}: {}", shown_property_name(&property.key), property.value)
    } else {
        property.value.clone()
    };
    let bounds = text_bounds(at, &text, property.effects.as_ref(), true)?;
    let angle = property.angle.unwrap_or(0.0);
    let rotate_corner = |point: [f64; 2]| rotate_iupoint_about(point, at, angle);
    // SCH_FIELD::GetBoundingBox rotates the text box's origin and end
    // corners, then normalizes them. Keep that two-corner behavior instead of
    // expanding all four corners as a continuous rotated rectangle.
    Bounds::from_points([
        rotate_corner([bounds.min_x, bounds.min_y]),
        rotate_corner([bounds.max_x, bounds.max_y]),
    ])
}

// upstream: SCH_FIELD::GetShownName() and GetGeneratedFieldDisplayName()
// parity_status: partial
// local_kind: local-only-transitional
// divergence: projects the generated token name but does not apply any future localized display
//   mapping
// local_only_reason: supplies the field-name prefix used by EDA_TEXT::GetTextBox()
// replaced_by: live SCH_FIELD::GetShownName()
// remove_when: field bounds are computed from native field objects
fn shown_property_name(name: &str) -> &str {
    let Some(token) = name
        .strip_prefix("${")
        .and_then(|name| name.strip_suffix('}'))
    else {
        return name;
    };
    if token
        .chars()
        .all(|character| character == '_' || character.is_alphanumeric())
    {
        token
    } else {
        name
    }
}

fn symbol_bounds(symbol: &Symbol) -> Option<Bounds> {
    symbol_bounds_with(symbol, true)
}

// upstream: SCH_SYMBOL::doGetBoundingBox on the helper-loader relink pass, after
//   SCH_SHEET_LIST::UpdateSymbolInstanceData has applied instance field values
// parity_status: partial
// local_kind: upstream-native
// divergence: with restore_file_values=false the loader-applied symbol state is
//   used as-is (occurrence base snapshot ignored); upstream at that point has
//   instance-applied fields but not yet later occurrence refreshes
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn symbol_bounds_with(symbol: &Symbol, restore_file_values: bool) -> Option<Bounds> {
    symbol_bounds_with_unit(symbol, restore_file_values, None)
}

// upstream: SCH_SYMBOL::doGetBoundingBox(true, true) for a chosen unit
//   selection (LIB_SYMBOL::GetBodyBoundingBox(unit, bodyStyle, true, false)
//   then TRANSFORM, then visible fields)
// parity_status: partial
// local_kind: upstream-native
// divergence: bounds are the reduced mm Bounds projection rounded to IU
//   edges; field boxes use insert-time shown texts (see
//   symbol_bounds_from_body), so cross-reference tokens stay literal
// local_only_reason: none
// replaced_by: none
// remove_when: none
#[allow(dead_code)]
pub(crate) fn symbol_bounding_box_iu(
    symbol: &Symbol,
    unit: i32,
) -> Option<([i32; 2], [i32; 2])> {
    let bounds = symbol_bounds_with_unit(symbol, true, Some(unit))?;
    let (min_x, min_y, max_x, max_y) = bounds.integer_edges();
    Some(([min_x, min_y], [max_x, max_y]))
}

// upstream: SCH_FIELD::GetBoundingBox() -> EDA_TEXT::GetTextBox()
//   insert-time cache: the field box is first measured when the symbol
//   is appended to the screen during parsing, with the shown text
//   resolvable at that moment (own exclusion/DNP flags, own field
//   texts, pin names; no connections yet, no screen title block yet),
//   and the cache (keyed by draw position) is reused afterwards.
// parity_status: partial
// local_kind: upstream-native
// divergence: cross-reference tokens and schematic-level tokens
//   (TITLE/SHEETNAME/FILENAME/PROJECTNAME/#) stay literal, matching
//   the parse-time state only approximately (upstream resolves
//   cross-references to already-parsed symbols, still with no
//   connection); PIN_BASE_NAME/PIN_ALT_LIST stay literal
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn insert_time_field_text(symbol: &Symbol, text: &str) -> String {
    crate::loader::resolve_text_variables(
        text,
        &|token| insert_time_token(symbol, token),
        0,
    )
}

fn insert_time_token(symbol: &Symbol, token: &str) -> Option<String> {
    let base = symbol.occurrence_base.as_deref();
    let in_bom = base.map_or(symbol.in_bom, |base| base.in_bom);
    let on_board = base.map_or(symbol.on_board, |base| base.on_board);
    let excluded_from_sim =
        base.map_or(symbol.excluded_from_sim, |base| base.excluded_from_sim);
    let dnp = base.map_or(symbol.dnp, |base| base.dnp);

    match token {
        "EXCLUDE_FROM_BOM" => {
            return Some(if in_bom {
                String::new()
            } else {
                "Excluded from BOM".to_string()
            });
        }
        "EXCLUDE_FROM_BOARD" => {
            return Some(if on_board {
                String::new()
            } else {
                "Excluded from board".to_string()
            });
        }
        "EXCLUDE_FROM_SIM" => {
            return Some(if excluded_from_sim {
                "Excluded from simulation".to_string()
            } else {
                String::new()
            });
        }
        "DNP" => {
            return Some(if dnp {
                "DNP".to_string()
            } else {
                String::new()
            });
        }
        "UNIT" => {
            let unit = base
                .and_then(|base| base.unit)
                .or(symbol.unit)
                .unwrap_or(1);
            return Some(crate::model::letter_sub_reference(unit, 'A'));
        }
        "REFERENCE" => {
            return Some(
                symbol
                    .properties
                    .iter()
                    .find(|property| {
                        property.kind == crate::model::PropertyKind::SymbolReference
                    })
                    .map(|property| property.value.clone())
                    .unwrap_or_default(),
            );
        }
        _ => {}
    }

    if token.starts_with("OP(") {
        // upstream: OP branch with no operating-point data yields "?"
        return Some("?".to_string());
    }

    if !token.contains(':') {
        if let Some((kind, pin_number)) =
            crate::loader::parse_symbol_pin_text_var(token)
        {
            let pin_exists = symbol
                .pins
                .iter()
                .any(|pin| pin.number == pin_number);
            return Some(match kind {
                crate::loader::SymbolPinTextVarKind::NetName
                | crate::loader::SymbolPinTextVarKind::ShortNetName
                | crate::loader::SymbolPinTextVarKind::NetClass => {
                    if pin_exists {
                        // no connection exists at parse-insert time
                        String::new()
                    } else {
                        format!("<Unresolved: pin {pin_number}>")
                    }
                }
                crate::loader::SymbolPinTextVarKind::PinName => symbol
                    .lib_symbol
                    .as_ref()
                    .and_then(|lib_symbol| {
                        lib_symbol
                            .units
                            .iter()
                            .flat_map(|unit| &unit.draw_items)
                            .find(|item| {
                                item.kind == "pin" && item.number.as_deref() == Some(pin_number)
                            })
                            .and_then(|item| item.name.clone())
                    })
                    .unwrap_or_default(),
            });
        }
    }

    // upstream: field-name loop (case-insensitive) resolves to the
    //   field's own raw text
    for property in &symbol.properties {
        if property
            .canonical_name(false)
            .eq_ignore_ascii_case(token)
        {
            return Some(property.value.clone());
        }
    }

    None
}

fn symbol_with_insert_time_field_texts(symbol: &Symbol) -> Symbol {
    let mut symbol = symbol.clone();
    let texts: Vec<String> = symbol
        .properties
        .iter()
        .map(|property| insert_time_field_text(&symbol, &property.value.clone()))
        .collect();
    for (property, text) in symbol.properties.iter_mut().zip(texts) {
        property.value = text;
    }
    symbol
}

// upstream: SCH_SYMBOL::GetBoundingBox() over the insert-time field
//   boxes (see insert_time_field_text), used by rule-area refresh
// parity_status: partial
// local_kind: upstream-native
// divergence: insert-time resolution is approximated from the loaded
//   symbol state (see insert_time_token); symbol_bounds_from_body
//   re-applies the same resolution, which is idempotent for already
//   resolved texts
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(crate) fn symbol_bounding_box_iu_live(
    symbol: &Symbol,
    unit: i32,
) -> Option<([i32; 2], [i32; 2])> {
    let symbol = symbol_with_insert_time_field_texts(symbol);
    let bounds = symbol_bounds_with_unit(&symbol, false, Some(unit))?;
    let (min_x, min_y, max_x, max_y) = bounds.integer_edges();
    Some(([min_x, min_y], [max_x, max_y]))
}

// upstream: SCH_SHEET::GetBoundingBox() (body box merged with every field box)
// parity_status: partial
// local_kind: upstream-native
// divergence: reduced mm Bounds projection rounded to IU edges
// local_only_reason: none
// replaced_by: none
// remove_when: none
#[allow(dead_code)]
pub(crate) fn sheet_bounding_box_iu(
    sheet: &crate::model::Sheet,
) -> Option<([i32; 2], [i32; 2])> {
    let bounds = sheet_bounds(sheet)?;
    let (min_x, min_y, max_x, max_y) = bounds.integer_edges();
    Some(([min_x, min_y], [max_x, max_y]))
}

// upstream: SCH_SHEET::ResolveTextVar (sch_sheet.cpp) at parse-insert
//   time — own EXCLUDE_FROM_*/DNP flags, own field-name tokens, and
//   "#" (page numbers are not assigned yet); the title-block branch is
//   explicitly skipped during load, so schematic-level tokens stay
//   literal in the insert-time SCH_FIELD::GetBoundingBox cache
// parity_status: partial
// local_kind: upstream-native
// divergence: PROJECTNAME/FILENAME/SHEETPATH/## and cross-reference
//   tokens stay literal (no project/hierarchy context at this layer;
//   upstream resolves them from the partially built schematic)
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn insert_time_sheet_field_text(
    sheet: &crate::model::Sheet,
    text: &str,
) -> String {
    crate::loader::resolve_text_variables(
        text,
        &|token| {
            let base = sheet.occurrence_base.as_deref();
            let in_bom = base.map_or(sheet.in_bom, |base| base.in_bom);
            let on_board = base.map_or(sheet.on_board, |base| base.on_board);
            let excluded_from_sim =
                base.map_or(sheet.excluded_from_sim, |base| base.excluded_from_sim);
            let dnp = base.map_or(sheet.dnp, |base| base.dnp);
            match token {
                "EXCLUDE_FROM_BOM" => {
                    return Some(if in_bom {
                        String::new()
                    } else {
                        "Excluded from BOM".to_string()
                    });
                }
                "EXCLUDE_FROM_BOARD" => {
                    return Some(if on_board {
                        String::new()
                    } else {
                        "Excluded from board".to_string()
                    });
                }
                "EXCLUDE_FROM_SIM" => {
                    return Some(if excluded_from_sim {
                        "Excluded from simulation".to_string()
                    } else {
                        String::new()
                    });
                }
                "DNP" => {
                    return Some(if dnp {
                        "DNP".to_string()
                    } else {
                        String::new()
                    });
                }
                "#" => return Some(String::new()),
                _ => {}
            }
            for property in &sheet.properties {
                let field_name = if property.kind.is_mandatory() {
                    property.canonical_name(false).to_ascii_uppercase()
                } else {
                    property.key.clone()
                };
                if token == field_name {
                    return Some(property.value.clone());
                }
            }
            None
        },
        0,
    )
}

fn sheet_with_insert_time_field_texts(sheet: &crate::model::Sheet) -> crate::model::Sheet {
    let mut sheet = sheet.clone();
    let texts: Vec<String> = sheet
        .properties
        .iter()
        .map(|property| insert_time_sheet_field_text(&sheet, &property.value.clone()))
        .collect();
    for (property, text) in sheet.properties.iter_mut().zip(texts) {
        property.value = text;
    }
    sheet
}

// upstream: SCH_SHEET::GetBoundingBox() over insert-time field boxes
//   (see insert_time_sheet_field_text), used by rule-area refresh
// parity_status: partial
// local_kind: upstream-native
// divergence: insert-time resolution approximated from the loaded
//   sheet state; the initial R-tree index bounds keep the raw-text
//   projection (sheet_bounding_box_iu)
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(crate) fn sheet_bounding_box_iu_live(
    sheet: &crate::model::Sheet,
) -> Option<([i32; 2], [i32; 2])> {
    let sheet = sheet_with_insert_time_field_texts(sheet);
    let bounds = sheet_bounds(&sheet)?;
    let (min_x, min_y, max_x, max_y) = bounds.integer_edges();
    Some(([min_x, min_y], [max_x, max_y]))
}

fn symbol_bounds_with_unit(
    symbol: &Symbol,
    restore_file_values: bool,
    unit_override: Option<i32>,
) -> Option<Bounds> {
    let restored;
    let symbol = if restore_file_values {
        restored = symbol_with_file_field_values(symbol);
        &restored
    } else {
        symbol
    };
    let mut bounds: Option<Bounds> = None;
    let unit = unit_override.unwrap_or_else(|| symbol.unit.unwrap_or(1));
    let body_style = symbol.body_style.unwrap_or(1);
    if let Some(lib_symbol) = &symbol.lib_symbol {
        for item in lib_symbol.units.iter().flat_map(|unit| &unit.draw_items) {
            if item.is_private
                || item.kind == "field"
                || (item.unit_number > 0 && unit > 0 && item.unit_number != unit)
                || (item.body_style > 0 && body_style > 0 && item.body_style != body_style)
            {
                continue;
            }
            if item.kind == "pin" && !item.visible {
                continue;
            }
            if let Some(item_bounds) = lib_draw_bounds(item) {
                // LIB_SYMBOL::GetBodyBoundingBox merges BOX2I results from each
                // drawing item. Round each item's box to internal units before
                // that union; retaining fractional millimeters across items can
                // shift an edge when the final symbol box is converted later.
                let item_bounds = integerized_bounds(item_bounds);
                match &mut bounds {
                    Some(bounds) => bounds.merge(item_bounds),
                    None => bounds = Some(item_bounds),
                }
            }
        }
    }

    symbol_bounds_from_body(&symbol, bounds.unwrap_or_else(|| Bounds::point([0.0, 0.0])))
}

fn symbol_initial_bounds(symbol: &Symbol) -> Option<Bounds> {
    let symbol = symbol_with_file_field_values(symbol);
    // LIB_SYMBOL::GetDummy() is documented upstream as a 400 mil square with
    // the text "??". That text remains inside the square at its 150 mil size.
    symbol_bounds_from_body(
        &symbol,
        Bounds {
            min_x: -5.08,
            min_y: -5.08,
            max_x: 5.08,
            max_y: 5.08,
        },
    )
}

fn symbol_with_file_field_values(symbol: &Symbol) -> Symbol {
    let mut symbol = symbol.clone();
    // upstream: the initial EE_RTREE insert and both
    //   UpdateLocalLibSymbolLinks passes measure field boxes from
    //   the parse-time field set (insert-time EDA_TEXT cache),
    //   before loader instance application and sim migration
    //   rewrite or remove fields such as Spice_Model
    if let Some(base) = &symbol.parse_time_state {
        symbol.unit = base.unit;
        symbol.properties.clone_from(&base.properties);
        return symbol;
    }
    if let Some(base) = &symbol.occurrence_base {
        // The screen R-tree is built during parsing, before the loader applies
        // selected-sheet occurrence and variant state. Restore the captured
        // load-time unit and field set so later occurrence-only changes cannot
        // alter the geometry used to reproduce that original index.
        symbol.unit = base.unit;
        symbol.properties.clone_from(&base.properties);
    }
    for property in &mut symbol.properties {
        if let Some(base_value) = property.base_value.as_ref() {
            property.value.clone_from(base_value);
        }
    }
    symbol
}

fn symbol_bounds_from_body(symbol: &Symbol, mut bounds: Bounds) -> Option<Bounds> {
    // upstream: SCH_FIELD::GetBoundingBox() -> EDA_TEXT::GetTextBox()
    //   insert-time cache (see insert_time_field_text): the box is
    //   measured with the shown text resolvable when the symbol is
    //   appended during parsing and reused by later index passes, so
    //   R-tree rects carry insert-time field texts, not raw values
    let insert_time_symbol = symbol_with_insert_time_field_texts(symbol);
    let symbol = &insert_time_symbol;
    bounds = transform_symbol_bounds(bounds, symbol);
    bounds.min_x += symbol.at[0];
    bounds.max_x += symbol.at[0];
    bounds.min_y += symbol.at[1];
    bounds.max_y += symbol.at[1];

    for property in &symbol.properties {
        if !property.visible {
            continue;
        }
        if let Some(at) = property.at {
            // SCH_FIELD::SetPosition stores the serialized sheet position in
            // symbol-local coordinates by applying the inverse parent
            // transform. GetBoundingBox then builds the text box there and
            // applies the symbol transform to its two corners. Recreate that
            // order explicitly; transforming a box built at the serialized
            // sheet position applies the parent rotation to the wrong pivot.
            let mut relative = [at[0] - symbol.at[0], at[1] - symbol.at[1]];
            relative = rotate(relative, symbol.angle);
            match symbol.mirror {
                Some(MirrorAxis::X) => relative[1] = -relative[1],
                Some(MirrorAxis::Y) => relative[0] = -relative[0],
                None => {}
            }
            let local_at = [symbol.at[0] + relative[0], symbol.at[1] + relative[1]];
            if let Some(local_field) = property_bounds_at(property, local_at) {
                let field = transform_field_bounds(
                    Bounds {
                        min_x: local_field.min_x - symbol.at[0],
                        min_y: local_field.min_y - symbol.at[1],
                        max_x: local_field.max_x - symbol.at[0],
                        max_y: local_field.max_y - symbol.at[1],
                    },
                    symbol,
                );
                bounds.merge(Bounds {
                    min_x: field.min_x + symbol.at[0],
                    min_y: field.min_y + symbol.at[1],
                    max_x: field.max_x + symbol.at[0],
                    max_y: field.max_y + symbol.at[1],
                });
            }
        }
    }
    Some(bounds)
}

// upstream: LIB_SYMBOL::GetBodyBoundingBox() -> SCH_SHAPE::GetBoundingBox()
// parity_status: partial
// local_kind: local-only-transitional
// divergence: old-version three-point arc normalization and text/font bounds remain reduced
//   projections
// local_only_reason: projects library drawing bounds into the parsed symbol body
// replaced_by: native LIB_SYMBOL::GetBodyBoundingBox during screen indexing
// remove_when: symbol bounds are indexed from native library symbol objects
fn lib_draw_bounds(item: &LibDrawItem) -> Option<Bounds> {
    let stroke = stroke_width(item.stroke.as_ref()) * 0.5;
    let shape_stroke = shape_bbox_stroke_margin(stroke_width(item.stroke.as_ref()));
    match item.kind.as_str() {
        "circle" => {
            let center = item.at.or_else(|| item.points.first().copied())?;
            let radius = item.radius.unwrap_or(0.0);
            Bounds::from_points([
                [center[0] - radius, center[1] - radius],
                [center[0] + radius, center[1] + radius],
            ])
            .map(|bounds| bounds.inflate(shape_stroke))
        }
        "arc" => {
            let filled = item
                .fill
                .as_ref()
                .is_some_and(fill_contributes_to_arc_bounds);
            let bounds = item
                .arc_center
                .and_then(|center| arc_bounds_from_center(&item.points, center, filled))
                .or_else(|| arc_bounds_from_three_points(&item.points, filled))
                .or_else(|| Bounds::from_points(item.points.iter().copied()));
            bounds.map(|bounds| bounds.inflate(shape_stroke))
        }
        "rectangle" => {
            // The parser stores only the start corner in `points`; the end
            // corner lives in `end` (parse_symbol_rectangle / legacy 'S').
            // SCH_SHAPE::GetBoundingBox unions both corners before the
            // half-stroke inflation, so omitting `end` collapses the box to
            // a single inflated point.
            let mut corners = item.points.clone();
            if let Some(end) = item.end {
                corners.push(end);
            }
            Bounds::from_points(corners.iter().copied()).map(|bounds| bounds.inflate(shape_stroke))
        }
        "polyline" | "bezier" => Bounds::from_points(item.points.iter().copied())
            .map(|bounds| bounds.inflate(shape_stroke)),
        "pin" => {
            let at = item.at?;
            // Library pin coordinates and their serialized orientation use
            // opposite Y directions; mirror the angle after parsing the
            // coordinate so the pin line extends toward the symbol body.
            let angle = -item.angle.unwrap_or(0.0).to_radians();
            let length = item.length.unwrap_or(0.0);
            let end = [at[0] + length * angle.cos(), at[1] + length * angle.sin()];
            // LIB_SYMBOL::GetBodyBoundingBox asks for the pin box without names
            // or numbers. PIN_LAYOUT_CACHE still includes the pin's graphic
            // decoration at the pin endpoint and the dangling-marker circle at
            // its root, then adds a one-IU safety border.
            Bounds::from_points([at, end]).map(|mut bounds| {
                if let Some(decoration) = pin_decoration_bounds(item, at, length, angle) {
                    bounds.merge(decoration);
                }
                if !matches!(item.electrical_type.as_deref(), Some("no_connect" | "free")) {
                    let radius = 0.381;
                    bounds.merge(Bounds {
                        min_x: at[0] - radius,
                        min_y: at[1] - radius,
                        max_x: at[0] + radius,
                        max_y: at[1] + radius,
                    });
                }
                bounds.inflate(1.0 / IU_PER_MM)
            })
        }
        "text" | "text_box" => {
            let at = item.at?;
            text_bounds(
                at,
                item.text.as_deref().unwrap_or_default(),
                item.effects.as_ref(),
                item.visible,
            )
            .map(|bounds| bounds.inflate(stroke))
        }
        _ => Bounds::from_points(item.points.iter().copied())
            .map(|bounds| bounds.inflate(shape_stroke)),
    }
}

// upstream: PIN_LAYOUT_CACHE::getUntransformedDecorationBox and SCH_PIN::GetBoundingBox
// parity_status: partial
// local_kind: upstream-native
// divergence: reduced pin graphic support; dimensions are converted from KiCad IU to model mm
fn pin_decoration_bounds(
    item: &LibDrawItem,
    at: [f64; 2],
    length: f64,
    angle: f64,
) -> Option<Bounds> {
    let shape = item.graphic_shape.as_deref().unwrap_or("line");
    let number_size = item
        .number_effects
        .as_ref()
        .and_then(|effects| effects.font_size)
        .map(|size| ki_round(size[1] * IU_PER_MM))
        .unwrap_or_else(|| ki_round(1.27 * IU_PER_MM));
    let name_size = item
        .name_effects
        .as_ref()
        .and_then(|effects| effects.font_size)
        .map(|size| ki_round(size[1] * IU_PER_MM))
        .unwrap_or_else(|| ki_round(1.27 * IU_PER_MM));
    // PIN_LAYOUT_CACHE uses GetNumberTextSize()/2 for external decorations and
    // GetNameTextSize()/2 (falling back to the number size) for clock marks.
    let external = f64::from(number_size / 2) / IU_PER_MM;
    let internal = f64::from(if name_size != 0 {
        name_size / 2
    } else {
        number_size / 2
    }) / IU_PER_MM;
    let local_bounds = match shape {
        "inverted" => Some(Bounds {
            min_x: length - 2.0 * external,
            min_y: -external,
            max_x: length,
            max_y: external,
        }),
        "clock" => Some(Bounds {
            min_x: length,
            min_y: -internal,
            max_x: length + internal,
            max_y: internal,
        }),
        "inverted_clock" => {
            let mut bounds = Bounds {
                min_x: length - 2.0 * external,
                min_y: -external,
                max_x: length,
                max_y: external,
            };
            bounds.merge(Bounds {
                min_x: length,
                min_y: -internal,
                max_x: length + internal,
                max_y: internal,
            });
            Some(bounds)
        }
        "input_low" => Some(Bounds {
            min_x: length - 2.0 * external,
            min_y: -2.0 * external,
            max_x: length,
            max_y: 0.0,
        }),
        "clock_low" | "edge_clock_high" => {
            let mut bounds = Bounds {
                min_x: length - 2.0 * external,
                min_y: -2.0 * external,
                max_x: length,
                max_y: 0.0,
            };
            bounds.merge(Bounds {
                min_x: length,
                min_y: -internal,
                max_x: length + internal,
                max_y: internal,
            });
            Some(bounds)
        }
        "non_logic" => Some(Bounds {
            min_x: length - external,
            min_y: -external,
            max_x: length + external,
            max_y: external,
        }),
        // OUTPUT_LOW is drawn by the pin painter but is intentionally omitted
        // from PIN_LAYOUT_CACHE::getUntransformedDecorationBox().
        "line" | "output_low" => None,
        _ => None,
    }?;

    let transform = |point: [f64; 2]| {
        let relative = [point[0] - length, point[1]];
        let rotated = rotate(relative, angle.to_degrees());
        [
            at[0] + length * angle.cos() + rotated[0],
            at[1] + length * angle.sin() + rotated[1],
        ]
    };
    Bounds::from_points([
        transform([local_bounds.min_x, local_bounds.min_y]),
        transform([local_bounds.max_x, local_bounds.max_y]),
    ])
}

fn transform_symbol_bounds(bounds: Bounds, symbol: &Symbol) -> Bounds {
    // upstream: TRANSFORM::TransformCoordinate applies R(angle) after mirror
    // (incremental composition new = old * temp); KiCad RotatePoint(+angle)
    // matches the rotation matrix for quarter turns
    transform_bounds_ius(bounds, |mut point| {
        match symbol.mirror {
            Some(MirrorAxis::X) => point[1] = -point[1],
            Some(MirrorAxis::Y) => point[0] = -point[0],
            None => {}
        }
        rotate_iupoint(point, symbol.angle)
    })
}

fn transform_field_bounds(bounds: Bounds, symbol: &Symbol) -> Bounds {
    // upstream: TRANSFORM::TransformCoordinate applies the symbol matrix
    // (mirror composed inside rotation: new = old * temp incremental order
    // gives R(angle) after M) to origin-relative field corners
    transform_bounds_ius(bounds, |mut point| {
        match symbol.mirror {
            Some(MirrorAxis::X) => point[1] = -point[1],
            Some(MirrorAxis::Y) => point[0] = -point[0],
            None => {}
        }
        rotate_iupoint(point, symbol.angle)
    })
}

fn transform_bounds(bounds: Bounds, transform: impl Fn([f64; 2]) -> [f64; 2]) -> Bounds {
    Bounds::from_points([
        transform([bounds.min_x, bounds.min_y]),
        transform([bounds.min_x, bounds.max_y]),
        transform([bounds.max_x, bounds.min_y]),
        transform([bounds.max_x, bounds.max_y]),
    ])
    .unwrap_or(bounds)
}

fn rotate_box_corners(bounds: Bounds, origin: [f64; 2], angle: f64) -> Bounds {
    let rotate_corner = |point: [f64; 2]| {
        let relative = [point[0] - origin[0], point[1] - origin[1]];
        let rotated = rotate(relative, angle);
        [origin[0] + rotated[0], origin[1] + rotated[1]]
    };
    Bounds::from_points([
        rotate_corner([bounds.min_x, bounds.min_y]),
        rotate_corner([bounds.max_x, bounds.max_y]),
    ])
    .unwrap_or(bounds)
}

fn rotate(point: [f64; 2], angle: f64) -> [f64; 2] {
    let quarter_turn = angle.rem_euclid(360.0);
    if quarter_turn == 0.0 {
        return point;
    }
    if quarter_turn == 90.0 {
        return [-point[1], point[0]];
    }
    if quarter_turn == 180.0 {
        return [-point[0], -point[1]];
    }
    if quarter_turn == 270.0 {
        return [point[1], -point[0]];
    }

    let (sin, cos) = angle.to_radians().sin_cos();
    [
        point[0] * cos - point[1] * sin,
        point[0] * sin + point[1] * cos,
    ]
}

fn rotate_iupoint_about(point: [f64; 2], center: [f64; 2], angle: f64) -> [f64; 2] {
    let point = [
        ki_round(point[0] * IU_PER_MM),
        ki_round(point[1] * IU_PER_MM),
    ];
    let center = [
        ki_round(center[0] * IU_PER_MM),
        ki_round(center[1] * IU_PER_MM),
    ];
    let relative = [point[0] - center[0], point[1] - center[1]];
    let rotated = rotate_iupoint(relative, angle);
    [
        f64::from(rotated[0] + center[0]) / IU_PER_MM,
        f64::from(rotated[1] + center[1]) / IU_PER_MM,
    ]
}

fn rotate_iupoint(point: [i32; 2], angle: f64) -> [i32; 2] {
    let angle = angle.rem_euclid(360.0);
    if angle == 0.0 {
        return point;
    }
    if angle == 90.0 {
        return [point[1], -point[0]];
    }
    if angle == 180.0 {
        return [-point[0], -point[1]];
    }
    if angle == 270.0 {
        return [-point[1], point[0]];
    }
    let (sin, cos) = angle.to_radians().sin_cos();
    [
        ki_round(f64::from(point[1]) * sin + f64::from(point[0]) * cos),
        ki_round(f64::from(point[1]) * cos - f64::from(point[0]) * sin),
    ]
}

fn transform_bounds_ius(bounds: Bounds, transform: impl Fn([i32; 2]) -> [i32; 2]) -> Bounds {
    Bounds::from_points(
        [
            [bounds.min_x, bounds.min_y],
            [bounds.min_x, bounds.max_y],
            [bounds.max_x, bounds.min_y],
            [bounds.max_x, bounds.max_y],
        ]
        .map(|point| {
            let point = [
                ki_round(point[0] * IU_PER_MM),
                ki_round(point[1] * IU_PER_MM),
            ];
            let transformed = transform(point);
            [
                f64::from(transformed[0]) / IU_PER_MM,
                f64::from(transformed[1]) / IU_PER_MM,
            ]
        }),
    )
    .unwrap_or(bounds)
}

fn sheet_bounds(sheet: &crate::model::Sheet) -> Option<Bounds> {
    // SCH_SHEET::GetBodyBoundingBox uses the sheet border width when set,
    // otherwise the schematic default line width (6 mil in the QA projects).
    let line_width = if sheet.border_width > 0.0 {
        sheet.border_width
    } else {
        0.1524
    };
    let mut bounds = Bounds::from_points([
        sheet.at,
        [sheet.at[0] + sheet.size[0], sheet.at[1] + sheet.size[1]],
    ])?
    .inflate(line_width * 0.5);
    for property in &sheet.properties {
        // SCH_SHEET::GetBoundingBox merges every sheet field, including hidden ones.
        if let Some(field) = property_bounds(property) {
            bounds.merge(field);
        }
    }
    Some(bounds)
}

fn table_bounds(table: &crate::model::Table) -> Option<Bounds> {
    let first = table.cells.first()?;
    let last = table.cells.last()?;
    let mut bounds = Bounds::from_points([first.at, first.end])?;
    if let Some(last_bounds) = Bounds::from_points([last.at, last.end]) {
        bounds.merge(last_bounds);
    }
    Some(bounds)
}

#[cfg(test)]
mod table_bounds_tests {
    use super::table_bounds;
    use crate::model::{Table, TableCell};

    #[test]
    fn table_bounds_match_kicad_first_and_last_cell_union() {
        let mut table = Table::new(0.1524);
        let mut first = TableCell::new();
        first.at = [0.0, 0.0];
        first.end = [5.0, 5.0];
        let mut interior = TableCell::new();
        interior.at = [100.0, 100.0];
        interior.end = [110.0, 110.0];
        let mut last = TableCell::new();
        last.at = [10.0, 0.0];
        last.end = [15.0, 5.0];
        table.cells = vec![first, interior, last];

        let bounds = table_bounds(&table).expect("nonempty table bounds");
        assert_eq!(bounds.min_x, 0.0);
        assert_eq!(bounds.min_y, 0.0);
        assert_eq!(bounds.max_x, 15.0);
        assert_eq!(bounds.max_y, 5.0);
    }
}

#[cfg(test)]
mod field_bounds_tests {
    use super::{IU_PER_MM, ki_round, property_bounds_at, shown_property_name, text_bounds};
    use crate::model::{Property, PropertyKind, TextEffects, TextHJustify};

    #[test]
    fn shown_field_name_contributes_to_schematic_field_bounds() {
        let mut property = Property::new(PropertyKind::SymbolValue, String::new());
        property.effects = Some(TextEffects::default());

        let value_only = property_bounds_at(&property, [0.0, 0.0]).expect("value bounds");
        property.show_name = true;
        let shown = property_bounds_at(&property, [0.0, 0.0]).expect("shown field bounds");
        let upstream_text = text_bounds([0.0, 0.0], "Value: ", property.effects.as_ref(), true)
            .expect("shown field text bounds");

        assert!(shown.max_x - shown.min_x > value_only.max_x - value_only.min_x);
        assert_eq!(
            shown.max_x - shown.min_x,
            upstream_text.max_x - upstream_text.min_x
        );
    }

    #[test]
    fn generated_field_name_prefix_uses_kicad_display_token() {
        assert_eq!(shown_property_name("${DNP}"), "DNP");
        assert_eq!(
            shown_property_name("${EXCLUDE_FROM_BOM}"),
            "EXCLUDE_FROM_BOM"
        );
        assert_eq!(shown_property_name("${invalid-name}"), "${invalid-name}");
    }

    #[test]
    fn italic_center_and_right_justification_match_eda_text_box_offset() {
        let mut effects = TextEffects {
            font_size: Some([1.27, 1.27]),
            italic: true,
            ..TextEffects::default()
        };

        for justify in [TextHJustify::Center, TextHJustify::Right] {
            effects.h_justify = justify;
            let bounds =
                text_bounds([0.0, 0.0], "R", Some(&effects), true).expect("visible text bounds");
            let width = ki_round((bounds.max_x - bounds.min_x) * IU_PER_MM);
            let italic_offset = ki_round(12_700.0 / 8.0);
            let expected_left = match justify {
                TextHJustify::Center => -((width - italic_offset) / 2),
                TextHJustify::Right => -(width - italic_offset),
                TextHJustify::Left => unreachable!(),
            };

            assert_eq!(ki_round(bounds.min_x * IU_PER_MM), expected_left);
            assert_eq!(ki_round(bounds.max_x * IU_PER_MM), expected_left + width);
        }
    }
}

#[cfg(test)]
mod integer_transform_tests {
    use super::{rotate_iupoint, rotate_iupoint_about};

    #[test]
    fn rotate_point_matches_kicad_integer_ius_rounding() {
        assert_eq!(rotate_iupoint([10_000, 0], 45.0), [7_071, -7_071]);
        assert_eq!(
            rotate_iupoint_about([1.0, 0.0], [1.0, 1.0], 90.0),
            [0.0, 1.0]
        );
    }
}

#[cfg(test)]
mod rtree_type_axis_tests {
    use super::{
        arc_bounds_from_center, derived_label_spin, index_pen_width, indexed_item_rect,
        label_bounds, legacy_library_arc_adjustment_mm, lib_draw_bounds, pin_decoration_bounds,
        Rect, ScreenRTree,
    };
    use crate::model::{
        BusEntry, Fill, FillType, Group, Junction, Label, LabelKind, LabelSpin, LibDrawItem,
        Line, LineKind, NoConnect, SchItem, Shape, ShapeKind, Sheet, Stroke, TextEffects,
        TextHJustify,
    };

    // upstream: RTree::Iterator::FindNextData over a split tree must yield
    // the same data, in the same order, as a depth-first overlap walk for
    // a type-filtered query (EE_TYPE OfType rect)
    #[test]
    fn upstream_iterator_matches_dfs_overlap_on_split_tree() {
        let mut tree = ScreenRTree::default();
        for index in 0..64usize {
            let item_type = if index % 3 == 0 { 55 } else { 60 };
            let x = (index as i32) * 10_000;
            tree.insert(
                Rect {
                    min: [item_type, x, index as i32 * 100],
                    max: [item_type, x + 5_000, index as i32 * 100 + 5_000],
                },
                index,
            );
        }
        let query = Rect {
            min: [55, i32::MIN, i32::MIN],
            max: [55, i32::MAX, i32::MAX],
        };
        let upstream = tree.overlapping_upstream(query);
        let dfs = tree.overlapping(query);
        assert_eq!(upstream, dfs);
        assert_eq!(upstream.len(), 22);
    }

    #[test]
    fn indexed_type_axis_matches_kicad_item_types_and_group_append_box() {
        let directive = SchItem::Label(Label::new(LabelKind::Directive, "rule".to_string()));
        let group = SchItem::Group(Group {
            name: None,
            uuid: None,
            lib_id: None,
            members: Vec::new(),
        });

        let directive_rect = indexed_item_rect(&directive, false);
        assert_eq!(directive_rect.min[0], 68); // SCH_DIRECTIVE_LABEL_T

        let group_rect = indexed_item_rect(&group, false);
        assert_eq!(group_rect.min[0], 70); // SCH_GROUP_T
        assert_eq!(group_rect.min[1..], [-2_540, -2_540]);
        assert_eq!(group_rect.max[1..], [2_540, 2_540]);
    }

    #[test]
    fn line_index_bounds_match_integer_kicad_bbox_then_full_pen_inflate() {
        let mut line = Line::new(LineKind::Wire);
        line.points = vec![[5.0, 2.0], [1.234567, 2.0]];
        let mut stroke = Stroke::new();
        stroke.width = Some(0.152401);
        line.stroke = Some(stroke);

        let rect = indexed_item_rect(&SchItem::Wire(line), false);

        assert_eq!(rect.min, [60, 10_060, 17_714]);
        assert_eq!(rect.max, [60, 52_287, 22_287]);
    }

    #[test]
    fn no_connect_index_bounds_use_default_line_width_pen() {
        // upstream: SCH_NO_CONNECT::GetPenWidth() returns the schematic
        // m_DefaultLineWidth (1524 IU) once the screen is attached during
        // CLI load; delta = (1524 + 12192) / 2 = 6858, plus the full pen
        // EE_RTREE inflation = 8382 IU half-width. Verified against native
        // EE_RTREE rectangles captured under LLDB on complex_hierarchy_shared.
        let mut no_connect = NoConnect::new();
        no_connect.at = [1.234567, 2.0];

        let rect = indexed_item_rect(&SchItem::NoConnect(no_connect), false);

        assert_eq!(rect.min, [57, 3_964, 11_618]);
        assert_eq!(rect.max, [57, 20_728, 28_382]);
    }

    #[test]
    fn sheet_index_pen_width_uses_set_border_width() {
        // upstream: SCH_SHEET::GetPenWidth() returns a set border width even
        // when sub-mil (fixture sheet stroke is 0.0006 mm = 6 IU), otherwise
        // the schematic default line width.
        let mut sheet = Sheet::new();
        sheet.border_width = 0.0006;
        assert_eq!(index_pen_width(&SchItem::Sheet(sheet)), 0.0006);

        let sheet = Sheet::new();
        assert_eq!(index_pen_width(&SchItem::Sheet(sheet)), 0.1524);
    }

    #[test]
    fn hier_label_spin_derives_from_angle_and_justify() {
        // upstream: SCH_LABEL_BASE::GetSpinStyle() — horizontal + right
        // justify is LEFT (the stored spin from the normalized angle alone
        // would say RIGHT for a serialized 180-degree label).
        let mut label = Label::new(LabelKind::Hierarchical, "IN".to_string());
        label.at = [127.0, 72.39];
        label.angle = 0.0;
        label.effects = Some(TextEffects {
            font_size: Some([1.27, 1.27]),
            h_justify: TextHJustify::Right,
            ..TextEffects::default()
        });
        assert_eq!(derived_label_spin(&label), LabelSpin::Left);

        label.angle = 90.0;
        assert_eq!(derived_label_spin(&label), LabelSpin::Bottom);
    }

    #[test]
    fn label_bounds_use_project_text_offset_ratio() {
        // upstream: SCH_LABEL::GetBodyBoundingBox() offsets by
        // SCH_TEXT::GetTextOffset() = KiROUND(ratio * size.y) with the
        // project drawing.text_offset_ratio (0.3 in complex_hierarchy_shared).
        let mut label = Label::new(LabelKind::Local, "PIEZO_OUT".to_string());
        label.at = [254.0, 109.22];
        label.effects = Some(TextEffects {
            font_size: Some([1.524, 1.524]),
            ..TextEffects::default()
        });
        let at_default = label_bounds(&label, 0.15).expect("label bounds");
        let at_project = label_bounds(&label, 0.3).expect("label bounds");
        let shift_iu = (at_default.min_y - at_project.min_y) * 10_000.0;
        assert_eq!(shift_iu.round() as i32, 2_286);
    }

    #[test]
    fn image_index_bounds_use_upstream_origin_centered_bitmap_box() {
        // upstream: BITMAP_BASE::GetBoundingBox() inflates a default
        //   BOX2I at the origin by GetSize()/2 (position not applied)
        let mut image = crate::model::Image::new();
        image.at = [10.0, 20.0];
        let rect = indexed_item_rect(&SchItem::Image(image.clone()), false);
        assert_eq!(rect.min, [61, 0, 0]);
        assert_eq!(rect.max, [61, 0, 0]);

        // 1x1 PNG at scale 1.0, 300 PPI default pixel size:
        //   size = round(1 * 254000/300) = 847 IU, half = 423
        image.data = Some(
            "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC"
                .to_string(),
        );
        let rect = indexed_item_rect(&SchItem::Image(image), false);
        assert_eq!(rect.min, [61, -423, -423]);
        assert_eq!(rect.max, [61, 423, 423]);
    }

    #[test]
    fn junction_index_bounds_truncate_odd_iu_diameter_like_kicad() {
        let mut junction = Junction::new();
        junction.at = [1.2345, -2.0];
        junction.diameter = Some(0.0003);

        let rect = indexed_item_rect(&SchItem::Junction(junction), false);

        assert_eq!(rect.min, [56, 12_344, -20_001]);
        assert_eq!(rect.max, [56, 12_346, -19_999]);
    }

    #[test]
    fn bus_entry_index_bounds_use_integer_height_width_and_pen_order() {
        let mut entry = BusEntry::new();
        entry.at = [1.234567, 2.0];
        entry.size = [3.000001, 4.000003];

        let rect = indexed_item_rect(&SchItem::BusEntry(entry), false);

        assert_eq!(rect.min, [58, 10_059, 17_713]);
        assert_eq!(rect.max, [58, 44_633, 62_287]);
    }

    #[test]
    fn schematic_shape_bounds_include_integer_half_stroke_before_rtree_pen() {
        let mut shape = Shape::new(ShapeKind::Rectangle);
        shape.points = vec![[0.0, 0.0], [1.0, 1.0]];
        let mut stroke = Stroke::new();
        stroke.width = Some(0.0003);
        shape.stroke = Some(stroke);

        let rect = indexed_item_rect(&SchItem::Shape(shape), false);

        // 3 IU raw width adds 1 IU to SCH_SHAPE::GetBoundingBox(), then
        // EE_RTREE::insert adds the full 3 IU pen width.
        assert_eq!(rect.min, [50, -4, -4]);
        assert_eq!(rect.max, [50, 10_004, 10_004]);
    }

    #[test]
    fn library_shape_bounds_include_integer_half_stroke() {
        let mut shape = LibDrawItem::new("rectangle", 1, 1);
        shape.points = vec![[0.0, 0.0], [1.0, 1.0]];
        let mut stroke = Stroke::new();
        stroke.width = Some(0.0003);
        shape.stroke = Some(stroke);

        let bounds = lib_draw_bounds(&shape).expect("library rectangle bounds");

        assert_eq!(bounds.integer_edges(), (-1, -1, 10_001, 10_001));
    }

    #[test]
    fn library_rectangle_bounds_include_parser_end_corner() {
        // parse_symbol_rectangle stores the start in `points` and the end in
        // `end`; SCH_SHAPE::GetBoundingBox unions both corners. The R-body
        // rectangle from complex_hierarchy_shared: start (-1.016, 2.54),
        // end (1.016, -2.54), stroke 0.254 mm (half-stroke 1270 IU).
        let mut shape = LibDrawItem::new("rectangle", 0, 1);
        shape.points = vec![[-1.016, 2.54]];
        shape.end = Some([1.016, -2.54]);
        let mut stroke = Stroke::new();
        stroke.width = Some(0.254);
        shape.stroke = Some(stroke);

        let bounds = lib_draw_bounds(&shape).expect("library rectangle bounds");

        assert_eq!(bounds.integer_edges(), (-11_430, -26_670, 11_430, 26_670));
    }

    #[test]
    fn schematic_arc_bounds_include_swept_cardinal_extrema() {
        let mut shape = Shape::new(ShapeKind::Arc);
        shape.points = vec![[0.9848, 0.1736], [-1.0, 0.0], [0.0, -1.0]];

        let rect = indexed_item_rect(&SchItem::Shape(shape), false);

        assert_eq!(rect.min, [50, -10_000, -10_000]);
        assert_eq!(rect.max, [50, 9_848, 10_000]);
    }

    #[test]
    fn schematic_arc_bounds_swap_endpoints_when_midpoint_is_on_complementary_sweep() {
        let mut shape = Shape::new(ShapeKind::Arc);
        shape.points = vec![[1.0, 0.0], [0.0, -1.0], [0.0, 1.0]];

        let rect = indexed_item_rect(&SchItem::Shape(shape), false);

        assert_eq!(rect.min, [50, -10_000, -10_000]);
        assert_eq!(rect.max, [50, 10_000, 10_000]);
    }

    #[test]
    fn filled_schematic_arc_bounds_include_center() {
        let mut shape = Shape::new(ShapeKind::Arc);
        shape.points = vec![[0.9848, 0.1736], [0.866, 0.5], [0.6428, 0.766]];
        shape.has_fill = true;
        shape.fill = Some(Fill {
            fill_type: FillType::Background,
            color: None,
        });

        let rect = indexed_item_rect(&SchItem::Shape(shape), false);

        assert_eq!(rect.min, [50, 0, 0]);
        assert_eq!(rect.max, [50, 9_848, 7_660]);
    }

    #[test]
    fn legacy_library_arc_bounds_include_swept_cardinal_extrema() {
        // The serialized legacy order describes a 260-degree sweep. The parser
        // reverses it to the equivalent <=180-degree arc crossing angle zero.
        let legacy_points = [[0.0, 1.0], [0.9848, -0.1736]];
        let bounds = arc_bounds_from_center(&legacy_points, [0.0, 0.0], false)
            .expect("legacy library arc bounds");

        assert_eq!(bounds.integer_edges(), (0, -1_736, 10_000, 10_000));

        let mut arc = LibDrawItem::new("arc", 1, 1);
        arc.points = legacy_points.into();
        arc.arc_center = Some([0.0, 0.0]);
        let bounds = lib_draw_bounds(&arc).expect("library arc bounds");
        assert_eq!(bounds.integer_edges(), (0, -1_736, 10_000, 10_000));

        arc.points = vec![[0.9848, 0.1736], [-1.0, 0.0], [0.0, -1.0]];
        arc.arc_center = None;
        let bounds = lib_draw_bounds(&arc).expect("three-point library arc bounds");
        assert_eq!(bounds.integer_edges(), (-10_000, -10_000, 9_848, 10_000));
    }

    #[test]
    #[allow(clippy::approx_constant)]
    fn legacy_library_arc_adjustment_swaps_major_arc_to_complement() {
        // Start 90deg -> end 0deg sweeps 270deg CCW with the midpoint on the
        // major arc; upstream swaps the ends and recomputes the center, which
        // for a 90deg complement returns the true circle center.
        let (new_start, new_end, center) = legacy_library_arc_adjustment_mm(
            [0.0, 1.0],
            [-0.7071, -0.7071],
            [1.0, 0.0],
        )
        .expect("270deg legacy arc is adjusted");

        assert_eq!(new_start, [1.0, 0.0]);
        assert_eq!(new_end, [0.0, 1.0]);
        assert!(center[0].abs() < 0.0001 && center[1].abs() < 0.0001);
    }

    #[test]
    fn legacy_library_arc_adjustment_recomputes_semicircle_center_at_179_5_degrees() {
        // Exactly-180deg sweep: upstream keeps the endpoints (after the
        // SetArcGeometry midpoint test) and recomputes the center for a
        // 179.5deg arc, offsetting it ~44 IU from the chord midpoint.
        let (new_start, new_end, center) =
            legacy_library_arc_adjustment_mm([-1.0, 0.0], [0.0, 1.0], [1.0, 0.0])
                .expect("180deg legacy arc is adjusted");

        assert_eq!(new_start, [1.0, 0.0]);
        assert_eq!(new_end, [-1.0, 0.0]);
        assert_eq!(center[0], 0.0);
        assert!((center[1] + 0.0044).abs() < 0.0002);
    }

    #[test]
    #[allow(clippy::approx_constant)]
    fn legacy_library_arc_adjustment_leaves_minor_arc_untouched() {
        assert!(legacy_library_arc_adjustment_mm(
            [1.0, 0.0],
            [0.7071, 0.7071],
            [0.0, 1.0],
        )
        .is_none());
    }

    #[test]
    fn library_outline_fill_adds_arc_center() {
        let mut arc = LibDrawItem::new("arc", 1, 1);
        arc.points = vec![[0.6428, 0.766], [0.9848, 0.1736]];
        arc.arc_center = Some([0.0, 0.0]);
        arc.fill = Some(Fill {
            fill_type: FillType::Outline,
            color: None,
        });

        let bounds = lib_draw_bounds(&arc).expect("outline library arc bounds");

        assert_eq!(bounds.integer_edges(), (0, 0, 9_848, 7_660));
    }

    #[test]
    fn pin_decoration_font_size_is_converted_from_internal_units_to_mm() {
        let mut pin = LibDrawItem::new("pin", 1, 1);
        pin.graphic_shape = Some("inverted".to_string());
        pin.at = Some([0.0, 0.0]);
        pin.length = Some(6.35);

        let bounds = pin_decoration_bounds(&pin, [0.0, 0.0], 6.35, 0.0)
            .expect("inverted pin decoration bounds");
        assert_eq!(bounds.min_x, 5.08);
        assert_eq!(bounds.min_y, -0.635);
        assert_eq!(bounds.max_x, 6.35);
        assert_eq!(bounds.max_y, 0.635);
    }
}
