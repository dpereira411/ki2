//! Point classification for junction candidacy, ported from upstream
//! `eeschema/junction_helpers.cpp` (`JUNCTION_HELPERS::AnalyzePoint`).
//!
//! upstream: JUNCTION_HELPERS::AnalyzePoint / POINT_INFO
//! parity_status: partial
//! local_kind: upstream-native
//! divergence: operates on reduced `SchItem` slices instead of the live
//!   `EE_RTREE` — overlapping-item collection is approximated by exact
//!   geometry (segment bounding boxes for lines/bus entries, connection
//!   point equality for pins/labels/sheets, diameter-radius hit test for
//!   junctions), edit flags (SKIP_STRUCT/STRUCT_DELETED) do not exist in
//!   the reduced model, and multi-segment ki2 wires/buses are expanded
//!   into per-segment lines (upstream `SCH_LINE` is single-segment).
//! local_only_reason: none
//! replaced_by: fuller live `SCH_ITEM` tree queries
//! remove_when: AnalyzePoint runs over live screen items
//!
//! The upstream consumer of AnalyzePoint is PreviewJunctions (editor
//! GUI); Phase 1 CLI has no caller yet, so the port is exercised by its
//! unit tests only for now.
#![allow(dead_code)]

use crate::connectivity::{bus_entry_end_point, projected_symbol_pin_info};
use crate::model::{LabelKind, SchItem};

/// Matches `connectivity::IU_PER_MM` (iu per mm).
const IU_PER_MM: f64 = 10_000.0;

/// upstream: `JUNCTION_HELPERS::POINT_INFO`
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PointInfo {
    /// True if the point has 3+ wires and/or 3+ buses meeting there.
    pub is_junction: bool,
    /// True if there is already a junction dot at the point.
    pub has_explicit_junction_dot: bool,
    /// True if there is a bus entry at the point (either end).
    pub has_bus_entry: bool,
    /// True if there is a bus entry at the point and it connects to more
    /// than one wire.
    pub has_bus_entry_to_multiple_wires: bool,
    /// True if there is a bus segment at the point.
    pub has_bus_at_point: bool,
}

type IuPoint = (i64, i64);

#[derive(Clone, Copy)]
struct Segment {
    start: IuPoint,
    end: IuPoint,
    is_bus: bool,
}

fn iu(point: [f64; 2]) -> IuPoint {
    (
        (point[0] * IU_PER_MM).round() as i64,
        (point[1] * IU_PER_MM).round() as i64,
    )
}

fn bbox_contains(a: IuPoint, b: IuPoint, point: IuPoint) -> bool {
    point.0 >= a.0.min(b.0) && point.0 <= a.0.max(b.0) && point.1 >= a.1.min(b.1) && point.1 <= a.1.max(b.1)
}

fn on_segment(point: IuPoint, seg: &Segment) -> bool {
    let (ax, ay) = seg.start;
    let (bx, by) = seg.end;
    let cross = (bx - ax) * (point.1 - ay) - (by - ay) * (point.0 - ax);
    cross == 0 && bbox_contains(seg.start, seg.end, point)
}

/// upstream: `SCH_LINE::GetAngleFrom` / `GetReverseAngleFrom` — rounded
/// degrees of the direction from the point to the relevant endpoint.
fn angle_from(point: IuPoint, seg: &Segment, reverse: bool) -> i32 {
    let target = if reverse {
        if point == seg.end { seg.start } else { seg.end }
    } else if point == seg.start {
        seg.end
    } else {
        seg.start
    };
    let dx = (target.0 - point.0) as f64;
    let dy = (target.1 - point.1) as f64;
    // EDA_ANGLE(vector) measures atan2(-y, x); equality classes of the
    // rounded degree are identical under the y-sign flip.
    let degrees = (-dy).atan2(dx).to_degrees().rem_euclid(360.0);
    degrees.round() as i32
}

