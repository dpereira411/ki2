//! Upstream-shaped rule-area ownership: `SCH_RULE_AREA::UpdateRuleAreasInScreens`
//! + `RefreshContainedItemsAndDirectives`, `SCH_ITEM::GetRuleAreaCache()`, and the
//! integer-IU `SHAPE_POLY_SET` collision subset those routines consume.
//!
//! The cache is built per (schematic screen, sheet occurrence) because symbol
//! pin selection in `RefreshContainedItemsAndDirectives` reads
//! `SCH_SYMBOL::GetPins()` under the schematic current sheet; ki2 threads the
//! occurrence's sheet path through instead of a single global current sheet.

use std::collections::BTreeMap;

use crate::model::{LabelKind, SchItem, Schematic, ShapeKind, Symbol};
use crate::screen_rtree::{
    ScreenItemIndex, sheet_bounding_box_iu_live, symbol_bounding_box_iu_live,
};

pub(crate) const IU_PER_MM: f64 = 10_000.0;

fn ki_round(value: f64) -> i32 {
    value.round() as i32
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn iu_point(point: [f64; 2]) -> [i32; 2] {
    [ki_round(point[0] * IU_PER_MM), ki_round(point[1] * IU_PER_MM)]
}

// upstream: `rescale` (libs/kimath/src/math/util.cpp), integer instance
// parity_status: same
// local_kind: upstream-native
// divergence: none
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn rescale_i128(numerator: i128, value: i128, denominator: i128) -> i128 {
    let product = numerator * value;
    if (product < 0) ^ (denominator < 0) {
        (product - denominator / 2) / denominator
    } else {
        (product + denominator / 2) / denominator
    }
}

// upstream: SHAPE_LINE_CHAIN_BASE::PointInside( pt, accuracy <= 1 )
// parity_status: same
// local_kind: upstream-native
// divergence: holes are not modeled (rule-area outlines are single closed
//   chains from the parser); accuracy > 1 edge test is not needed by callers
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn point_inside(polygon: &[[i32; 2]], point: [i32; 2]) -> bool {
    let point_count = polygon.len();
    if point_count < 3 {
        return false;
    }

    let mut inside = false;
    for index in 0..point_count {
        let p1 = polygon[index];
        let p2 = polygon[(index + 1) % point_count];
        let diff = [p2[0] - p1[0], p2[1] - p1[1]];
        if diff[1] == 0 {
            continue;
        }

        let d = rescale_i128(
            i128::from(diff[0]),
            i128::from(point[1] - p1[1]),
            i128::from(diff[1]),
        );
        if ((p1[1] >= point[1]) != (p2[1] >= point[1])) && i128::from(point[0] - p1[0]) < d {
            inside = !inside;
        }
    }
    inside
}

// upstream: SEG::NearestPoint( VECTOR2I )
// parity_status: same
// local_kind: upstream-native
// divergence: none
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn seg_nearest_point(a: [i32; 2], b: [i32; 2], point: [i32; 2]) -> [i64; 2] {
    let d = [
        i128::from(b[0] - a[0]),
        i128::from(b[1] - a[1]),
    ];
    let l_squared = d[0] * d[0] + d[1] * d[1];
    if l_squared == 0 {
        return [i64::from(a[0]), i64::from(a[1])];
    }

    let pa = [
        i128::from(point[0] - a[0]),
        i128::from(point[1] - a[1]),
    ];
    let t = d[0] * pa[0] + d[1] * pa[1];
    if t < 0 {
        return [i64::from(a[0]), i64::from(a[1])];
    }
    if t > l_squared {
        return [i64::from(b[0]), i64::from(b[1])];
    }

    let xp = rescale_i128(t, d[0], l_squared);
    let yp = rescale_i128(t, d[1], l_squared);
    [
        i64::from(a[0]) + xp as i64,
        i64::from(a[1]) + yp as i64,
    ]
}

fn squared_distance_point(point: [i64; 2], other: [i64; 2]) -> i128 {
    let dx = i128::from(point[0]) - i128::from(other[0]);
    let dy = i128::from(point[1]) - i128::from(other[1]);
    dx * dx + dy * dy
}

// upstream: SEG::SquaredDistance( VECTOR2I )
// parity_status: same
// local_kind: upstream-native
// divergence: none
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn seg_squared_distance_point(a: [i32; 2], b: [i32; 2], point: [i32; 2]) -> i128 {
    let nearest = seg_nearest_point(a, b, point);
    squared_distance_point(nearest, [i64::from(point[0]), i64::from(point[1])])
}

fn orientation_sign(a: [i32; 2], b: [i32; 2], c: [i32; 2]) -> i128 {
    let ab = [i128::from(b[0] - a[0]), i128::from(b[1] - a[1])];
    let ac = [i128::from(c[0] - a[0]), i128::from(c[1] - a[1])];
    ab[0] * ac[1] - ab[1] * ac[0]
}

fn point_on_segment_inclusive(point: [i32; 2], a: [i32; 2], b: [i32; 2]) -> bool {
    orientation_sign(a, point, b) == 0
        && point[0] >= a[0].min(b[0])
        && point[0] <= a[0].max(b[0])
        && point[1] >= a[1].min(b[1])
        && point[1] <= a[1].max(b[1])
}

// upstream: SEG::Intersects / SEG::intersects (closed segments, endpoints included)
// parity_status: same
// local_kind: upstream-native
// divergence: none for closed-segment intersection used by SquaredDistance
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn seg_intersects(a: [i32; 2], b: [i32; 2], c: [i32; 2], d: [i32; 2]) -> bool {
    let o1 = orientation_sign(c, d, a);
    let o2 = orientation_sign(c, d, b);
    let o3 = orientation_sign(a, b, c);
    let o4 = orientation_sign(a, b, d);

    if ((o1 > 0 && o2 < 0) || (o1 < 0 && o2 > 0)) && ((o3 > 0 && o4 < 0) || (o3 < 0 && o4 > 0)) {
        return true;
    }
    (o1 == 0 && point_on_segment_inclusive(a, c, d))
        || (o2 == 0 && point_on_segment_inclusive(b, c, d))
        || (o3 == 0 && point_on_segment_inclusive(c, a, b))
        || (o4 == 0 && point_on_segment_inclusive(d, a, b))
}

// upstream: SEG::SquaredDistance( SEG )
// parity_status: same
// local_kind: upstream-native
// divergence: none
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn seg_squared_distance_seg(a: [i32; 2], b: [i32; 2], c: [i32; 2], d: [i32; 2]) -> i128 {
    if a == b {
        return seg_squared_distance_point(c, d, a);
    }
    if c == d {
        return seg_squared_distance_point(a, b, c);
    }
    if seg_intersects(a, b, c, d) {
        return 0;
    }

    let mut min: Option<i128> = None;
    let mut consider = |value: i128| {
        min = Some(min.map_or(value, |current: i128| current.min(value)));
    };
    consider(seg_squared_distance_point(c, d, a));
    consider(seg_squared_distance_point(c, d, b));
    consider(seg_squared_distance_point(a, b, c));
    consider(seg_squared_distance_point(a, b, d));
    min.unwrap_or(0)
}

// upstream: SHAPE_POLY_SET::Collide( VECTOR2I, 0 ) via SquaredDistance( point )
// parity_status: partial
// local_kind: upstream-native
// divergence: single-outline sets only (parser rule areas have one outline)
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(crate) fn poly_collide_point(polygon: &[[i32; 2]], point: [i32; 2]) -> bool {
    if polygon.is_empty() {
        return false;
    }
    if point_inside(polygon, point) {
        return true;
    }
    if polygon.len() == 1 {
        return polygon[0] == point;
    }
    polygon
        .iter()
        .enumerate()
        .any(|(index, start)| {
            let end = polygon[(index + 1) % polygon.len()];
            seg_squared_distance_point(*start, end, point) == 0
        })
}

// upstream: SHAPE_POLY_SET::CollideEdge( point, nullptr, 5 )
// parity_status: same
// local_kind: upstream-native
// divergence: single-outline sets only
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(crate) fn poly_collide_edge(polygon: &[[i32; 2]], point: [i32; 2], clearance: i32) -> bool {
    if polygon.len() < 2 {
        return false;
    }
    let clearance_sq = i128::from(clearance) * i128::from(clearance);
    polygon.iter().enumerate().any(|(index, start)| {
        let end = polygon[(index + 1) % polygon.len()];
        seg_squared_distance_point(*start, end, point) <= clearance_sq
    })
}

// upstream: SHAPE_POLY_SET::Collide( SHAPE_SEGMENT ) -> Collide( SEG, width / 2 )
// parity_status: partial
// local_kind: upstream-native
// divergence: single-outline sets only
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(crate) fn poly_collide_segment(
    polygon: &[[i32; 2]],
    start: [i32; 2],
    end: [i32; 2],
    width: i32,
) -> bool {
    if polygon.is_empty() {
        return false;
    }
    if point_inside(polygon, start) && point_inside(polygon, end) {
        return true;
    }
    let clearance = width / 2;
    let clearance_sq = i128::from(clearance) * i128::from(clearance);
    if polygon.len() == 1 {
        let dist_sq = seg_squared_distance_point(start, end, polygon[0]);
        return dist_sq == 0 || dist_sq < clearance_sq;
    }
    let mut min_dist_sq: Option<i128> = None;
    for (index, edge_start) in polygon.iter().enumerate() {
        let edge_end = polygon[(index + 1) % polygon.len()];
        let dist_sq = seg_squared_distance_seg(start, end, *edge_start, edge_end);
        min_dist_sq = Some(min_dist_sq.map_or(dist_sq, |current| current.min(dist_sq)));
        if min_dist_sq == Some(0) {
            break;
        }
    }
    match min_dist_sq {
        Some(dist_sq) => dist_sq == 0 || dist_sq < clearance_sq,
        None => false,
    }
}

// upstream: SHAPE_POLY_SET::Collide( SHAPE_RECT ) via triangulated outlines
// parity_status: partial
// local_kind: upstream-native
// divergence: closed polygon/rectangle intersection instead of TRIANGULATED_POLYGON
//   collision; equivalent at clearance 0 for solid outlines, except the
//   accuracy-1 parity choice for points exactly on the outline is resolved
//   as closed (on-edge counts as colliding through the edge tests)
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(crate) fn poly_collide_rect(
    polygon: &[[i32; 2]],
    min: [i32; 2],
    max: [i32; 2],
) -> bool {
    if polygon.is_empty() {
        return false;
    }
    let corners = [
        [min[0], min[1]],
        [max[0], min[1]],
        [max[0], max[1]],
        [min[0], max[1]],
    ];
    if corners
        .iter()
        .any(|corner| poly_collide_point(polygon, *corner))
    {
        return true;
    }
    if polygon.iter().any(|vertex| {
        vertex[0] >= min[0] && vertex[0] <= max[0] && vertex[1] >= min[1] && vertex[1] <= max[1]
    }) {
        return true;
    }
    if polygon.len() < 2 {
        return false;
    }
    polygon.iter().enumerate().any(|(index, start)| {
        let end = polygon[(index + 1) % polygon.len()];
        corners.iter().enumerate().any(|(corner_index, corner_start)| {
            let corner_end = corners[(corner_index + 1) % corners.len()];
            seg_intersects(*corner_start, corner_end, *start, end)
        })
    })
}

// upstream: SCH_SYMBOL::GetUnitSelection( aSheet ) with m_unit fallback
// parity_status: partial
// local_kind: upstream-native
// divergence: instance lookup is by the loaded sheet instance path string
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(crate) fn symbol_unit_selection(
    symbol: &Symbol,
    sheet_instance_path: Option<&str>,
) -> i32 {
    if let Some(instance_path) = sheet_instance_path {
        if let Some(unit) = symbol
            .instances
            .iter()
            .find(|instance| instance.path == instance_path)
            .and_then(|instance| instance.unit)
        {
            return unit;
        }
    }
    symbol.unit.unwrap_or(1)
}

// upstream: SCH_SYMBOL::GetUnitCount() via the linked LIB_SYMBOL
// parity_status: partial
// local_kind: upstream-native
// divergence: parser-owned unit count projection (see LibSymbol::unit_count)
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(crate) fn symbol_unit_count(symbol: &Symbol) -> i32 {
    symbol
        .lib_symbol
        .as_ref()
        .map(|lib_symbol| lib_symbol.unit_count())
        .unwrap_or(0)
}

/// Screen-scoped result of `UpdateRuleAreasInScreens` for one sheet occurrence.
///
/// Item keys are screen item indexes in the schematic that owned the cache.
/// Rule-area keys are likewise screen item indexes of `ShapeKind::RuleArea`
/// items. Insertion order follows the upstream R-tree candidate order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ScreenRuleAreaCache {
    directives_by_rule_area: BTreeMap<usize, Vec<usize>>,
    items_by_rule_area: BTreeMap<usize, Vec<usize>>,
    rule_areas_by_item: BTreeMap<usize, Vec<usize>>,
    rule_areas_by_symbol_pin_owner: BTreeMap<usize, Vec<usize>>,
    rule_areas_by_directive: BTreeMap<usize, Vec<usize>>,
}

impl ScreenRuleAreaCache {
    pub(crate) fn directives_for_rule_area(&self, rule_area_index: usize) -> &[usize] {
        self.directives_by_rule_area
            .get(&rule_area_index)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// `SCH_ITEM::GetRuleAreaCache()` for a screen item index. For symbols
    /// this unions the symbol-level cache with rule areas that contain at
    /// least one selected pin (upstream stores those on the `SCH_PIN`
    /// children; merging here is the reduced-model owner boundary).
    pub(crate) fn rule_areas_for_item(&self, item_index: usize) -> Vec<usize> {
        let mut areas: Vec<usize> = self
            .rule_areas_by_item
            .get(&item_index)
            .cloned()
            .unwrap_or_default();
        if let Some(pin_areas) = self.rule_areas_by_symbol_pin_owner.get(&item_index) {
            for area in pin_areas {
                if !areas.contains(area) {
                    areas.push(*area);
                }
            }
        }
        areas
    }

    pub(crate) fn has_rule_area(&self, item_index: usize, rule_area_index: usize) -> bool {
        self.rule_areas_by_item
            .get(&item_index)
            .is_some_and(|areas| areas.contains(&rule_area_index))
    }

    /// `SCH_DIRECTIVE_LABEL::IsDangling()` rule-area half: attached to at
    /// least one rule area border (upstream `m_connected_rule_areas`).
    pub(crate) fn is_directive_attached(&self, directive_index: usize) -> bool {
        self.rule_areas_by_directive
            .get(&directive_index)
            .is_some_and(|areas| !areas.is_empty())
    }

    fn add_directive(&mut self, rule_area_index: usize, directive_index: usize) {
        let directives = self.directives_by_rule_area.entry(rule_area_index).or_default();
        if !directives.contains(&directive_index) {
            directives.push(directive_index);
        }
        let areas = self.rule_areas_by_directive.entry(directive_index).or_default();
        if !areas.contains(&rule_area_index) {
            areas.push(rule_area_index);
        }
    }

    fn add_contained_item(&mut self, rule_area_index: usize, item_index: usize) {
        let items = self.items_by_rule_area.entry(rule_area_index).or_default();
        if !items.contains(&item_index) {
            items.push(item_index);
        }
        let areas = self.rule_areas_by_item.entry(item_index).or_default();
        if !areas.contains(&rule_area_index) {
            areas.push(rule_area_index);
        }
    }

    fn add_symbol_pin(&mut self, rule_area_index: usize, symbol_index: usize) {
        let areas = self
            .rule_areas_by_symbol_pin_owner
            .entry(symbol_index)
            .or_default();
        if !areas.contains(&rule_area_index) {
            areas.push(rule_area_index);
        }
    }
}

fn rule_area_polygon(shape_points: &[[f64; 2]]) -> Vec<[i32; 2]> {
    shape_points.iter().map(|point| iu_point(*point)).collect()
}

fn rule_area_bbox_iu(
    polygon: &[[i32; 2]],
    stroke_width_mm: Option<f64>,
) -> ([i32; 2], [i32; 2]) {
    if polygon.is_empty() {
        return ([0, 0], [0, 0]);
    }
    let width = stroke_width_mm
        .map(|width| ki_round(width.max(0.0) * IU_PER_MM))
        .unwrap_or(0)
        .max(0);
    let margin = width / 2;
    let mut min = polygon[0];
    let mut max = polygon[0];
    for point in polygon {
        min[0] = min[0].min(point[0]);
        min[1] = min[1].min(point[1]);
        max[0] = max[0].max(point[0]);
        max[1] = max[1].max(point[1]);
    }
    ([min[0] - margin, min[1] - margin], [max[0] + margin, max[1] + margin])
}

fn line_width_iu(
    stroke: Option<&crate::model::Stroke>,
    default_width_iu: i32,
) -> i32 {
    stroke
        .and_then(|stroke| stroke.width)
        .filter(|width| *width > 0.0)
        .map(|width| ki_round(width * IU_PER_MM))
        .unwrap_or(default_width_iu)
}

fn symbol_pin_positions_iu(symbol: &Symbol, selected_unit: i32) -> Vec<[i32; 2]> {
    // upstream: SCH_SYMBOL::GetPins( &sheet ) — unit gate only
    //   (pin->GetUnit() == 0 or == selected unit); body-style gating
    //   happened earlier in UpdatePins m_pins binding, mirrored here by
    //   the library-pin body-style skip from the projected-pin owner.
    let Some(lib_symbol) = symbol.lib_symbol.as_ref() else {
        return Vec::new();
    };
    let body_style = symbol.body_style.unwrap_or(0);
    let mut positions = Vec::new();
    for unit in &lib_symbol.units {
        if unit.body_style != 0 && body_style != 0 && unit.body_style != body_style {
            continue;
        }
        for item in &unit.draw_items {
            if item.kind != "pin" {
                continue;
            }
            if item.unit_number != 0 && selected_unit != 0 && item.unit_number != selected_unit {
                continue;
            }
            let at = item.at.unwrap_or([0.0, 0.0]);
            positions.push(iu_point(crate::connectivity::project_symbol_pin_at(symbol, at)));
        }
    }
    positions
}

// upstream: SCH_RULE_AREA::UpdateRuleAreasInScreens + RefreshContainedItemsAndDirectives
// parity_status: partial
// local_kind: upstream-native
// divergence: caches are built fresh per (screen, sheet occurrence) instead
//   of reset/refreshing screen-owned sets in place; symbol bounding boxes
//   use the reduced mm Bounds projection (see symbol_bounding_box_iu);
//   `SCH_PIN` children are merged onto their symbol owner entry
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(crate) fn build_rule_area_cache(
    schematic: &Schematic,
    index: &ScreenItemIndex,
    sheet_instance_path: Option<&str>,
) -> ScreenRuleAreaCache {
    let mut cache = ScreenRuleAreaCache::default();
    let screen = &schematic.screen;

    // Secondly refresh each rule area in screen OfType traversal order
    // (upstream resets every cache first; a fresh cache starts empty).
    for rule_area_index in index.overlapping_bbox(Some(67), i32::MIN, i32::MIN, i32::MAX, i32::MAX)
    {
        let Some(SchItem::Shape(shape)) = screen.items.get(rule_area_index) else {
            continue;
        };
        if shape.kind != ShapeKind::RuleArea {
            continue;
        }
        let polygon = rule_area_polygon(&shape.points);
        let (bbox_min, bbox_max) = rule_area_bbox_iu(
            &polygon,
            shape.stroke.as_ref().and_then(|stroke| stroke.width),
        );

        // SCH_DIRECTIVE_LABEL candidates on the border only.
        for directive_index in index.overlapping_bbox(
            Some(68),
            bbox_min[0],
            bbox_min[1],
            bbox_max[0],
            bbox_max[1],
        ) {
            let Some(SchItem::Label(label)) = screen.items.get(directive_index) else {
                continue;
            };
            if label.kind != LabelKind::Directive {
                continue;
            }
            if poly_collide_edge(&polygon, iu_point(label.at), 5) {
                cache.add_directive(rule_area_index, directive_index);
            }
        }

        // Connectable contained items.
        for item_index in index.overlapping_bbox(
            None,
            bbox_min[0],
            bbox_min[1],
            bbox_max[0],
            bbox_max[1],
        ) {
            let Some(item) = screen.items.get(item_index) else {
                continue;
            };
            match item {
                SchItem::Wire(line) | SchItem::Bus(line) => {
                    let default_width = if matches!(item, SchItem::Bus(_)) {
                        screen.default_bus_width_iu
                    } else {
                        screen.default_wire_width_iu
                    };
                    let width = line_width_iu(line.stroke.as_ref(), default_width);
                    let points: Vec<[i32; 2]> =
                        line.points.iter().map(|point| iu_point(*point)).collect();
                    let collides = points.windows(2).any(|pair| {
                        poly_collide_segment(&polygon, pair[0], pair[1], width)
                    }) || (points.len() == 1
                        && poly_collide_point(&polygon, points[0]));
                    if collides {
                        cache.add_contained_item(rule_area_index, item_index);
                    }
                }
                SchItem::Label(label) => {
                    if label.kind == LabelKind::Directive {
                        continue;
                    }
                    if poly_collide_point(&polygon, iu_point(label.at)) {
                        cache.add_contained_item(rule_area_index, item_index);
                    }
                }
                SchItem::Symbol(symbol) => {
                    let unit = symbol_unit_selection(symbol, sheet_instance_path);
                    let Some((bbox_min_sym, bbox_max_sym)) =
                        symbol_bounding_box_iu_live(symbol, unit)
                    else {
                        continue;
                    };
                    if poly_collide_rect(&polygon, bbox_min_sym, bbox_max_sym) {
                        cache.add_contained_item(rule_area_index, item_index);
                        for pin_position in symbol_pin_positions_iu(symbol, unit) {
                            if poly_collide_point(&polygon, pin_position) {
                                cache.add_symbol_pin(rule_area_index, item_index);
                                break;
                            }
                        }
                    }
                }
                SchItem::Sheet(sheet) => {
                    let Some((bbox_min_sheet, bbox_max_sheet)) =
                        sheet_bounding_box_iu_live(sheet)
                    else {
                        continue;
                    };
                    if poly_collide_rect(&polygon, bbox_min_sheet, bbox_max_sheet) {
                        cache.add_contained_item(rule_area_index, item_index);
                    }
                }
                _ => {}
            }
        }
    }

    cache
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square() -> Vec<[i32; 2]> {
        vec![[0, 0], [50_000, 0], [50_000, 50_000], [0, 50_000]]
    }

    #[test]
    fn collide_edge_matches_clearance_five() {
        // upstream: SHAPE_POLY_SET::CollideEdge( point, nullptr, 5 )
        let polygon = square();
        assert!(poly_collide_edge(&polygon, [25_000, 0], 5));
        assert!(poly_collide_edge(&polygon, [25_000, 5], 5));
        assert!(!poly_collide_edge(&polygon, [25_000, 6], 5));
        assert!(!poly_collide_edge(&polygon, [25_000, 25_000], 5));
    }

    #[test]
    fn collide_point_includes_interior_and_edge() {
        // upstream: SHAPE_POLY_SET::Collide( VECTOR2I ) at clearance 0
        let polygon = square();
        assert!(poly_collide_point(&polygon, [25_000, 25_000]));
        assert!(poly_collide_point(&polygon, [0, 25_000]));
        assert!(!poly_collide_point(&polygon, [60_000, 25_000]));
    }

    #[test]
    fn collide_segment_uses_half_pen_width_clearance() {
        // upstream: SHAPE_SEGMENT extra = width / 2, Collide( SEG, extra )
        let polygon = square();
        // Segment entirely outside, 3 IU from the top edge: collides with
        // width 10 (extra 5, 3 < 5) but not with width 4 (extra 2).
        assert!(poly_collide_segment(&polygon, [10_000, -3], [20_000, -3], 10));
        assert!(!poly_collide_segment(&polygon, [10_000, -3], [20_000, -3], 4));
        // Fully inside segment collides regardless of width.
        assert!(poly_collide_segment(&polygon, [10_000, 10_000], [20_000, 10_000], 0));
    }

    #[test]
    fn collide_rect_detects_overlap_and_containment() {
        // upstream: SHAPE_POLY_SET::Collide( SHAPE_RECT ) at clearance 0
        let polygon = square();
        assert!(poly_collide_rect(&polygon, [60_000, 60_000], [70_000, 70_000]) == false);
        assert!(poly_collide_rect(&polygon, [40_000, 40_000], [60_000, 60_000]));
        assert!(poly_collide_rect(&polygon, [10_000, 10_000], [20_000, 20_000]));
        // Rectangle fully containing the polygon.
        assert!(poly_collide_rect(&polygon, [-10_000, -10_000], [60_000, 60_000]));
    }
}