/// upstream: `SCH_LINE::MergeOverlap` collinear-overlap merge for
/// same-layer segments (lexicographic endpoint ordering; touching counts
/// as overlapping). Returns the merged segment when applicable.
fn merge_overlap(a: &Segment, b: &Segment) -> Option<Segment> {
    if a.is_bus != b.is_bus {
        return None;
    }
    let norm = |seg: &Segment| {
        if seg.start <= seg.end {
            (seg.start, seg.end)
        } else {
            (seg.end, seg.start)
        }
    };
    let (mut l_start, mut l_end) = norm(a);
    let (mut r_start, mut r_end) = norm(b);
    if r_start < l_start {
        std::mem::swap(&mut l_start, &mut r_start);
        std::mem::swap(&mut l_end, &mut r_end);
    }
    if r_end < l_end {
        r_start = l_start;
        r_end = l_end;
    }
    // No overlap (strictly before) is impossible.
    if l_end < r_start {
        return None;
    }
    let cross = |p: IuPoint, q: IuPoint| -> i64 {
        (a.end.0 - a.start.0) * (q.1 - p.1) - (a.end.1 - a.start.1) * (q.0 - p.0)
    };
    if cross(a.start, b.start) != 0 || cross(a.start, b.end) != 0 {
        return None;
    }
    Some(Segment {
        start: l_start,
        end: r_end,
        is_bus: a.is_bus,
    })
}

fn is_bus_label_text(text: &str) -> bool {
    crate::net_settings::NetSettings::parse_bus_vector(text).is_some()
        || crate::net_settings::NetSettings::parse_bus_group(text).is_some()
}

/// upstream: `JUNCTION_HELPERS::AnalyzePoint`
/// parity_status: partial
/// local_kind: upstream-native
/// divergence: reduced-model inputs as noted at module level; symbol
///   connection is tested over projected pins at the exact point.
pub(crate) fn analyze_point(items: &[SchItem], position: [f64; 2], break_crossings: bool) -> PointInfo {
    const WIRES: usize = 0;
    const BUSES: usize = 1;

    let pos = iu(position);
    let mut info = PointInfo::default();

    let mut merged_lines: Vec<Segment> = Vec::new();
    let mut filtered_count = 0usize;
    let mut bus_entries: Vec<(IuPoint, IuPoint)> = Vec::new();
    let mut symbol_sheet_connected = 0usize;
    // (is_bus_label_text, local-label?) for connected labels.
    let mut connected_labels: Vec<(bool, bool)> = Vec::new();

    for item in items {
        match item {
            SchItem::Wire(line) => {
                for pair in line.points.windows(2) {
                    let seg = Segment {
                        start: iu(pair[0]),
                        end: iu(pair[1]),
                        is_bus: false,
                    };
                    if bbox_contains(seg.start, seg.end, pos) {
                        merged_lines.push(seg);
                    }
                }
            }
            SchItem::Bus(line) => {
                for pair in line.points.windows(2) {
                    let seg = Segment {
                        start: iu(pair[0]),
                        end: iu(pair[1]),
                        is_bus: true,
                    };
                    if bbox_contains(seg.start, seg.end, pos) {
                        merged_lines.push(seg);
                    }
                }
            }
            SchItem::Junction(junction) => {
                let at = iu(junction.at);
                let diameter_mm = junction.diameter.filter(|d| *d > 0.0).unwrap_or(0.9144);
                let radius_iu = diameter_mm * IU_PER_MM / 2.0;
                let dx = (at.0 - pos.0) as f64;
                let dy = (at.1 - pos.1) as f64;
                if dx * dx + dy * dy <= radius_iu * radius_iu {
                    filtered_count += 1;
                    if dx == 0.0 && dy == 0.0 {
                        info.has_explicit_junction_dot = true;
                    }
                }
            }
            SchItem::BusEntry(entry) => {
                let start = iu(entry.at);
                let end = iu(bus_entry_end_point(entry));
                if bbox_contains(start, end, pos) {
                    info.has_bus_entry = true;
                    filtered_count += 1;
                    bus_entries.push((start, end));
                }
            }
            SchItem::Symbol(symbol) => {
                if projected_symbol_pin_info(symbol)
                    .iter()
                    .any(|pin| iu(pin.at) == pos)
                {
                    filtered_count += 1;
                    symbol_sheet_connected += 1;
                }
            }
            SchItem::Sheet(sheet) => {
                if sheet.pins.iter().any(|pin| iu(pin.at) == pos) {
                    filtered_count += 1;
                    symbol_sheet_connected += 1;
                }
            }
            SchItem::Label(label) => {
                if iu(label.at) == pos {
                    match label.kind {
                        LabelKind::Local => {
                            filtered_count += 1;
                            connected_labels.push((is_bus_label_text(&label.text), true));
                        }
                        LabelKind::Hierarchical | LabelKind::Global => {
                            filtered_count += 1;
                            connected_labels.push((false, false));
                        }
                        LabelKind::Directive => {}
                    }
                }
            }
            _ => {}
        }
    }

    if merged_lines.len() + filtered_count < 2 {
        return info;
    }

    // Merge collinear overlapping segments (skipped entirely when a
    // junction dot is present or crossings are being broken).
    if !info.has_explicit_junction_dot && !break_crossings {
        loop {
            let mut merged_any = false;
            'outer: for i in 0..merged_lines.len() {
                for j in (i + 1)..merged_lines.len() {
                    if let Some(line) = merge_overlap(&merged_lines[i], &merged_lines[j]) {
                        merged_lines[i] = line;
                        merged_lines.remove(j);
                        merged_any = true;
                        break 'outer;
                    }
                }
            }
            if !merged_any {
                break;
            }
        }
    }

    let mut break_lines = [false; 2];
    let mut exit_angles: [std::collections::BTreeSet<i32>; 2] =
        [std::collections::BTreeSet::new(), std::collections::BTreeSet::new()];
    let mut mid_point_lines: [Vec<Segment>; 2] = [Vec::new(), Vec::new()];
    // A pin at 90 degrees still shouldn't match a line at 90 degrees, so
    // pins/sheet pins/bus entries get unique numbers.
    let mut unique_angle: i32 = 10000;

    for seg in &merged_lines {
        if seg.start == seg.end {
            continue;
        }
        let layer = if seg.is_bus { BUSES } else { WIRES };

        if seg.start == pos || seg.end == pos {
            break_lines[layer] = true;
            exit_angles[layer].insert(angle_from(pos, seg, false));
        } else if on_segment(pos, seg) {
            if break_crossings {
                break_lines[layer] = true;
            }
            mid_point_lines[layer].push(*seg);
        }

        if layer == BUSES && on_segment(pos, seg) {
            info.has_bus_at_point = true;
        }
    }

    for &(start, end) in &bus_entries {
        if start == pos || end == pos {
            break_lines[BUSES] = true;
            exit_angles[BUSES].insert(unique_angle);
            unique_angle += 1;
            break_lines[WIRES] = true;
            exit_angles[WIRES].insert(unique_angle);
            unique_angle += 1;
            info.has_bus_entry = true;
        }
    }

    for _ in 0..symbol_sheet_connected {
        break_lines[WIRES] = true;
        exit_angles[WIRES].insert(unique_angle);
        unique_angle += 1;
    }

    for &(is_bus_label, is_local) in &connected_labels {
        if is_local && is_bus_label {
            break_lines[BUSES] = true;
        } else {
            break_lines[WIRES] = true;
        }
    }

    for layer in [WIRES, BUSES] {
        if break_lines[layer] {
            for seg in &mid_point_lines[layer] {
                exit_angles[layer].insert(angle_from(pos, seg, false));
                exit_angles[layer].insert(angle_from(pos, seg, true));
            }
        }
    }

    if info.has_bus_entry {
        // The bus entry and one wire is 2 wires, and the one entry is
        // exactly one bus.
        info.has_bus_entry_to_multiple_wires =
            exit_angles[WIRES].len() > 2 && exit_angles[BUSES].len() == 1;
    }

    // Any three things of the same type is a junction of some sort.
    info.is_junction = exit_angles[WIRES].len() >= 3 || exit_angles[BUSES].len() >= 3;

    info
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{BusEntry, Junction, Line, LineKind, Sheet, SheetPin, SheetSide};

    const BE: f64 = 2.54;

    fn wire(start: [f64; 2], end: [f64; 2]) -> SchItem {
        let mut line = Line::new(LineKind::Wire);
        line.points = vec![start, end];
        SchItem::Wire(line)
    }

    fn bus(start: [f64; 2], end: [f64; 2]) -> SchItem {
        let mut line = Line::new(LineKind::Bus);
        line.points = vec![start, end];
        SchItem::Bus(line)
    }

    fn bus_entry() -> SchItem {
        let mut entry = BusEntry::new();
        entry.at = [0.0, 0.0];
        entry.size = [BE, BE];
        SchItem::BusEntry(entry)
    }

    fn sheet_with_pin_at_origin() -> SchItem {
        let mut sheet = Sheet::new();
        sheet.at = [0.0, 0.0];
        sheet.size = [10.0, 20.0];
        let mut pin = SheetPin::new("Pin Name".to_string(), &sheet);
        pin.at = [0.0, 0.0];
        pin.side = SheetSide::Right;
        sheet.pins.push(pin);
        SchItem::Sheet(sheet)
    }

    #[test]
    fn empty() {
        let info = analyze_point(&[], [0.0, 0.0], false);
        assert!(!info.is_junction);
    }

    #[test]
    fn single_wire_end() {
        let items = vec![wire([0.0, 0.0], [0.0, 0.01])];
        let info = analyze_point(&items, [0.0, 0.0], false);
        assert!(!info.is_junction);
    }

    #[test]
    fn wire_corner() {
        let items = vec![
            wire([0.0, 0.0], [0.01, 0.0]),
            wire([0.0, 0.0], [0.0, 0.01]),
        ];
        let info = analyze_point(&items, [0.0, 0.0], false);
        assert!(!info.is_junction);
    }

    #[test]
    fn wire_tee() {
        let items = vec![
            wire([0.0, 0.0], [0.01, 0.0]),
            wire([0.0, 0.0], [-0.01, 0.0]),
            wire([0.0, 0.0], [0.0, 0.01]),
        ];
        let info = analyze_point(&items, [0.0, 0.0], false);
        assert!(info.is_junction);
        assert!(!info.has_bus_entry);
        assert!(!info.has_bus_entry_to_multiple_wires);
    }

    #[test]
    fn bus_entry_on_bus() {
        let items = vec![bus([0.0, 0.0], [0.0, BE]), bus_entry()];

        let info_start = analyze_point(&items, [0.0, 0.0], false);
        assert!(!info_start.is_junction);
        assert!(info_start.has_bus_entry);

        let info_end = analyze_point(&items, [BE, BE], false);
        assert!(!info_end.is_junction);
        assert!(info_end.has_bus_entry);
        assert!(!info_end.has_bus_entry_to_multiple_wires);
    }

    #[test]
    fn bus_entry_to_wire() {
        let items = vec![
            bus_entry(),
            wire([BE, BE], [2.0 * BE, BE]),
        ];
        let info = analyze_point(&items, [BE, BE], false);
        assert!(!info.is_junction);
        assert!(info.has_bus_entry);
        assert!(!info.has_bus_entry_to_multiple_wires);
    }

    #[test]
    fn wire_direct_to_bus() {
        let items = vec![
            bus([0.0, 0.0], [0.0, BE]),
            wire([0.0, 0.0], [BE, 0.0]),
        ];
        let info = analyze_point(&items, [0.0, 0.0], false);
        assert!(!info.is_junction);
        assert!(!info.has_bus_entry);
        assert!(!info.has_bus_entry_to_multiple_wires);
        assert!(info.has_bus_at_point);
    }

    #[test]
    fn wire_crossing_bus() {
        let items = vec![
            bus([0.0, 0.0], [0.0, -BE]),
            bus([0.0, 0.0], [0.0, BE]),
            wire([0.0, 0.0], [BE, 0.0]),
            wire([0.0, 0.0], [-BE, 0.0]),
        ];
        let info = analyze_point(&items, [0.0, 0.0], false);
        assert!(!info.is_junction);
        assert!(!info.has_bus_entry);
        assert!(!info.has_bus_entry_to_multiple_wires);
    }

    #[test]
    fn wire_to_bus_entry_root() {
        let items = vec![
            bus([0.0, 0.0], [0.0, BE]),
            wire([0.0, 0.0], [BE, 0.0]),
            bus_entry(),
        ];
        let info = analyze_point(&items, [0.0, 0.0], false);
        assert!(!info.is_junction);
        assert!(info.has_bus_entry);
        assert!(!info.has_bus_entry_to_multiple_wires);
    }

    #[test]
    fn wire_crossing_bus_entry_root() {
        let items = vec![
            bus([0.0, 0.0], [0.0, -BE]),
            bus([0.0, 0.0], [0.0, BE]),
            wire([0.0, 0.0], [BE, 0.0]),
            wire([0.0, 0.0], [-BE, 0.0]),
            bus_entry(),
        ];
        let info = analyze_point(&items, [0.0, 0.0], false);
        assert!(info.is_junction);
        assert!(info.has_bus_entry);
        assert!(!info.has_bus_entry_to_multiple_wires);
    }

    #[test]
    fn wire_corner_to_bus_entry() {
        let items = vec![
            bus([0.0, 0.0], [0.0, BE]),
            wire([BE, BE], [2.0 * BE, BE]),
            wire([BE, BE], [BE, 2.0 * BE]),
            bus_entry(),
        ];
        let info = analyze_point(&items, [BE, BE], false);
        assert!(info.is_junction);
        assert!(info.has_bus_entry);
        assert!(info.has_bus_entry_to_multiple_wires);
    }

    #[test]
    fn wire_tee_to_bus_entry() {
        let items = vec![
            bus([0.0, 0.0], [0.0, BE]),
            wire([BE, BE], [2.0 * BE, BE]),
            wire([BE, BE], [BE, 0.0]),
            wire([BE, BE], [BE, 2.0 * BE]),
            bus_entry(),
        ];
        let info = analyze_point(&items, [BE, BE], false);
        assert!(info.is_junction);
        assert!(info.has_bus_entry);
        assert!(info.has_bus_entry_to_multiple_wires);
    }

    #[test]
    fn sheet_pin_to_one_wire() {
        let items = vec![wire([0.0, 0.0], [BE, 0.0]), sheet_with_pin_at_origin()];
        let info = analyze_point(&items, [0.0, 0.0], false);
        assert!(!info.is_junction);
        assert!(!info.has_bus_entry);
    }

    #[test]
    fn sheet_pin_to_two_wires() {
        let items = vec![
            wire([0.0, 0.0], [BE, 0.0]),
            wire([0.0, 0.0], [BE, BE]),
            sheet_with_pin_at_origin(),
        ];
        let info = analyze_point(&items, [0.0, 0.0], false);
        assert!(info.is_junction);
        assert!(!info.has_bus_entry);
    }

    #[test]
    fn explicit_junction_dot_is_detected() {
        let mut junction = Junction::new();
        junction.at = [0.0, 0.0];
        let items = vec![
            wire([0.0, 0.0], [0.01, 0.0]),
            wire([0.0, 0.0], [0.0, 0.01]),
            SchItem::Junction(junction),
        ];
        let info = analyze_point(&items, [0.0, 0.0], false);
        assert!(info.has_explicit_junction_dot);
        assert!(!info.is_junction);
    }
}
