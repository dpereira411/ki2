use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub struct Schematic {
    pub path: PathBuf,
    pub version: i32,
    pub generator: String,
    pub generator_version: Option<String>,
    pub root_sheet: RootSheet,
    pub screen: Screen,
}

impl Schematic {
    pub fn sheet_paths(&self) -> impl Iterator<Item = PathBuf> + '_ {
        let base_dir = self.path.parent().unwrap_or_else(|| Path::new("."));
        self.screen.items.iter().filter_map(move |item| match item {
            SchItem::Sheet(sheet) => sheet.filename().map(|name| base_dir.join(name)),
            _ => None,
        })
    }

    pub fn sheet_references(&self) -> Vec<SheetReference> {
        let base_dir = self.path.parent().unwrap_or_else(|| Path::new("."));
        self.screen
            .items
            .iter()
            .filter_map(|item| match item {
                SchItem::Sheet(sheet) => {
                    let filename = sheet.filename()?.to_string();
                    Some(SheetReference {
                        sheet_uuid: sheet.uuid.clone(),
                        sheet_name: sheet.name().map(str::to_string),
                        filename: filename.clone(),
                        resolved_path: base_dir.join(filename),
                    })
                }
                _ => None,
            })
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RootSheet {
    pub uuid: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Screen {
    pub file_format_version_at_load: Option<i32>,
    pub uuid: Option<String>,
    pub paper: Option<Paper>,
    pub page: Option<Page>,
    pub root_sheet_page: Option<String>,
    pub page_number: Option<String>,
    pub page_count: Option<usize>,
    pub virtual_page_number: Option<usize>,
    pub content_modified: bool,
    pub title_block: Option<TitleBlock>,
    pub embedded_fonts: Option<bool>,
    pub embedded_files: Vec<EmbeddedFile>,
    pub parse_warnings: Vec<String>,
    pub bus_aliases: Vec<BusAlias>,
    pub lib_symbols: Vec<LibSymbol>,
    pub items: Vec<SchItem>,
    pub sheet_instances: Vec<SheetInstance>,
    pub symbol_instances: Vec<SymbolInstance>,
    // upstream: SCHEMATIC_SETTINGS::m_TextOffsetRatio (drawing.text_offset_ratio),
    // carried on the screen as the local stand-in for the schematic attached to
    // the KiCad screen during parsing; the loader stamps the project value.
    // parity_status: partial
    // local_kind: local-only-transitional
    // divergence: only this drawing setting is carried; the full settings object
    //   does not exist locally yet
    // local_only_reason: screen R-tree bounds (SCH_TEXT::GetTextOffset) need the
    //   project ratio before a live SCHEMATIC_SETTINGS owner exists
    // replaced_by: native SCHEMATIC_SETTINGS on the parsed schematic
    // remove_when: screen indexing reads settings from the live schematic owner
    pub text_offset_ratio: f64,
    // True only for the project root sheet's screen; the loader stamps
    // this after loading.
    pub is_root_screen: bool,
    // Number of sheet-path occurrences of this screen in the loaded
    // hierarchy (`SCH_SHEET_LIST` entries naming this screen's file).
    // Upstream's CLI load reinserts every symbol once per occurrence via
    // `SCH_SHEET_PATH::UpdateAllScreenReferences()` +
    // `SCH_SCREEN::Update()`, so the R-tree projection replays one
    // applied-value pass per occurrence; the loader stamps this after
    // building the hierarchy (parser default 1 for standalone screens).
    pub sheet_path_occurrences: usize,
    // upstream: default netclass schematic wire/bus widths in IU
    // (NETCLASS::GetWireWidth()/GetBusWidth()); -1 when the loaded project
    // leaves them unset, which upstream propagates into pen resolution at
    // R-tree insert time. The loader stamps the project values.
    pub default_wire_width_iu: i32,
    pub default_bus_width_iu: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Paper {
    pub kind: String,
    pub width: Option<f64>,
    pub height: Option<f64>,
    pub portrait: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    pub page: String,
    pub sheet: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TitleBlock {
    pub title: Option<String>,
    pub date: Option<String>,
    pub revision: Option<String>,
    pub company: Option<String>,
    pub comments: [Option<String>; 9],
}

impl Default for TitleBlock {
    fn default() -> Self {
        Self {
            title: None,
            date: None,
            revision: None,
            company: None,
            comments: std::array::from_fn(|_| None),
        }
    }
}

impl TitleBlock {
    pub fn comment(&self, comment_number: usize) -> Option<&str> {
        self.comments
            .get(comment_number - 1)
            .and_then(|value| value.as_deref())
    }

    pub fn comment_count(&self) -> usize {
        self.comments.iter().filter(|value| value.is_some()).count()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LibSymbol {
    pub lib_id: String,
    pub name: String,
    pub extends: Option<String>,
    pub power: bool,
    pub local_power: bool,
    pub body_styles_specified: bool,
    pub body_style_names: Vec<String>,
    pub has_demorgan: bool,
    pub pin_name_offset: Option<f64>,
    pub show_pin_names: bool,
    pub show_pin_numbers: bool,
    pub excluded_from_sim: bool,
    pub in_bom: bool,
    pub on_board: bool,
    pub in_pos_files: bool,
    pub duplicate_pin_numbers_are_jumpers: bool,
    pub jumper_pin_groups: Vec<BTreeSet<String>>,
    pub keywords: Option<String>,
    pub description: Option<String>,
    pub fp_filters_specified: bool,
    pub fp_filters: Vec<String>,
    pub locked_units: bool,
    pub properties: Vec<Property>,
    pub units: Vec<LibSymbolUnit>,
    pub embedded_fonts: Option<bool>,
    pub embedded_files: Vec<EmbeddedFile>,
}

impl LibSymbol {
    pub fn new(lib_id: String) -> Self {
        let name = lib_id
            .rsplit(':')
            .next()
            .unwrap_or(lib_id.as_str())
            .to_string();
        let mut properties = vec![
            Property::new(PropertyKind::SymbolReference, String::new()),
            Property::new(PropertyKind::SymbolValue, String::new()),
            Property::new(PropertyKind::SymbolFootprint, String::new()),
            Property::new(PropertyKind::SymbolDatasheet, String::new()),
            Property::new(PropertyKind::SymbolDescription, String::new()),
        ];
        for property in &mut properties {
            property.at = Some([0.0, 0.0]);
        }
        // upstream: SCH_FIELD(parent, id) sets Visible(true); file (hide yes)
        //   tokens override per-field during parsing
        Self {
            units: vec![LibSymbolUnit {
                name: format!("{name}_1_1"),
                unit_number: 1,
                body_style: 1,
                unit_name: None,
                draw_item_kinds: Vec::new(),
                draw_items: Vec::new(),
            }],
            lib_id,
            name,
            extends: None,
            power: false,
            local_power: false,
            body_styles_specified: false,
            body_style_names: Vec::new(),
            has_demorgan: false,
            pin_name_offset: Some(0.508),
            show_pin_names: true,
            show_pin_numbers: true,
            excluded_from_sim: false,
            in_bom: true,
            on_board: true,
            in_pos_files: true,
            duplicate_pin_numbers_are_jumpers: false,
            jumper_pin_groups: Vec::new(),
            keywords: None,
            description: None,
            fp_filters_specified: false,
            fp_filters: Vec::new(),
            locked_units: false,
            properties,
            embedded_fonts: None,
            embedded_files: Vec::new(),
        }
    }

    pub fn has_legacy_alternate_body_style(&self) -> bool {
        self.units.iter().any(|unit| unit.body_style > 1)
    }

    pub fn next_field_ordinal(&self) -> i32 {
        let property_ordinal = self.properties.iter().fold(42, |ordinal, property| {
            ordinal.max(property.sort_ordinal() + 1)
        });

        self.units.iter().fold(property_ordinal, |ordinal, unit| {
            unit.draw_items.iter().fold(ordinal, |ordinal, item| {
                ordinal.max(
                    item.field_ordinal
                        .map_or(ordinal, |item_ordinal| item_ordinal + 1),
                )
            })
        })
    }
}

// upstream: LIB_SYMBOL::UNIT_PIN_INFO
// parity_status: same
// local_kind: upstream-native
// divergence: none
// local_only_reason: none
// replaced_by: none
// remove_when: none
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnitPinInfo {
    pub unit_name: String,
    pub pin_numbers: Vec<String>,
}

// upstream: LIB_SYMBOL::LetterSubReference
// parity_status: same
// local_kind: upstream-native
// divergence: none
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub fn letter_sub_reference(mut unit: i32, initial_letter: char) -> String {
    let mut suffix = String::new();

    loop {
        let u = (unit - 1).rem_euclid(26);
        suffix.insert(
            0,
            char::from_u32(initial_letter as u32 + u as u32).unwrap_or('?'),
        );
        unit = (unit - u) / 26;

        if unit <= 0 {
            break;
        }
    }

    suffix
}

impl LibSymbol {
    // upstream: LIB_SYMBOL::GetShownDescription / cacheShownDescription
    // parity_status: partial
    // local_kind: upstream-native
    // divergence: returns the Description field text without resolving library-symbol text
    //   variables, and does not fall back to a derived symbol's root (schematic-embedded library
    //   symbols are already flattened)
    // local_only_reason: none
    // replaced_by: none
    // remove_when: none
    pub fn shown_description(&self) -> String {
        self.description.clone().unwrap_or_default()
    }

    // upstream: LIB_SYMBOL::GetUnitCount
    // parity_status: partial
    // local_kind: upstream-native
    // divergence: upstream stores `m_unitCount` while parsing sub-symbols; the local parser
    //   materializes one `LibSymbolUnit` per unit up to the highest parsed unit, so the count is
    //   read back from that list. Derived (`extends`) symbols are not redirected to their root.
    // local_only_reason: none
    // replaced_by: a parser-owned unit count field
    // remove_when: the parser records the unit count directly
    pub fn unit_count(&self) -> i32 {
        self.units
            .iter()
            .map(|unit| unit.unit_number)
            .max()
            .unwrap_or(0)
    }

    // upstream: LIB_SYMBOL::GetUnitDisplayName
    // parity_status: partial
    // local_kind: upstream-native
    // divergence: the translated `aLabel` "Unit %s" form is not supported; only the
    //   `aLabel == false` branch used by exporters is ported
    // local_only_reason: none
    // replaced_by: none
    // remove_when: none
    pub fn unit_display_name(&self, unit: i32) -> String {
        self.units
            .iter()
            .find(|candidate| candidate.unit_number == unit)
            .and_then(|candidate| candidate.unit_name.clone())
            .unwrap_or_else(|| letter_sub_reference(unit, 'A'))
    }

    // upstream: LIB_SYMBOL::GetGraphicalPins
    // parity_status: partial
    // local_kind: upstream-native
    // divergence: walks pins unit-by-unit in the parser's (unit, body style) order rather than
    //   upstream's single `m_drawings[SCH_PIN_T]` insertion order; derived symbols are not
    //   redirected to their root
    // local_only_reason: none
    // replaced_by: none
    // remove_when: none
    pub fn graphical_pins(&self, unit: i32, body_style: i32) -> Vec<&LibDrawItem> {
        self.units
            .iter()
            .flat_map(|candidate| candidate.draw_items.iter())
            .filter(|item| item.kind == "pin")
            .filter(|item| !(unit != 0 && item.unit_number != 0 && item.unit_number != unit))
            .filter(|item| {
                !(body_style != 0 && item.body_style != 0 && item.body_style != body_style)
            })
            .collect()
    }

    // upstream: LIB_SYMBOL::GetUnitPinInfo
    // parity_status: same
    // local_kind: upstream-native
    // divergence: walks pins unit-by-unit in the parser's (unit, body style) order rather than
    //   upstream's single `m_drawings[SCH_PIN_T]` insertion order; derived symbols are not
    //   redirected to their root. Upstream's position `std::sort` leaves equal-position
    //   (stacked) pin ties to implementation-defined sort instability (determinism.md #2,
    //   retired); ki2 breaks those ties deterministically by pin number, then parser order.
    // local_only_reason: none
    // replaced_by: none
    // remove_when: none
    pub fn unit_pin_info(&self) -> Vec<UnitPinInfo> {
        let unit_count = self.unit_count().max(1);
        let mut units = Vec::new();

        for unit_idx in 1..=unit_count {
            let mut pin_list = self.graphical_pins(unit_idx, 0);
            // upstream: std::sort by VECTOR2I position (integer IU);
            //   equal-position ties are upstream non-determinism
            //   (determinism.md #2), broken here by pin number then
            //   parser order.
            pin_list.sort_by(|a, b| {
                let pos = |pin: &LibDrawItem| {
                    let at = pin.at.unwrap_or([0.0, 0.0]);
                    (
                        (at[0] * 10_000.0).round() as i32,
                        (at[1] * 10_000.0).round() as i32,
                    )
                };
                pos(a).cmp(&pos(b)).then_with(|| a.number.cmp(&b.number))
            });

            let mut seen_numbers = std::collections::HashSet::new();
            let mut pin_numbers = Vec::new();

            for base_pin in pin_list {
                let number = base_pin.number.clone().unwrap_or_default();
                let stacked_valid = crate::string_utils::stacked_pin_notation_valid(&number);

                // The former expansion was never empty when valid
                // (the plain fallback yields the pin text itself),
                // so the validity check alone selects this branch.
                if stacked_valid {
                    for expanded_number in crate::string_utils::stacked_pin_notation_values(&number)
                    {
                        let number = expanded_number.into_owned();
                        if seen_numbers.insert(number.clone()) {
                            pin_numbers.push(number);
                        }
                    }

                    continue;
                }

                if !number.is_empty() && seen_numbers.insert(number.clone()) {
                    pin_numbers.push(number);
                }
            }

            units.push(UnitPinInfo {
                unit_name: self.unit_display_name(unit_idx),
                pin_numbers,
            });
        }

        units
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LibSymbolUnit {
    pub name: String,
    pub unit_number: i32,
    pub body_style: i32,
    pub unit_name: Option<String>,
    pub draw_item_kinds: Vec<String>,
    pub draw_items: Vec<LibDrawItem>,
}

// upstream: EDA_SHAPE::SetArcGeometry winding normalization — when the
//   input winding does not match the internal (increasing EDA_ANGLE)
//   winding, the calculated midpoint lands on the opposite arc side
//   and start/end are swapped so both representations compare equal
// parity_status: partial
// local_kind: upstream-native
// divergence: computed in f64 millimeters instead of integer IU
//   RotatePoint rounding (swap decision only; boundary cases within
//   rounding distance of the center could differ)
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub fn normalize_arc_winding(points: &mut [[f64; 2]]) {
    if points.len() != 3 {
        return;
    }
    let [s, m, e] = [points[0], points[1], points[2]];
    let d = 2.0 * (s[0] * (m[1] - e[1]) + m[0] * (e[1] - s[1]) + e[0] * (s[1] - m[1]));
    if d.abs() < 1e-12 {
        return;
    }
    let s_sq = s[0] * s[0] + s[1] * s[1];
    let m_sq = m[0] * m[0] + m[1] * m[1];
    let e_sq = e[0] * e[0] + e[1] * e[1];
    let center = [
        (s_sq * (m[1] - e[1]) + m_sq * (e[1] - s[1]) + e_sq * (s[1] - m[1])) / d,
        (s_sq * (e[0] - m[0]) + m_sq * (s[0] - e[0]) + e_sq * (m[0] - s[0])) / d,
    ];
    // upstream: CalcArcAngles + RotatePoint(start, center, -arcAngle/2)
    //   with EDA_ANGLE(vector) = atan2(dy, dx) in stored coordinates
    let angle_of = |p: [f64; 2]| (p[1] - center[1]).atan2(p[0] - center[0]);
    let start_angle = angle_of(s);
    let mut end_angle = angle_of(e);
    if end_angle == start_angle {
        end_angle = start_angle + std::f64::consts::TAU;
    }
    while end_angle < start_angle {
        end_angle += std::f64::consts::TAU;
    }
    let theta = -(end_angle - start_angle) / 2.0;
    let (sin_theta, cos_theta) = theta.sin_cos();
    let dx = s[0] - center[0];
    let dy = s[1] - center[1];
    let computed_mid = [
        center[0] + dx * cos_theta + dy * sin_theta,
        center[1] + dy * cos_theta - dx * sin_theta,
    ];
    let dist_to_given_mid = (computed_mid[0] - m[0]).powi(2) + (computed_mid[1] - m[1]).powi(2);
    let dist_to_center = (computed_mid[0] - center[0]).powi(2)
        + (computed_mid[1] - center[1]).powi(2);
    if dist_to_given_mid > dist_to_center {
        points.swap(0, 2);
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LibDrawItem {
    pub kind: String,
    pub is_private: bool,
    pub field_ordinal: Option<i32>,
    pub field_id: Option<i32>,
    pub unit_number: i32,
    pub body_style: i32,
    pub visible: bool,
    pub show_name: bool,
    pub can_autoplace: bool,
    pub at: Option<[f64; 2]>,
    pub angle: Option<f64>,
    pub points: Vec<[f64; 2]>,
    pub end: Option<[f64; 2]>,
    pub radius: Option<f64>,
    pub arc_center: Option<[f64; 2]>,
    pub arc_start_angle: Option<f64>,
    pub arc_end_angle: Option<f64>,
    pub length: Option<f64>,
    pub text: Option<String>,
    pub name: Option<String>,
    pub number: Option<String>,
    pub name_effects: Option<TextEffects>,
    pub number_effects: Option<TextEffects>,
    pub electrical_type: Option<String>,
    pub graphic_shape: Option<String>,
    pub alternates: BTreeMap<String, LibPinAlternate>,
    pub stroke: Option<Stroke>,
    pub fill: Option<Fill>,
    pub effects: Option<TextEffects>,
    pub margins: Option<[f64; 4]>,
}

impl LibDrawItem {
    pub fn new(kind: &str, unit_number: i32, body_style: i32) -> Self {
        let mut stroke = Stroke::new();
        stroke.width = Some(0.0);

        let (points, radius, arc_center, arc_start_angle, arc_end_angle, angle) = match kind {
            "arc" => (
                vec![[1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
                None,
                Some([0.0, 0.0]),
                Some(0.0),
                Some(90.0),
                None,
            ),
            "circle" => (vec![[0.0, 0.0]], Some(1.0), None, None, None, None),
            "text_box" => (Vec::new(), None, None, None, None, Some(0.0)),
            _ => (Vec::new(), None, None, None, None, None),
        };

        Self {
            kind: kind.to_string(),
            is_private: false,
            field_ordinal: None,
            field_id: None,
            unit_number,
            body_style,
            visible: true,
            show_name: false,
            can_autoplace: true,
            at: None,
            angle,
            points,
            end: None,
            radius,
            arc_center,
            arc_start_angle,
            arc_end_angle,
            length: None,
            text: None,
            name: None,
            number: None,
            name_effects: None,
            number_effects: None,
            electrical_type: None,
            graphic_shape: None,
            alternates: BTreeMap::new(),
            stroke: Some(stroke),
            fill: Some(Fill::new()),
            effects: None,
            margins: None,
        }
    }

    fn sort_type_rank(&self) -> i32 {
        match self.kind.as_str() {
            "arc" | "bezier" | "circle" | "polyline" | "rectangle" => 0,
            "field" => 1,
            "text" => 2,
            "text_box" => 3,
            "pin" => 4,
            _ => 5,
        }
    }

    fn sort_position(&self) -> [f64; 2] {
        if let Some(at) = self.at {
            return at;
        }

        if let Some(point) = self.points.first() {
            return *point;
        }

        [0.0, 0.0]
    }

    pub(crate) fn cmp_kicad_draw_order(&self, other: &Self) -> std::cmp::Ordering {
        // upstream: SCH_PIN::compare() as used by LIB_SYMBOL::AddDrawItem/GetGraphicalPins
        // parity_status: partial
        // local_kind: local-only-transitional
        // divergence: parsed fields project the native pin objects; values outside the parsed
        // pin model cannot participate in this comparison
        // local_only_reason: keeps parsed library pins in upstream enumeration order
        // replaced_by: native-equivalent LIB_SYMBOL pin sequence
        // remove_when: symbol pin ordering is read from the live-equivalent library owner
        if self.kind == "pin" && other.kind == "pin" {
            return self
                .unit_number
                .cmp(&other.unit_number)
                .then_with(|| self.body_style.cmp(&other.body_style))
                .then_with(|| self.is_private.cmp(&other.is_private))
                .then_with(|| {
                    compare_kicad_pin_numbers(self.number.as_deref(), other.number.as_deref())
                })
                .then_with(|| compare_optional_point_ius(self.at, other.at))
                .then_with(|| compare_optional_number(self.length, other.length))
                .then_with(|| compare_pin_orientation(self.angle, other.angle))
                .then_with(|| {
                    compare_pin_shape(
                        self.graphic_shape.as_deref(),
                        other.graphic_shape.as_deref(),
                    )
                })
                .then_with(|| {
                    compare_electrical_type(
                        self.electrical_type.as_deref(),
                        other.electrical_type.as_deref(),
                    )
                })
                .then_with(|| (!self.visible).cmp(&(!other.visible)))
                .then_with(|| {
                    compare_text_size(self.number_effects.as_ref(), other.number_effects.as_ref())
                })
                .then_with(|| {
                    compare_text_size(self.name_effects.as_ref(), other.name_effects.as_ref())
                })
                .then_with(|| compare_pin_alternates(&self.alternates, &other.alternates));
        }

        // A stable sort preserves insertion order when upstream compare() considers items equal.
        self.cmp(other)
    }

    pub(crate) fn kicad_pin_draw_order_key(&self) -> LibPinDrawOrderKey {
        LibPinDrawOrderKey {
            unit_number: self.unit_number,
            body_style: self.body_style,
            is_private: self.is_private,
            number: lib_pin_number_key(self.number.as_deref()),
            at_iu: self.at.map_or([0, 0], |point| {
                [
                    (point[0] * 10_000.0).round() as i64,
                    (point[1] * 10_000.0).round() as i64,
                ]
            }),
            length_iu: (self.length.unwrap_or(0.0) * 10_000.0).round() as i64,
            orientation_rank: pin_orientation_rank(self.angle),
            shape_rank: pin_shape_rank(self.graphic_shape.as_deref()),
            electrical_rank: pin_electrical_type_rank(self.electrical_type.as_deref()),
            not_visible: !self.visible,
            number_effects_iu: text_effects_size_iu(self.number_effects.as_ref()),
            name_effects_iu: text_effects_size_iu(self.name_effects.as_ref()),
            alternates: (
                self.alternates.len(),
                self.alternates
                    .values()
                    .map(|alternate| {
                        (
                            alternate.name.clone(),
                            pin_electrical_type_rank(Some(&alternate.electrical_type)),
                            pin_shape_rank(Some(&alternate.graphic_shape)),
                        )
                    })
                    .collect(),
            ),
        }
    }
}

impl Eq for LibDrawItem {}

impl Ord for LibDrawItem {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        use std::cmp::Ordering;

        self.sort_type_rank()
            .cmp(&other.sort_type_rank())
            .then_with(|| self.unit_number.cmp(&other.unit_number))
            .then_with(|| self.body_style.cmp(&other.body_style))
            .then_with(|| self.is_private.cmp(&other.is_private))
            .then_with(|| {
                self.sort_position()[0]
                    .partial_cmp(&other.sort_position()[0])
                    .unwrap_or(Ordering::Equal)
            })
            .then_with(|| {
                self.sort_position()[1]
                    .partial_cmp(&other.sort_position()[1])
                    .unwrap_or(Ordering::Equal)
            })
            .then_with(|| self.field_ordinal.cmp(&other.field_ordinal))
            .then_with(|| self.kind.cmp(&other.kind))
            .then_with(|| self.text.cmp(&other.text))
            .then_with(|| self.name.cmp(&other.name))
            .then_with(|| self.number.cmp(&other.number))
    }
}

// upstream: StrNumCmp(aPinNumber, bPinNumber)
// parity_status: partial
// local_kind: local-only-transitional
// divergence: ASCII digit runs use wrapping i32 arithmetic; KiCad uses wxIsdigit and C++ int
// local_only_reason: orders parsed library pins by KiCad's natural pin-number comparison
// replaced_by: native StrNumCmp over live pin-number strings
// remove_when: library pin ordering uses the live-equivalent library owner
#[derive(Clone)]
pub(crate) enum LibPinNumberChunk {
    Char(char),
    Num(char, i32),
}

impl PartialEq for LibPinNumberChunk {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (LibPinNumberChunk::Char(a), LibPinNumberChunk::Char(b)) => a == b,
            (LibPinNumberChunk::Num(_, a), LibPinNumberChunk::Num(_, b)) => a == b,
            _ => false,
        }
    }
}

impl Eq for LibPinNumberChunk {}

impl PartialOrd for LibPinNumberChunk {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for LibPinNumberChunk {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        match (self, other) {
            (LibPinNumberChunk::Char(a), LibPinNumberChunk::Char(b)) => a.cmp(b),
            (LibPinNumberChunk::Num(_, a), LibPinNumberChunk::Num(_, b)) => a.cmp(b),
            (LibPinNumberChunk::Num(first, _), LibPinNumberChunk::Char(b)) => first.cmp(b),
            (LibPinNumberChunk::Char(a), LibPinNumberChunk::Num(first, _)) => a.cmp(first),
        }
    }
}

fn lib_pin_number_key(number: Option<&str>) -> Option<Vec<LibPinNumberChunk>> {
    let number = number?;
    let mut chunks = Vec::new();
    let mut chars = number.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch.is_ascii_digit() {
            let first = ch;
            let mut value = ch as i32 - '0' as i32;
            while let Some(digit) = chars.peek().copied().filter(char::is_ascii_digit) {
                value = value.wrapping_mul(10).wrapping_add(digit as i32 - '0' as i32);
                chars.next();
            }
            chunks.push(LibPinNumberChunk::Num(first, value));
        } else {
            chunks.push(LibPinNumberChunk::Char(ch));
        }
    }
    Some(chunks)
}

/// Decorate-sort key for the pin-pin branch of
/// `LibDrawItem::cmp_kicad_draw_order` (SCH_PIN::compare()):
/// field order and per-field projections identical to the
/// comparator chain. Field order: unit, body style, private,
/// pin number, position IU, length IU, orientation rank,
/// shape rank, electrical rank, not-visible, number effects
/// size IU, name effects size IU, alternates (count first,
/// then per-alternate name/electrical/shape in map order).
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct LibPinDrawOrderKey {
    pub(crate) unit_number: i32,
    pub(crate) body_style: i32,
    pub(crate) is_private: bool,
    pub(crate) number: Option<Vec<LibPinNumberChunk>>,
    pub(crate) at_iu: [i64; 2],
    pub(crate) length_iu: i64,
    pub(crate) orientation_rank: u8,
    pub(crate) shape_rank: u8,
    pub(crate) electrical_rank: u8,
    pub(crate) not_visible: bool,
    pub(crate) number_effects_iu: i64,
    pub(crate) name_effects_iu: i64,
    pub(crate) alternates: (usize, Vec<(String, u8, u8)>),
}

fn compare_kicad_pin_numbers(left: Option<&str>, right: Option<&str>) -> std::cmp::Ordering {
    use std::cmp::Ordering;

    let (Some(left), Some(right)) = (left, right) else {
        return left.is_some().cmp(&right.is_some());
    };

    let mut left_chars = left.chars().peekable();
    let mut right_chars = right.chars().peekable();
    loop {
        match (left_chars.peek().copied(), right_chars.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(left_char), Some(right_char))
                if left_char.is_ascii_digit() && right_char.is_ascii_digit() =>
            {
                let mut left_value = 0_i32;
                while let Some(digit) = left_chars.peek().copied().filter(char::is_ascii_digit) {
                    left_value = left_value
                        .wrapping_mul(10)
                        .wrapping_add(digit as i32 - '0' as i32);
                    left_chars.next();
                }
                let mut right_value = 0_i32;
                while let Some(digit) = right_chars.peek().copied().filter(char::is_ascii_digit) {
                    right_value = right_value
                        .wrapping_mul(10)
                        .wrapping_add(digit as i32 - '0' as i32);
                    right_chars.next();
                }
                match left_value.cmp(&right_value) {
                    Ordering::Equal => {}
                    ordering => return ordering,
                }
                match (left_chars.peek().copied(), right_chars.peek().copied()) {
                    (None, None) => return Ordering::Equal,
                    (None, Some(_)) => return Ordering::Less,
                    (Some(_), None) => return Ordering::Greater,
                    (Some(left_char), Some(right_char)) => match left_char.cmp(&right_char) {
                        Ordering::Equal => {
                            left_chars.next();
                            right_chars.next();
                        }
                        ordering => return ordering,
                    },
                }
            }
            (Some(left_char), Some(right_char)) => match left_char.cmp(&right_char) {
                Ordering::Equal => {
                    left_chars.next();
                    right_chars.next();
                }
                ordering => return ordering,
            },
        }
    }
}

// upstream: SCH_PIN::compare() integer x/y position checks
// parity_status: partial
// local_kind: local-only-transitional
// divergence: converts parsed millimeters to IU with rounding
// local_only_reason: projects library pin position ordering
// replaced_by: live SCH_PIN positions
// remove_when: library pin ordering uses live pins
fn compare_optional_point_ius(
    left: Option<[f64; 2]>,
    right: Option<[f64; 2]>,
) -> std::cmp::Ordering {
    fn to_iu(point: Option<[f64; 2]>) -> [i64; 2] {
        point.map_or([0, 0], |point| {
            [
                (point[0] * 10_000.0).round() as i64,
                (point[1] * 10_000.0).round() as i64,
            ]
        })
    }
    to_iu(left).cmp(&to_iu(right))
}

// upstream: LIB_PIN::compare() length and text-size integer-IU checks
// parity_status: partial
// local_kind: local-only-transitional
// divergence: converts parsed millimeters to IU with rounding
// local_only_reason: compares parsed pin dimensions and text sizes
// replaced_by: native internal-unit values
// remove_when: library pin ordering uses live pin fields
fn compare_optional_number(left: Option<f64>, right: Option<f64>) -> std::cmp::Ordering {
    let left = (left.unwrap_or(0.0) * 10_000.0).round() as i64;
    let right = (right.unwrap_or(0.0) * 10_000.0).round() as i64;
    left.cmp(&right)
}

// upstream: LIB_PIN::compare() orientation enum comparison
// parity_status: partial
// local_kind: local-only-transitional
// divergence: projects parsed degree values to the native enum
// local_only_reason: orders parsed library pins
// replaced_by: native pin orientation enum
// remove_when: library pin ordering uses live pin fields
fn pin_orientation_rank(angle: Option<f64>) -> u8 {
    match angle.unwrap_or(0.0).rem_euclid(360.0) as i32 {
        180 => 1, // PIN_LEFT
        90 => 2,  // PIN_UP
        270 => 3, // PIN_DOWN
        _ => 0,   // PIN_RIGHT
    }
}

fn compare_pin_orientation(left: Option<f64>, right: Option<f64>) -> std::cmp::Ordering {
    pin_orientation_rank(left).cmp(&pin_orientation_rank(right))
}

// upstream: LIB_PIN::compare() graphic pin-shape enum comparison
// parity_status: partial
// local_kind: local-only-transitional
// divergence: unrecognized shape tokens fall back to LINE's rank
// local_only_reason: orders parsed library pins and alternates
// replaced_by: native graphic pin-shape enum
// remove_when: library pin ordering uses live pin fields
fn pin_shape_rank(shape: Option<&str>) -> u8 {
    match shape.unwrap_or("line") {
        "line" => 0,
        "inverted" => 1,
        "clock" => 2,
        "inverted_clock" => 3,
        "input_low" => 4,
        "clock_low" => 5,
        "output_low" => 6,
        "edge_clock_high" => 7,
        "non_logic" => 8,
        _ => 0,
    }
}

fn compare_pin_shape(left: Option<&str>, right: Option<&str>) -> std::cmp::Ordering {
    pin_shape_rank(left).cmp(&pin_shape_rank(right))
}

// upstream: LIB_PIN::compare() electrical type enum comparison
// parity_status: partial
// local_kind: local-only-transitional
// divergence: unrecognized type tokens fall back to INPUT's rank
// local_only_reason: orders parsed library pins and alternates
// replaced_by: native electrical type enum
// remove_when: library pin ordering uses live pin fields
fn pin_electrical_type_rank(kind: Option<&str>) -> u8 {
    match kind.unwrap_or("input") {
        "input" => 0,
        "output" => 1,
        "bidirectional" => 2,
        "tri_state" => 3,
        "passive" => 4,
        "free" => 5,
        "unspecified" => 6,
        "power_in" => 7,
        "power_out" => 8,
        "open_collector" => 9,
        "open_emitter" => 10,
        "no_connect" => 11,
        _ => 0,
    }
}

fn compare_electrical_type(left: Option<&str>, right: Option<&str>) -> std::cmp::Ordering {
    pin_electrical_type_rank(left).cmp(&pin_electrical_type_rank(right))
}

// upstream: LIB_PIN::compare() pin number/name text-size comparison
// parity_status: partial
// local_kind: local-only-transitional
// divergence: uses the first parsed font-size component
// local_only_reason: orders parsed library pins
// replaced_by: native pin text-size fields
// remove_when: library pin ordering uses live pin fields
fn text_effects_size_iu(effects: Option<&TextEffects>) -> i64 {
    let value = effects
        .and_then(|effects| effects.font_size)
        .unwrap_or([0.0, 0.0])[0];
    (value * 10_000.0).round() as i64
}

fn compare_text_size(
    left: Option<&TextEffects>,
    right: Option<&TextEffects>,
) -> std::cmp::Ordering {
    text_effects_size_iu(left).cmp(&text_effects_size_iu(right))
}

// upstream: LIB_PIN::compare() alternate count and ordered name/type/shape comparison
// parity_status: partial
// local_kind: local-only-transitional
// divergence: uses parsed BTreeMap iteration order
// local_only_reason: orders parsed library pins
// replaced_by: native alternate map comparison
// remove_when: library pin ordering uses live pin fields
fn compare_pin_alternates(
    left: &BTreeMap<String, LibPinAlternate>,
    right: &BTreeMap<String, LibPinAlternate>,
) -> std::cmp::Ordering {
    left.len().cmp(&right.len()).then_with(|| {
        left.values()
            .zip(right.values())
            .map(|(left, right)| {
                left.name
                    .cmp(&right.name)
                    .then_with(|| {
                        compare_electrical_type(
                            Some(&left.electrical_type),
                            Some(&right.electrical_type),
                        )
                    })
                    .then_with(|| {
                        compare_pin_shape(Some(&left.graphic_shape), Some(&right.graphic_shape))
                    })
            })
            .find(|ordering| *ordering != std::cmp::Ordering::Equal)
            .unwrap_or(std::cmp::Ordering::Equal)
    })
}

impl PartialOrd for LibDrawItem {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LibPinAlternate {
    pub name: String,
    pub electrical_type: String,
    pub graphic_shape: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SchItem {
    Junction(Junction),
    NoConnect(NoConnect),
    BusEntry(BusEntry),
    Wire(Line),
    Bus(Line),
    Polyline(Line),
    Label(Label),
    Text(Text),
    TextBox(TextBox),
    Table(Table),
    Image(Image),
    Shape(Shape),
    Symbol(Symbol),
    Sheet(Sheet),
    Group(Group),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Junction {
    pub at: [f64; 2],
    pub diameter: Option<f64>,
    pub color: Option<[f64; 4]>,
    pub uuid: Option<String>,
}

impl Junction {
    pub fn new() -> Self {
        Self {
            at: [0.0, 0.0],
            diameter: None,
            color: None,
            uuid: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct NoConnect {
    pub at: [f64; 2],
    pub size: f64,
    pub uuid: Option<String>,
}

impl NoConnect {
    pub fn new() -> Self {
        Self {
            at: [0.0, 0.0],
            size: 1.2192,
            uuid: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct BusEntry {
    pub at: [f64; 2],
    pub size: [f64; 2],
    pub has_stroke: bool,
    pub stroke: Option<Stroke>,
    pub uuid: Option<String>,
}

impl BusEntry {
    pub fn new() -> Self {
        let mut stroke = Stroke::new();
        stroke.width = Some(0.0);

        Self {
            at: [0.0, 0.0],
            size: [2.54, 2.54],
            has_stroke: false,
            stroke: Some(stroke),
            uuid: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub kind: LineKind,
    pub points: Vec<[f64; 2]>,
    pub has_stroke: bool,
    pub stroke: Option<Stroke>,
    pub uuid: Option<String>,
}

impl Line {
    pub fn new(kind: LineKind) -> Self {
        let mut stroke = Stroke::new();
        stroke.width = Some(0.0);

        Self {
            kind,
            points: vec![[0.0, 0.0], [0.0, 0.0]],
            has_stroke: false,
            stroke: Some(stroke),
            uuid: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    Wire,
    Bus,
    Polyline,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Label {
    pub kind: LabelKind,
    pub text: String,
    pub at: [f64; 2],
    pub angle: f64,
    pub spin: LabelSpin,
    pub shape: LabelShape,
    pub pin_length: Option<f64>,
    pub excluded_from_sim: bool,
    pub fields_autoplaced: FieldAutoplacement,
    pub visible: bool,
    pub has_effects: bool,
    pub effects: Option<TextEffects>,
    pub uuid: Option<String>,
    pub properties: Vec<Property>,
}

impl Label {
    pub fn new(kind: LabelKind, text: String) -> Self {
        let shape = match kind {
            LabelKind::Local => LabelShape::Input,
            LabelKind::Global => LabelShape::Bidirectional,
            LabelKind::Hierarchical => LabelShape::Input,
            LabelKind::Directive => LabelShape::Round,
        };
        let pin_length = match kind {
            LabelKind::Directive => Some(2.54),
            _ => None,
        };
        let properties = if matches!(kind, LabelKind::Global) {
            {
                let mut property = Property::new(
                    PropertyKind::GlobalLabelIntersheetRefs,
                    "${INTERSHEET_REFS}".to_string(),
                );
                property.visible = false;
                vec![property]
            }
        } else {
            Vec::new()
        };

        Self {
            kind,
            text,
            at: [0.0, 0.0],
            angle: 0.0,
            spin: LabelSpin::Right,
            shape,
            pin_length,
            excluded_from_sim: false,
            fields_autoplaced: FieldAutoplacement::None,
            visible: true,
            has_effects: false,
            effects: None,
            uuid: None,
            properties,
        }
    }

    pub fn next_field_ordinal(&self) -> i32 {
        self.properties.iter().fold(42, |ordinal, property| {
            ordinal.max(property.sort_ordinal() + 1)
        })
    }

    pub fn set_position(&mut self, at: [f64; 2]) {
        let delta = [at[0] - self.at[0], at[1] - self.at[1]];
        self.at = at;

        for property in &mut self.properties {
            if let Some(property_at) = property.at.as_mut() {
                property_at[0] += delta[0];
                property_at[1] += delta[1];
            }
        }
    }

    pub fn set_angle(&mut self, angle: f64) {
        self.angle = angle;
    }

    pub fn set_spin(&mut self, spin: LabelSpin) {
        self.spin = spin;
    }

    // Upstream parity: reduced local analogue for the `SCH_LABEL_BASE::AutoplaceFields()`
    // intersheet-ref branch. This is not a 1:1 port because the current model lacks KiCad's text
    // bounding-box and pen-width geometry, so it uses an estimated label run length instead of
    // `GetBodyBoundingBox()` / `GetTextOffset()`. It exists so visible default intersheet refs no
    // longer stay stacked on the label position during loader refresh.
    pub fn autoplace_intersheet_refs_field(&mut self) {
        let Some(intersheet_refs) = self
            .properties
            .iter_mut()
            .find(|property| property.kind == PropertyKind::GlobalLabelIntersheetRefs)
        else {
            return;
        };

        let margin = 2.54;
        let label_len = (self.text.chars().count().max(1) as f64 * 1.27) + margin;
        intersheet_refs.at = Some(match self.spin {
            LabelSpin::Left => [self.at[0] - label_len, self.at[1]],
            LabelSpin::Up => [self.at[0], self.at[1] - label_len],
            LabelSpin::Right => [self.at[0] + label_len, self.at[1]],
            LabelSpin::Bottom => [self.at[0], self.at[1] + label_len],
        });
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabelKind {
    Local,
    Global,
    Hierarchical,
    Directive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabelShape {
    Input,
    Output,
    Bidirectional,
    TriState,
    Unspecified,
    Dot,
    Round,
    Diamond,
    Rectangle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabelSpin {
    Right,
    Up,
    Left,
    Bottom,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Text {
    pub kind: TextKind,
    pub text: String,
    pub at: [f64; 3],
    pub excluded_from_sim: bool,
    pub fields_autoplaced: FieldAutoplacement,
    pub visible: bool,
    pub has_effects: bool,
    pub effects: Option<TextEffects>,
    pub uuid: Option<String>,
}

impl Text {
    pub fn new(kind: TextKind, text: String) -> Self {
        Self {
            kind,
            text,
            at: [0.0, 0.0, 0.0],
            excluded_from_sim: false,
            fields_autoplaced: FieldAutoplacement::None,
            visible: true,
            has_effects: false,
            effects: None,
            uuid: None,
        }
    }

    pub fn set_position(&mut self, at: [f64; 2]) {
        self.at[0] = at[0];
        self.at[1] = at[1];
    }

    pub fn set_angle(&mut self, angle: f64) {
        self.at[2] = angle;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextKind {
    Text,
    TextBox,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TextBox {
    pub text: String,
    pub at: [f64; 2],
    pub angle: f64,
    pub end: [f64; 2],
    pub excluded_from_sim: bool,
    pub visible: bool,
    pub has_effects: bool,
    pub effects: Option<TextEffects>,
    pub stroke: Option<Stroke>,
    pub fill: Option<Fill>,
    pub margins: Option<[f64; 4]>,
    pub uuid: Option<String>,
}

impl TextBox {
    pub fn new() -> Self {
        let mut stroke = Stroke::new();
        stroke.width = Some(0.0);

        Self {
            text: String::new(),
            at: [0.0, 0.0],
            angle: 0.0,
            end: [0.0, 0.0],
            excluded_from_sim: false,
            visible: true,
            has_effects: false,
            effects: None,
            stroke: Some(stroke),
            fill: Some(Fill::new()),
            margins: None,
            uuid: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TableCell {
    pub text: String,
    pub row: usize,
    pub column: usize,
    pub at: [f64; 2],
    pub angle: f64,
    pub end: [f64; 2],
    pub excluded_from_sim: bool,
    pub visible: bool,
    pub has_effects: bool,
    pub effects: Option<TextEffects>,
    pub stroke: Option<Stroke>,
    pub fill: Option<Fill>,
    pub col_span: i32,
    pub row_span: i32,
    pub margins: Option<[f64; 4]>,
    pub uuid: Option<String>,
}

impl TableCell {
    pub fn new() -> Self {
        let mut stroke = Stroke::new();
        stroke.width = Some(0.0);

        Self {
            text: String::new(),
            row: 0,
            column: 0,
            at: [0.0, 0.0],
            angle: 0.0,
            end: [0.0, 0.0],
            excluded_from_sim: false,
            visible: true,
            has_effects: false,
            effects: None,
            stroke: Some(stroke),
            fill: Some(Fill::new()),
            col_span: 1,
            row_span: 1,
            margins: None,
            uuid: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StrokeStyle {
    Default,
    Dash,
    Dot,
    DashDot,
    DashDotDot,
    Solid,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Stroke {
    pub width: Option<f64>,
    pub style: StrokeStyle,
    pub color: Option<[f64; 4]>,
}

impl Stroke {
    pub fn new() -> Self {
        Self {
            width: None,
            style: StrokeStyle::Default,
            color: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FillType {
    None,
    Outline,
    Background,
    Color,
    Hatch,
    ReverseHatch,
    CrossHatch,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Fill {
    pub fill_type: FillType,
    pub color: Option<[f64; 4]>,
}

impl Fill {
    pub fn new() -> Self {
        Self {
            fill_type: FillType::None,
            color: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct TextEffects {
    pub font_face: Option<String>,
    pub font_size: Option<[f64; 2]>,
    pub thickness: Option<f64>,
    pub bold: bool,
    pub italic: bool,
    pub color: Option<[f64; 4]>,
    pub line_spacing: Option<f64>,
    pub h_justify: TextHJustify,
    pub v_justify: TextVJustify,
    pub hyperlink: Option<String>,
    pub hidden: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextHJustify {
    Left,
    #[default]
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextVJustify {
    Top,
    #[default]
    Center,
    Bottom,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    pub default_line_width: f64,
    pub column_count: Option<i32>,
    pub column_widths: Vec<f64>,
    pub row_heights: Vec<f64>,
    pub cells: Vec<TableCell>,
    pub border_external: bool,
    pub border_header: bool,
    pub border_stroke: Stroke,
    pub separators_rows: bool,
    pub separators_cols: bool,
    pub separators_stroke: Stroke,
    pub uuid: Option<String>,
}

impl Table {
    pub fn new(default_line_width: f64) -> Self {
        let mut border_stroke = Stroke::new();
        border_stroke.width = Some(default_line_width);
        let mut separators_stroke = Stroke::new();
        separators_stroke.width = Some(default_line_width);

        Self {
            default_line_width,
            column_count: None,
            column_widths: Vec::new(),
            row_heights: Vec::new(),
            cells: Vec::new(),
            border_external: true,
            border_header: true,
            border_stroke,
            separators_rows: true,
            separators_cols: true,
            separators_stroke,
            uuid: None,
        }
    }

    pub fn add_cell(&mut self, cell: TableCell) {
        let mut cell = cell;
        let (row, column) = self.next_available_cell_slot();
        cell.row = row;
        cell.column = column;
        self.cells.push(cell);
    }

    pub fn get_cell(&self, row: usize, column: usize) -> Option<&TableCell> {
        self.cells.iter().find(|cell| {
            let row_span = cell.row_span.max(1) as usize;
            let col_span = cell.col_span.max(1) as usize;
            row >= cell.row
                && row < cell.row + row_span
                && column >= cell.column
                && column < cell.column + col_span
        })
    }

    pub fn row_count(&self) -> usize {
        self.cells
            .iter()
            .map(|cell| cell.row + cell.row_span.max(1) as usize)
            .max()
            .unwrap_or(0)
    }

    fn next_available_cell_slot(&self) -> (usize, usize) {
        let column_count = self.column_count.unwrap_or(1).max(1) as usize;
        let mut row = 0usize;
        loop {
            for column in 0..column_count {
                if self.get_cell(row, column).is_none() {
                    return (row, column);
                }
            }

            row += 1;
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    pub at: [f64; 2],
    pub scale: f64,
    pub data: Option<String>,
    pub uuid: Option<String>,
}

impl Image {
    pub fn new() -> Self {
        Self {
            at: [0.0, 0.0],
            scale: 1.0,
            data: None,
            uuid: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    pub kind: ShapeKind,
    pub points: Vec<[f64; 2]>,
    pub radius: Option<f64>,
    pub corner_radius: Option<f64>,
    pub has_stroke: bool,
    pub has_fill: bool,
    pub stroke: Option<Stroke>,
    pub fill: Option<Fill>,
    pub excluded_from_sim: bool,
    pub in_bom: bool,
    pub on_board: bool,
    pub dnp: bool,
    pub uuid: Option<String>,
    pub hatch_lines: Vec<[[f64; 2]; 2]>,
    pub hatch_dirty: bool,
}

impl Shape {
    pub fn new(kind: ShapeKind) -> Self {
        let mut stroke = Stroke::new();
        stroke.width = Some(0.0);

        let (points, radius) = match kind {
            ShapeKind::Arc => (vec![[0.0, 0.0], [0.0, 0.0], [0.0, 0.0]], None),
            ShapeKind::Circle => (vec![[0.0, 0.0]], Some(0.0)),
            ShapeKind::Rectangle => (vec![[0.0, 0.0], [0.0, 0.0]], None),
            ShapeKind::Bezier => (vec![[0.0, 0.0], [0.0, 0.0], [0.0, 0.0], [0.0, 0.0]], None),
            ShapeKind::Polyline | ShapeKind::RuleArea => (Vec::new(), None),
        };

        Self {
            kind,
            points,
            radius,
            corner_radius: None,
            has_stroke: false,
            has_fill: false,
            stroke: Some(stroke),
            fill: Some(Fill::new()),
            excluded_from_sim: false,
            in_bom: true,
            on_board: true,
            dnp: false,
            uuid: None,
            hatch_lines: Vec::new(),
            hatch_dirty: true,
        }
    }

    // Upstream parity: reduced local analogue for `EDA_SHAPE::UpdateHatching()`. This is not a
    // 1:1 port of KiCad's polygon/hole cache because the current shape model still lacks
    // `SHAPE_POLY_SET`-style geometry ownership, but it now keeps current-screen hatch refresh as
    // real cached line state instead of a no-op. Remaining divergence is limited to the missing
    // polygon/knockout cache and fuller geometry exactness.
    pub fn update_hatching(&mut self) {
        if !self.hatch_dirty {
            return;
        }

        let Some(fill) = self.fill.as_ref() else {
            return;
        };

        let slopes: &[f64] = match fill.fill_type {
            FillType::Hatch => &[-1.0],
            FillType::ReverseHatch => &[1.0],
            FillType::CrossHatch => &[-1.0, 1.0],
            _ => return,
        };

        let spacing = self
            .stroke
            .as_ref()
            .and_then(|stroke| stroke.width)
            .unwrap_or(0.0)
            * 10.0;

        if spacing <= 0.0 {
            return;
        }

        let bbox = match self.hatch_bounds() {
            Some(bounds) => bounds,
            None => return,
        };

        self.hatch_lines.clear();

        let width = bbox[1][0] - bbox[0][0];
        let height = bbox[1][1] - bbox[0][1];
        let major_axis = width.max(height);
        let line_span = width + height;
        let step = if major_axis > spacing * 100.0 {
            major_axis / 100.0
        } else {
            spacing
        };

        let mut offset = 0.0;
        while offset <= line_span {
            for slope in slopes {
                for segment in self.clipped_hatch_segments(bbox, *slope, offset) {
                    self.hatch_lines.push(segment);
                }
            }

            offset += step;
        }

        self.hatch_dirty = false;
    }

    fn hatch_bounds(&self) -> Option<[[f64; 2]; 2]> {
        match self.kind {
            ShapeKind::Arc | ShapeKind::Bezier => None,
            ShapeKind::Circle => {
                let center = *self.points.first()?;
                let radius = self.radius?;
                Some([
                    [center[0] - radius, center[1] - radius],
                    [center[0] + radius, center[1] + radius],
                ])
            }
            ShapeKind::Rectangle => {
                let start = *self.points.first()?;
                let end = *self.points.get(1)?;
                Some([
                    [start[0].min(end[0]), start[1].min(end[1])],
                    [start[0].max(end[0]), start[1].max(end[1])],
                ])
            }
            ShapeKind::Polyline | ShapeKind::RuleArea => {
                if self.points.len() < 3 {
                    return None;
                }

                let mut min_x = self.points[0][0];
                let mut min_y = self.points[0][1];
                let mut max_x = self.points[0][0];
                let mut max_y = self.points[0][1];

                for point in &self.points[1..] {
                    min_x = min_x.min(point[0]);
                    min_y = min_y.min(point[1]);
                    max_x = max_x.max(point[0]);
                    max_y = max_y.max(point[1]);
                }

                Some([[min_x, min_y], [max_x, max_y]])
            }
        }
    }

    // Upstream parity: reduced local helper for the line-segment half of
    // `EDA_SHAPE::UpdateHatching()`. This is not a 1:1 port of KiCad's polygon clipping because
    // the current model still clips only against an axis-aligned bounding box, but it exists so
    // hatch lines span the full current bounds instead of the previous truncated half-box path.
    fn clipped_hatch_segments(
        &self,
        bbox: [[f64; 2]; 2],
        slope: f64,
        offset: f64,
    ) -> Vec<[[f64; 2]; 2]> {
        if matches!(self.kind, ShapeKind::Circle) {
            return self
                .clipped_circle_hatch_segment(slope, offset)
                .into_iter()
                .collect();
        }

        if matches!(self.kind, ShapeKind::Polyline | ShapeKind::RuleArea) {
            return self.clipped_polygon_hatch_segments(slope, offset);
        }

        let min_x = bbox[0][0];
        let min_y = bbox[0][1];
        let max_x = bbox[1][0];
        let max_y = bbox[1][1];

        let mut points = Vec::with_capacity(4);

        if slope < 0.0 {
            let sum = min_x + min_y + offset;
            Self::push_hatch_intersection(
                &mut points,
                [min_x, sum - min_x],
                min_x,
                min_y,
                max_x,
                max_y,
            );
            Self::push_hatch_intersection(
                &mut points,
                [max_x, sum - max_x],
                min_x,
                min_y,
                max_x,
                max_y,
            );
            Self::push_hatch_intersection(
                &mut points,
                [sum - min_y, min_y],
                min_x,
                min_y,
                max_x,
                max_y,
            );
            Self::push_hatch_intersection(
                &mut points,
                [sum - max_y, max_y],
                min_x,
                min_y,
                max_x,
                max_y,
            );
        } else {
            let diff = (min_y - max_x) + offset;
            Self::push_hatch_intersection(
                &mut points,
                [min_x, diff + min_x],
                min_x,
                min_y,
                max_x,
                max_y,
            );
            Self::push_hatch_intersection(
                &mut points,
                [max_x, diff + max_x],
                min_x,
                min_y,
                max_x,
                max_y,
            );
            Self::push_hatch_intersection(
                &mut points,
                [min_y - diff, min_y],
                min_x,
                min_y,
                max_x,
                max_y,
            );
            Self::push_hatch_intersection(
                &mut points,
                [max_y - diff, max_y],
                min_x,
                min_y,
                max_x,
                max_y,
            );
        }

        if points.len() < 2 {
            return Vec::new();
        }

        let first = points[0];
        let last = points[points.len() - 1];

        if (first[0] - last[0]).abs() < 1e-9 && (first[1] - last[1]).abs() < 1e-9 {
            return Vec::new();
        }

        let mut segment = [first, last];

        if matches!(self.kind, ShapeKind::Rectangle) {
            self.clip_rounded_rectangle_segment(bbox, &mut segment);
        }

        if (segment[0][0] - segment[1][0]).abs() < 1e-9
            && (segment[0][1] - segment[1][1]).abs() < 1e-9
        {
            return Vec::new();
        }

        vec![segment]
    }

    // Upstream parity: reduced local helper for the circle subset of
    // `EDA_SHAPE::UpdateHatching()`. This is not a full polygon-cache port, but it exists so
    // circle hatch lines clip to the actual circle instead of the previous bounding-box fallback.
    fn clipped_circle_hatch_segment(&self, slope: f64, offset: f64) -> Option<[[f64; 2]; 2]> {
        let center = *self.points.first()?;
        let radius = self.radius?;

        if radius <= 0.0 {
            return None;
        }

        let (midpoint, distance) = if slope < 0.0 {
            let sum = (center[0] - radius) + (center[1] - radius) + offset;
            let distance = (sum - (center[0] + center[1])) / std::f64::consts::SQRT_2;
            (
                [
                    center[0] + (sum - center[0] - center[1]) / 2.0,
                    center[1] + (sum - center[0] - center[1]) / 2.0,
                ],
                distance,
            )
        } else {
            let diff = (center[1] - radius) - (center[0] + radius) + offset;
            let distance = (diff - (center[1] - center[0])) / std::f64::consts::SQRT_2;
            (
                [
                    (center[0] + center[1] - diff) / 2.0,
                    (center[0] + center[1] + diff) / 2.0,
                ],
                distance,
            )
        };

        if distance.abs() > radius {
            return None;
        }

        let half_length = (radius.powi(2) - distance.powi(2)).sqrt();
        let direction = if slope < 0.0 {
            [
                1.0 / std::f64::consts::SQRT_2,
                -1.0 / std::f64::consts::SQRT_2,
            ]
        } else {
            [
                1.0 / std::f64::consts::SQRT_2,
                1.0 / std::f64::consts::SQRT_2,
            ]
        };

        Some([
            [
                midpoint[0] - (half_length * direction[0]),
                midpoint[1] - (half_length * direction[1]),
            ],
            [
                midpoint[0] + (half_length * direction[0]),
                midpoint[1] + (half_length * direction[1]),
            ],
        ])
    }

    fn push_hatch_intersection(
        points: &mut Vec<[f64; 2]>,
        point: [f64; 2],
        min_x: f64,
        min_y: f64,
        max_x: f64,
        max_y: f64,
    ) {
        let x = point[0];
        let y = point[1];

        let within =
            x >= min_x - 1e-9 && x <= max_x + 1e-9 && y >= min_y - 1e-9 && y <= max_y + 1e-9;

        if !within {
            return;
        }

        if points
            .iter()
            .any(|existing| (existing[0] - x).abs() < 1e-9 && (existing[1] - y).abs() < 1e-9)
        {
            return;
        }

        points.push([x, y]);
    }

    // Upstream parity: reduced local helper for the rounded-rectangle subset of
    // `EDA_SHAPE::UpdateHatching()`. This is not a full `ROUNDRECT` polygon port, but it exists so
    // hatch lines respect parsed rectangle corner radius instead of running through the corner
    // cutouts inside the reduced line-cache model.
    fn clip_rounded_rectangle_segment(&self, bbox: [[f64; 2]; 2], segment: &mut [[f64; 2]; 2]) {
        let Some(mut radius) = self.corner_radius else {
            return;
        };

        let min_x = bbox[0][0];
        let min_y = bbox[0][1];
        let max_x = bbox[1][0];
        let max_y = bbox[1][1];
        let width = max_x - min_x;
        let height = max_y - min_y;

        radius = radius.min(width / 2.0).min(height / 2.0);
        if radius <= 0.0 {
            return;
        }

        for endpoint_index in 0..2 {
            let point = segment[endpoint_index];
            if Self::point_in_rounded_rect(point, bbox, radius) {
                continue;
            }

            let center = [
                if point[0] < min_x + radius {
                    min_x + radius
                } else {
                    max_x - radius
                },
                if point[1] < min_y + radius {
                    min_y + radius
                } else {
                    max_y - radius
                },
            ];

            let intersections =
                Self::line_circle_intersections(segment[0], segment[1], center, radius);
            let replacement = if endpoint_index == 0 {
                intersections.into_iter().min_by(|a, b| {
                    let da = (a[0] - segment[0][0]).hypot(a[1] - segment[0][1]);
                    let db = (b[0] - segment[0][0]).hypot(b[1] - segment[0][1]);
                    da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
                })
            } else {
                intersections.into_iter().max_by(|a, b| {
                    let da = (a[0] - segment[0][0]).hypot(a[1] - segment[0][1]);
                    let db = (b[0] - segment[0][0]).hypot(b[1] - segment[0][1]);
                    da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
                })
            };

            if let Some(point) =
                replacement.filter(|point| Self::point_in_rounded_rect(*point, bbox, radius))
            {
                segment[endpoint_index] = point;
            }
        }
    }

    fn point_in_rounded_rect(point: [f64; 2], bbox: [[f64; 2]; 2], radius: f64) -> bool {
        let min_x = bbox[0][0];
        let min_y = bbox[0][1];
        let max_x = bbox[1][0];
        let max_y = bbox[1][1];

        if point[0] < min_x - 1e-9
            || point[0] > max_x + 1e-9
            || point[1] < min_y - 1e-9
            || point[1] > max_y + 1e-9
        {
            return false;
        }

        if point[0] >= min_x + radius && point[0] <= max_x - radius
            || point[1] >= min_y + radius && point[1] <= max_y - radius
        {
            return true;
        }

        let center = [
            if point[0] < min_x + radius {
                min_x + radius
            } else {
                max_x - radius
            },
            if point[1] < min_y + radius {
                min_y + radius
            } else {
                max_y - radius
            },
        ];

        let dx = point[0] - center[0];
        let dy = point[1] - center[1];
        (dx * dx) + (dy * dy) <= radius.powi(2) + 1e-9
    }

    fn line_circle_intersections(
        start: [f64; 2],
        end: [f64; 2],
        center: [f64; 2],
        radius: f64,
    ) -> Vec<[f64; 2]> {
        let dx = end[0] - start[0];
        let dy = end[1] - start[1];
        let fx = start[0] - center[0];
        let fy = start[1] - center[1];

        let a = (dx * dx) + (dy * dy);
        if a <= 0.0 {
            return Vec::new();
        }

        let b = 2.0 * ((fx * dx) + (fy * dy));
        let c = (fx * fx) + (fy * fy) - radius.powi(2);
        let discriminant = (b * b) - (4.0 * a * c);

        if discriminant < 0.0 {
            return Vec::new();
        }

        let root = discriminant.sqrt();
        let mut points = Vec::with_capacity(2);

        for t in [(-b - root) / (2.0 * a), (-b + root) / (2.0 * a)] {
            if !(0.0 - 1e-9..=1.0 + 1e-9).contains(&t) {
                continue;
            }

            let point = [start[0] + (t * dx), start[1] + (t * dy)];
            if points.iter().any(|existing: &[f64; 2]| {
                (existing[0] - point[0]).abs() < 1e-9 && (existing[1] - point[1]).abs() < 1e-9
            }) {
                continue;
            }

            points.push(point);
        }

        points
    }

    // Upstream parity: reduced local helper for the filled-polyline/rule-area subset of
    // `EDA_SHAPE::UpdateHatching()`. This is not a full `SHAPE_POLY_SET` port because it still
    // ignores holes/knockouts, but it clips hatch lines against the actual outline instead of the
    // previous bounding-box fallback and preserves multiple interior spans when they occur.
    fn clipped_polygon_hatch_segments(&self, slope: f64, offset: f64) -> Vec<[[f64; 2]; 2]> {
        if self.points.len() < 3 {
            return Vec::new();
        }

        let mut intersections = Vec::new();

        for index in 0..self.points.len() {
            let start = self.points[index];
            let end = self.points[(index + 1) % self.points.len()];
            if let Some(point) = Self::line_segment_hatch_intersection(start, end, slope, offset) {
                if intersections.iter().any(|existing: &[f64; 2]| {
                    (existing[0] - point[0]).abs() < 1e-9 && (existing[1] - point[1]).abs() < 1e-9
                }) {
                    continue;
                }
                intersections.push(point);
            }
        }

        if intersections.len() < 2 {
            return Vec::new();
        }

        let mut decorated_intersections: Vec<(f64, [f64; 2])> = intersections
            .into_iter()
            .map(|point| {
                (
                    if slope < 0.0 {
                        point[0] - point[1]
                    } else {
                        point[0] + point[1]
                    },
                    point,
                )
            })
            .collect();
        decorated_intersections.sort_by(|a, b| {
            a.0.partial_cmp(&b.0)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let intersections: Vec<[f64; 2]> = decorated_intersections
            .into_iter()
            .map(|(_key, point)| point)
            .collect();

        let mut segments = Vec::new();
        for pair in intersections.chunks(2) {
            if pair.len() < 2 {
                continue;
            }
            if (pair[0][0] - pair[1][0]).abs() < 1e-9 && (pair[0][1] - pair[1][1]).abs() < 1e-9 {
                continue;
            }
            segments.push([pair[0], pair[1]]);
        }

        segments
    }

    fn line_segment_hatch_intersection(
        start: [f64; 2],
        end: [f64; 2],
        slope: f64,
        offset: f64,
    ) -> Option<[f64; 2]> {
        let (start_value, end_value, target) = if slope < 0.0 {
            (start[0] + start[1], end[0] + end[1], offset)
        } else {
            (start[1] - start[0], end[1] - end[0], offset)
        };

        let delta = end_value - start_value;
        if delta.abs() < 1e-9 {
            return None;
        }

        let t = (target - start_value) / delta;
        if !(0.0 - 1e-9..=1.0 + 1e-9).contains(&t) {
            return None;
        }

        Some([
            start[0] + ((end[0] - start[0]) * t),
            start[1] + ((end[1] - start[1]) * t),
        ])
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShapeKind {
    Polyline,
    Arc,
    Circle,
    Rectangle,
    Bezier,
    RuleArea,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Symbol {
    pub lib_id: String,
    pub lib_name: Option<String>,
    pub lib_symbol: Option<LibSymbol>,
    pub sim_model: Option<SimModel>,
    pub prefix: String,
    pub in_netlist: bool,
    pub at: [f64; 2],
    pub angle: f64,
    pub mirror: Option<MirrorAxis>,
    pub unit: Option<i32>,
    pub body_style: Option<i32>,
    pub excluded_from_sim: bool,
    pub in_bom: bool,
    pub on_board: bool,
    pub in_pos_files: bool,
    pub dnp: bool,
    pub fields_autoplaced: FieldAutoplacement,
    pub uuid: Option<String>,
    pub properties: Vec<Property>,
    pub instances: Vec<SymbolLocalInstance>,
    pub pins: Vec<SymbolPin>,
    // upstream: SCH_SYMBOL::UpdatePins() has run against the attached
    //   library symbol (placed pin children carry bound_lib_pin_index)
    pub pins_bound: bool,
    pub occurrence_base: Option<Box<SymbolOccurrenceBase>>,
    // upstream: field texts as appended at parse time (the
    //   EE_RTREE insert-time EDA_TEXT box cache is measured then;
    //   later loader migrations must not retroactively change the
    //   initial/linked index rectangles)
    // parity_status: partial
    // local_kind: local-only-transitional
    // divergence: snapshot taken at parse completion instead of
    //   live EDA_TEXT cache state on SCH_FIELD objects
    // local_only_reason: supplies parse-time field texts for the
    //   reduced screen R-tree replay
    // replaced_by: live SCH_FIELD text-box cache
    // remove_when: screen indexing consumes live symbol objects
    pub parse_time_state: Option<Box<SymbolOccurrenceBase>>,
}

impl Symbol {
    pub fn new() -> Self {
        let mut properties = vec![
            Property::new(PropertyKind::SymbolReference, String::new()),
            Property::new(PropertyKind::SymbolValue, String::new()),
            Property::new(PropertyKind::SymbolFootprint, String::new()),
            Property::new(PropertyKind::SymbolDatasheet, String::new()),
            Property::new(PropertyKind::SymbolDescription, String::new()),
        ];
        for property in &mut properties {
            property.at = Some([0.0, 0.0]);
        }
        Self {
            lib_id: String::new(),
            lib_name: None,
            lib_symbol: None,
            sim_model: None,
            prefix: "U".to_string(),
            in_netlist: true,
            at: [0.0, 0.0],
            angle: 0.0,
            mirror: None,
            unit: Some(1),
            body_style: Some(1),
            excluded_from_sim: false,
            in_bom: true,
            on_board: true,
            in_pos_files: true,
            dnp: false,
            fields_autoplaced: FieldAutoplacement::None,
            uuid: None,
            properties,
            instances: Vec::new(),
            pins: Vec::new(),
            pins_bound: false,
            occurrence_base: None,
            parse_time_state: None,
        }
    }

    pub fn set_field_text(&mut self, kind: PropertyKind, value: String) {
        let existing = self
            .properties
            .iter_mut()
            .find(|property| property.kind == kind)
            .expect("placed symbols start with mandatory fields");
        existing.id = kind.default_field_id().or(existing.id);
        existing.key = kind.canonical_key().to_string();
        existing.value = value;

        if kind == PropertyKind::SymbolReference {
            self.update_prefix_from_reference();
        }
    }

    pub fn set_position(&mut self, at: [f64; 2]) {
        let delta = [at[0] - self.at[0], at[1] - self.at[1]];
        self.at = at;

        for property in &mut self.properties {
            if let Some(property_at) = property.at.as_mut() {
                property_at[0] += delta[0];
                property_at[1] += delta[1];
            }
        }
    }

    pub fn set_angle(&mut self, angle: f64) {
        self.angle = angle;
    }

    pub fn update_prefix_from_reference(&mut self) {
        let Some(reference) = self
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolReference)
            .map(|property| property.value.replace('~', " "))
        else {
            return;
        };

        self.in_netlist = !reference.starts_with('#');

        let trimmed = reference
            .trim()
            .trim_end_matches(|ch: char| ch.is_ascii_digit() || matches!(ch, '?' | '*'))
            .trim();

        self.prefix = trimmed.to_string();
    }

    pub fn next_field_ordinal(&self) -> i32 {
        self.properties.iter().fold(42, |ordinal, property| {
            ordinal.max(property.sort_ordinal() + 1)
        })
    }

    // Upstream parity: local support for loader-side occurrence refresh. KiCad keeps this state on
    // its owning schematic/screen objects rather than a Rust-side snapshot, so this helper is not
    // 1:1 upstream. It exists to restore the symbol's non-occurrence baseline before reapplying
    // selected instance and current-variant state during load/current-sheet switching.
    pub fn capture_occurrence_base(&mut self) {
        self.occurrence_base = Some(Box::new(SymbolOccurrenceBase {
            unit: self.unit,
            excluded_from_sim: self.excluded_from_sim,
            in_bom: self.in_bom,
            on_board: self.on_board,
            in_pos_files: self.in_pos_files,
            dnp: self.dnp,
            properties: self.properties.clone(),
            sim_model: self.sim_model.clone(),
        }));
    }

    // upstream: none (parse-time snapshot for the reduced R-tree
    //   replay; see parse_time_state field)
    // parity_status: partial
    // local_kind: local-only-transitional
    // divergence: snapshot at parse completion instead of live
    //   EDA_TEXT cache state
    // local_only_reason: supplies parse-time field texts for the
    //   initial/linked index rectangles
    // replaced_by: live SCH_FIELD text-box cache
    // remove_when: screen indexing consumes live symbol objects
    pub fn capture_parse_time_state(&mut self) {
        self.parse_time_state = Some(Box::new(SymbolOccurrenceBase {
            unit: self.unit,
            excluded_from_sim: self.excluded_from_sim,
            in_bom: self.in_bom,
            on_board: self.on_board,
            in_pos_files: self.in_pos_files,
            dnp: self.dnp,
            properties: self.properties.clone(),
            sim_model: self.sim_model.clone(),
        }));
    }

    // Upstream parity: local support for loader-side occurrence refresh. This helper is not a 1:1
    // upstream function; it restores the Rust-side snapshot captured by `capture_occurrence_base`
    // so instance/variant refresh can start from a stable non-occurrence baseline.
    pub fn restore_occurrence_base(&mut self) {
        let Some(base) = self.occurrence_base.as_ref() else {
            return;
        };

        self.unit = base.unit;
        self.excluded_from_sim = base.excluded_from_sim;
        self.in_bom = base.in_bom;
        self.on_board = base.on_board;
        self.in_pos_files = base.in_pos_files;
        self.dnp = base.dnp;
        self.properties = base.properties.clone();
        self.sim_model = base.sim_model.clone();
    }

    pub fn sync_sim_model_from_properties(&mut self) {
        let value_binding = self
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolValue)
            .and_then(|property| match property.value.as_str() {
                "${SIM.PARAMS}" => Some(SimValueBinding::Params),
                "${SIM.NAME}" => Some(SimValueBinding::Name),
                _ => None,
            });
        let device = self
            .properties
            .iter()
            .find(|property| property.key == "Sim.Device")
            .map(|property| property.value.clone());
        let explicit_model_type = self
            .properties
            .iter()
            .find(|property| property.key == "Sim.Type")
            .map(|property| property.value.clone());
        let explicit_library = self
            .properties
            .iter()
            .find(|property| property.key == "Sim.Library")
            .map(|property| property.value.clone());
        let has_explicit_library = explicit_library.is_some();
        let explicit_name = self
            .properties
            .iter()
            .find(|property| property.key == "Sim.Name")
            .map(|property| property.value.clone());
        let has_explicit_name = explicit_name.is_some();
        let ibis_pin = self
            .properties
            .iter()
            .find(|property| property.key == "Sim.Ibis.Pin")
            .map(|property| property.value.clone());
        let ibis_model = self
            .properties
            .iter()
            .find(|property| property.key == "Sim.Ibis.Model")
            .map(|property| property.value.clone());
        let ibis_diff = self
            .properties
            .iter()
            .find(|property| property.key == "Sim.Ibis.Diff")
            .is_some_and(|property| property.value.trim() == "1");
        let params = self
            .properties
            .iter()
            .find(|property| property.key == "Sim.Params")
            .map(|property| property.value.clone());
        let param_pairs = params
            .as_deref()
            .map(parse_sim_param_pairs)
            .unwrap_or_default();
        let param_values = param_pairs.iter().cloned().collect::<BTreeMap<_, _>>();
        let model_type = explicit_model_type.or_else(|| {
            param_values
                .get("type")
                .filter(|value| !value.is_empty())
                .cloned()
        });
        let library = explicit_library.or_else(|| {
            param_values
                .get("lib")
                .filter(|value| !value.is_empty())
                .cloned()
        });
        let name = explicit_name.or_else(|| {
            param_values
                .get("model")
                .filter(|value| !value.is_empty())
                .cloned()
        });
        let pin_pairs = self
            .properties
            .iter()
            .find(|property| property.key == "Sim.Pins")
            .map(|property| parse_sim_pin_pairs(&property.value))
            .unwrap_or_default();
        let pins = pin_pairs.iter().cloned().collect::<BTreeMap<_, _>>();
        let origin = if device
            .as_deref()
            .is_some_and(|device| device.trim() == "IBIS")
            || ibis_diff
            || ibis_pin.is_some()
            || ibis_model.is_some()
        {
            Some(SimModelOrigin::Ibis)
        } else if library.is_some() || (has_explicit_library && has_explicit_name) {
            Some(SimModelOrigin::LibraryReference)
        } else if device.as_deref() == Some("SPICE") {
            Some(SimModelOrigin::RawSpice)
        } else if is_supported_builtin_sim_type(device.as_deref(), model_type.as_deref()) {
            Some(SimModelOrigin::BuiltIn)
        } else if value_binding.is_some() {
            Some(SimModelOrigin::InferredValue)
        } else if device.is_some()
            || ibis_diff
            || library.is_some()
            || name.is_some()
            || params.is_some()
            || !pins.is_empty()
        {
            Some(SimModelOrigin::Fields)
        } else {
            None
        };

        if device.is_none()
            && model_type.is_none()
            && library.is_none()
            && name.is_none()
            && ibis_pin.is_none()
            && ibis_model.is_none()
            && !ibis_diff
            && params.is_none()
            && pins.is_empty()
        {
            self.sim_model = None;
            return;
        }

        self.sim_model = Some(SimModel {
            device,
            model_type,
            library,
            name,
            ibis_pin,
            ibis_model,
            ibis_diff,
            params,
            param_pairs,
            param_values,
            pin_pairs,
            pins,
            value_binding,
            stored_value: None,
            enabled: !self.excluded_from_sim,
            origin,
            resolved_library: None,
            resolved_name: None,
            resolved_kind: None,
            resolved_model_type: None,
            resolved_ibis_model_type: None,
            resolved_ibis_diff_pin: None,
            generated_pin_names: Vec::new(),
            generated_param_pairs: Vec::new(),
        });
    }
}

fn is_supported_builtin_sim_type(device: Option<&str>, model_type: Option<&str>) -> bool {
    let Some(device) = device else {
        return false;
    };

    let device = device.trim();
    let model_type = model_type.unwrap_or("").trim();

    matches!(
        (device, model_type),
        ("R", "" | "POT" | "=")
            | ("C" | "L", "" | "=")
            | ("K", "")
            | ("TLINE", "" | "RLGC")
            | ("SW", "V" | "I")
            | ("D", "")
            | ("NPN" | "PNP", "VBIC" | "GUMMELPOON" | "HICUM2" | "HICUML2")
            | ("NJFET" | "PJFET", "SHICHMANHODGES" | "PARKERSKELLERN")
            | ("NMES" | "PMES", "STATZ" | "YTTERDAL" | "HFET1" | "HFET2")
            | (
                "NMOS" | "PMOS",
                "VDMOS"
                    | "MOS1"
                    | "MOS2"
                    | "MOS3"
                    | "BSIM1"
                    | "BSIM2"
                    | "MOS6"
                    | "BSIM3"
                    | "MOS9"
                    | "B4SOI"
                    | "BSIM4"
                    | "B3SOIFD"
                    | "B3SOIDD"
                    | "B3SOIPD"
                    | "HISIM2"
                    | "HISIMHV1"
                    | "HISIMHV2"
            )
            | (
                "V" | "I",
                "DC" | "SIN"
                    | "PULSE"
                    | "EXP"
                    | "AM"
                    | "SFFM"
                    | "PWL"
                    | "WHITENOISE"
                    | "PINKNOISE"
                    | "BURSTNOISE"
                    | "RANDUNIFORM"
                    | "RANDGAUSSIAN"
                    | "RANDEXP"
                    | "RANDPOISSON"
                    | "TRNOISE"
                    | "TRRANDOM"
                    | "="
            )
            | ("E" | "F" | "G" | "H" | "SUBCKT" | "XSPICE", "")
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimValueBinding {
    Value,
    Params,
    Name,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SymbolOccurrenceBase {
    pub unit: Option<i32>,
    pub excluded_from_sim: bool,
    pub in_bom: bool,
    pub on_board: bool,
    pub in_pos_files: bool,
    pub dnp: bool,
    pub properties: Vec<Property>,
    pub sim_model: Option<SimModel>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SheetOccurrenceBase {
    pub excluded_from_sim: bool,
    pub in_bom: bool,
    pub on_board: bool,
    pub dnp: bool,
    pub properties: Vec<Property>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimModelOrigin {
    Fields,
    RawSpice,
    BuiltIn,
    LibraryReference,
    Ibis,
    InferredValue,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimLibraryKind {
    Spice,
    Ibis,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SimLibrarySource {
    Filesystem(PathBuf),
    SchematicEmbedded { name: String },
    SymbolEmbedded { name: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedSimLibrary {
    pub source: SimLibrarySource,
    pub kind: SimLibraryKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolvedSimModelKind {
    SpiceModel,
    SpiceSubckt,
    IbisComponent,
    IbisDriverDc,
    IbisDriverRect,
    IbisDriverPrbs,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimModel {
    pub device: Option<String>,
    pub model_type: Option<String>,
    pub library: Option<String>,
    pub name: Option<String>,
    pub ibis_pin: Option<String>,
    pub ibis_model: Option<String>,
    pub ibis_diff: bool,
    pub params: Option<String>,
    pub param_pairs: Vec<(String, String)>,
    pub param_values: BTreeMap<String, String>,
    pub pin_pairs: Vec<(String, String)>,
    pub pins: BTreeMap<String, String>,
    pub value_binding: Option<SimValueBinding>,
    pub stored_value: Option<String>,
    pub enabled: bool,
    pub origin: Option<SimModelOrigin>,
    pub resolved_library: Option<ResolvedSimLibrary>,
    pub resolved_name: Option<String>,
    pub resolved_kind: Option<ResolvedSimModelKind>,
    pub resolved_model_type: Option<String>,
    pub resolved_ibis_model_type: Option<String>,
    pub resolved_ibis_diff_pin: Option<String>,
    pub generated_pin_names: Vec<String>,
    pub generated_param_pairs: Vec<(String, Option<String>)>,
}

fn skip_sim_whitespace(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    while chars.peek().is_some_and(|ch| ch.is_whitespace()) {
        chars.next();
    }
}

fn parse_sim_bare_token(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> String {
    let mut token = String::new();

    while let Some(ch) = chars.peek().copied() {
        if ch.is_whitespace() || ch == '=' {
            break;
        }

        token.push(ch);
        chars.next();
    }

    token
}

fn parse_sim_quoted_token(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> String {
    let mut token = String::new();

    while let Some(ch) = chars.next() {
        if ch == '"' {
            break;
        }

        if ch == '\\' {
            if let Some(escaped) = chars.next() {
                token.push(escaped);
            }
        } else {
            token.push(ch);
        }
    }

    token
}

pub(crate) fn parse_sim_param_pairs(params: &str) -> Vec<(String, String)> {
    let mut values = Vec::new();
    let mut chars = params.chars().peekable();

    while chars.peek().is_some() {
        skip_sim_whitespace(&mut chars);

        let key = parse_sim_bare_token(&mut chars);

        if key.is_empty() {
            break;
        }

        if chars.next_if_eq(&'=').is_none() {
            values.push((key, "1".to_string()));
            continue;
        }

        let value = if chars.next_if_eq(&'"').is_some() {
            parse_sim_quoted_token(&mut chars)
        } else {
            parse_sim_bare_token(&mut chars)
        };

        values.push((key, normalize_sim_param_value(&value)));
    }

    values
}

fn normalize_sim_param_value(value: &str) -> String {
    normalize_sim_si_value(value).unwrap_or_else(|| value.to_string())
}

fn normalize_sim_si_value(value: &str) -> Option<String> {
    let trimmed = value.trim();

    if trimmed.is_empty() {
        return None;
    }

    let split_at = trimmed
        .find(|ch: char| !(ch.is_ascii_digit() || matches!(ch, '.' | ',' | ' ')))
        .unwrap_or(trimmed.len());
    let (mantissa, suffix) = trimmed.split_at(split_at);

    if mantissa.is_empty() {
        return None;
    }

    let normalized_mantissa = normalize_sim_si_mantissa(mantissa)?;
    let normalized_suffix = normalize_sim_si_suffix(suffix.trim())?;

    Some(format!("{normalized_mantissa}{normalized_suffix}"))
}

fn normalize_sim_si_suffix(suffix: &str) -> Option<String> {
    // upstream: SIM_VALUE_PARSER SI grammar accepts only a single
    //   unit-prefix char (a f p n u m k K M G T P E) or µ/μ after the
    //   significand (garbageSuffix<SI> is empty); anything else
    //   ("1Meg", "1MEG", "4.7nF") fails the parse and the value is
    //   stored verbatim (verified against kicad-cli spice export:
    //   roff=1MEG and roff=1meg round-trip unchanged)
    if suffix.is_empty() {
        return Some(String::new());
    }

    if suffix == "µ" || suffix == "μ" {
        return Some("u".to_string());
    }

    let mut chars = suffix.chars();
    let first = chars.next().unwrap();
    if chars.next().is_some()
        || !matches!(
            first,
            'a' | 'f' | 'p' | 'n' | 'u' | 'm' | 'k' | 'K' | 'M' | 'G' | 'T' | 'P' | 'E'
        )
    {
        return None;
    }

    Some(
        suffix
            .chars()
            .map(|ch| match ch {
                'µ' | 'μ' => 'u',
                _ => ch,
            })
            .collect(),
    )
}

fn normalize_sim_si_mantissa(mantissa: &str) -> Option<String> {
    let mut compact = mantissa.replace(' ', "");

    if compact.is_empty() {
        return None;
    }

    let mut ambiguous_separator: Option<char> = None;
    let mut thousands_separator: Option<char> = None;
    let mut thousands_found = false;
    let mut decimal_separator: Option<char> = None;
    let mut decimal_found = false;
    let mut digits = 0usize;
    let chars = compact.chars().collect::<Vec<_>>();

    for index in (0..chars.len()).rev() {
        let ch = chars[index];

        if ch.is_ascii_digit() {
            digits += 1;
            continue;
        }

        if !matches!(ch, '.' | ',') {
            return None;
        }

        match (decimal_separator, thousands_separator, ambiguous_separator) {
            (Some(decimal), Some(thousands), _) => {
                if ch == decimal {
                    if thousands_found || decimal_found {
                        return None;
                    }

                    decimal_found = true;
                } else if ch == thousands {
                    if digits != 3 {
                        return None;
                    }

                    thousands_found = true;
                } else {
                    return None;
                }
            }
            (None, None, Some(ambiguous)) => {
                if ch == ambiguous {
                    thousands_separator = Some(ambiguous);
                    thousands_found = true;
                    decimal_separator = Some(if ch == '.' { ',' } else { '.' });
                } else {
                    decimal_separator = Some(ambiguous);
                    decimal_found = true;
                    thousands_separator = Some(ch);
                    thousands_found = true;
                }
            }
            _ => {
                if (index == 1 && chars[0] == '0') || digits != 3 {
                    decimal_separator = Some(ch);
                    decimal_found = true;
                    thousands_separator = Some(if ch == '.' { ',' } else { '.' });
                } else {
                    ambiguous_separator = Some(ch);
                }
            }
        }

        digits = 0;
    }

    if decimal_separator.is_none() && thousands_separator.is_none() {
        decimal_separator = Some('.');
        thousands_separator = Some(',');
    }

    if let Some(thousands) = thousands_separator {
        compact = compact.replace(thousands, "");
    }

    if let Some(decimal) = decimal_separator {
        compact = compact
            .chars()
            .map(|ch| if ch == decimal { '.' } else { ch })
            .collect();
    }

    Some(compact)
}

fn parse_sim_pin_pairs(pins: &str) -> Vec<(String, String)> {
    let mut values = Vec::new();
    let mut chars = pins.chars().peekable();

    while chars.peek().is_some() {
        skip_sim_whitespace(&mut chars);

        let symbol_pin = parse_sim_bare_token(&mut chars);

        if symbol_pin.is_empty() {
            break;
        }

        if chars.next_if_eq(&'=').is_none() {
            continue;
        }

        let model_pin = if chars.next_if_eq(&'"').is_some() {
            parse_sim_quoted_token(&mut chars)
        } else {
            parse_sim_bare_token(&mut chars)
        };

        values.push((symbol_pin, model_pin));
    }

    values
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sheet {
    pub at: [f64; 2],
    pub size: [f64; 2],
    pub border_width: f64,
    pub border_color: Option<[f64; 4]>,
    pub background_color: Option<[f64; 4]>,
    pub excluded_from_sim: bool,
    pub in_bom: bool,
    pub on_board: bool,
    pub dnp: bool,
    pub fields_autoplaced: FieldAutoplacement,
    pub uuid: Option<String>,
    pub properties: Vec<Property>,
    pub pins: Vec<SheetPin>,
    pub instances: Vec<SheetLocalInstance>,
    pub occurrence_base: Option<Box<SheetOccurrenceBase>>,
}

impl Sheet {
    pub fn new() -> Self {
        Self {
            at: [0.0, 0.0],
            size: [0.0, 0.0],
            border_width: 0.0,
            border_color: None,
            background_color: None,
            excluded_from_sim: false,
            in_bom: true,
            on_board: true,
            dnp: false,
            fields_autoplaced: FieldAutoplacement::Auto,
            uuid: None,
            properties: vec![
                Property::new(PropertyKind::SheetName, String::new()),
                Property::new(PropertyKind::SheetFile, String::new()),
            ],
            pins: Vec::new(),
            instances: Vec::new(),
            occurrence_base: None,
        }
    }

    pub fn set_position(&mut self, at: [f64; 2]) {
        let delta = [at[0] - self.at[0], at[1] - self.at[1]];
        self.at = at;

        for pin in &mut self.pins {
            pin.at[0] += delta[0];
            pin.at[1] += delta[1];
        }
    }

    pub fn set_size(&mut self, size: [f64; 2]) {
        self.size = size;

        for pin in &mut self.pins {
            pin.constrain_on_sheet_edge(self.at, self.size, false);
        }
    }

    pub fn name(&self) -> Option<&str> {
        self.properties
            .iter()
            .find(|property| property.kind == PropertyKind::SheetName)
            .map(|property| property.value.as_str())
    }

    pub fn filename(&self) -> Option<String> {
        self.properties
            .iter()
            .find(|property| property.kind == PropertyKind::SheetFile)
            .map(|property| property.value.replace('\\', "/"))
    }

    pub fn is_vertical_orientation(&self) -> bool {
        self.size[1] > self.size[0]
    }

    pub fn next_field_ordinal(&self) -> i32 {
        self.properties.iter().fold(42, |ordinal, property| {
            ordinal.max(property.sort_ordinal() + 1)
        })
    }

    // Upstream parity: local support for loader-side sheet occurrence refresh. KiCad keeps this
    // state on its owning project/sheet objects rather than a Rust snapshot, so this helper is not
    // 1:1 upstream. It exists to restore the sheet's non-variant baseline before reapplying live
    // current-variant state in the current model.
    pub fn capture_occurrence_base(&mut self) {
        self.occurrence_base = Some(Box::new(SheetOccurrenceBase {
            excluded_from_sim: self.excluded_from_sim,
            in_bom: self.in_bom,
            on_board: self.on_board,
            dnp: self.dnp,
            properties: self.properties.clone(),
        }));
    }

    // Upstream parity: local support for loader-side sheet occurrence refresh. This helper is not
    // a 1:1 upstream function; it restores the Rust-side snapshot captured by
    // `capture_occurrence_base` so variant refresh can start from a stable baseline.
    pub fn restore_occurrence_base(&mut self) {
        let Some(base) = self.occurrence_base.as_ref() else {
            return;
        };

        self.excluded_from_sim = base.excluded_from_sim;
        self.in_bom = base.in_bom;
        self.on_board = base.on_board;
        self.dnp = base.dnp;
        self.properties = base.properties.clone();
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::{
        BusEntry, FieldAutoplacement, FillType, Junction, Label, LabelKind, LabelShape, LabelSpin,
        LibDrawItem, LibSymbol, LibSymbolUnit, Line, LineKind, NoConnect, Property, PropertyKind,
        Shape, ShapeKind, Sheet, SheetLocalInstance, SheetPin, SheetPinShape, SheetSide,
        SimModelOrigin, SimValueBinding, StrokeStyle, Symbol, SymbolLocalInstance, SymbolPin,
        Table, TableCell, Text, TextBox, TextKind, normalize_arc_winding,
    };

    fn lib_pin(unit: i32, body_style: i32, number: &str, at: [f64; 2]) -> LibDrawItem {
        let mut pin = LibDrawItem::new("pin", unit, body_style);
        pin.number = Some(number.to_string());
        pin.at = Some(at);
        pin
    }

    fn lib_unit(unit_number: i32, body_style: i32, items: Vec<LibDrawItem>) -> LibSymbolUnit {
        LibSymbolUnit {
            name: format!("U_{unit_number}_{body_style}"),
            unit_number,
            body_style,
            unit_name: None,
            draw_item_kinds: items.iter().map(|item| item.kind.clone()).collect(),
            draw_items: items,
        }
    }

    #[test]
    fn letter_sub_reference_matches_kicad_suffixes() {
        let suffixes: Vec<String> = [1, 2, 26, 27, 52, 53, 702, 703]
            .into_iter()
            .map(|unit| super::letter_sub_reference(unit, 'A'))
            .collect();
        assert_eq!(suffixes, ["A", "B", "Z", "AA", "AZ", "BA", "ZZ", "AAA"]);
        assert_eq!(super::letter_sub_reference(3, 'a'), "c");
    }

    #[test]
    fn unit_pin_info_names_units_and_orders_pins_like_get_unit_pin_info() {
        let mut symbol = LibSymbol::new("Lib:QUAD".to_string());
        symbol.units = vec![
            lib_unit(
                1,
                1,
                vec![
                    lib_pin(1, 1, "3", [5.0, 0.0]),
                    lib_pin(1, 1, "1", [0.0, 2.0]),
                    lib_pin(1, 1, "2", [0.0, -2.0]),
                    // Common to every unit (unit 0).
                    lib_pin(0, 1, "[7-8]", [-5.0, 0.0]),
                    lib_pin(0, 1, "8", [9.0, 9.0]),
                ],
            ),
            lib_unit(1, 2, vec![lib_pin(1, 2, "1", [0.0, 2.0])]),
            lib_unit(2, 1, vec![lib_pin(2, 1, "4", [0.0, 0.0])]),
        ];
        symbol.units[2].unit_name = Some("Power".to_string());

        let info = symbol.unit_pin_info();
        assert_eq!(info.len(), 2);
        assert_eq!(info[0].unit_name, "A");
        assert_eq!(info[0].pin_numbers, ["7", "8", "2", "1", "3"]);
        assert_eq!(info[1].unit_name, "Power");
        assert_eq!(info[1].pin_numbers, ["7", "8", "4"]);
    }

    #[test]
    fn normalize_arc_winding_swaps_reversed_arcs_only() {
        // upstream: EDA_SHAPE::SetArcGeometry — Device:L-style reversed
        //   arc (start/end swapped relative to internal winding) flips
        let mut reversed = [[0.0, -1.27], [0.6323, -1.905], [0.0, -2.54]];
        normalize_arc_winding(&mut reversed);
        assert_eq!(reversed, [[0.0, -2.54], [0.6323, -1.905], [0.0, -1.27]]);

        let mut canonical = [[0.0, -2.54], [0.6323, -1.905], [0.0, -1.27]];
        normalize_arc_winding(&mut canonical);
        assert_eq!(canonical, [[0.0, -2.54], [0.6323, -1.905], [0.0, -1.27]]);

        // semicircle from the parser fixture: already canonical
        let mut semicircle = [[0.0, 0.0], [1.0, -1.0], [2.0, 0.0]];
        normalize_arc_winding(&mut semicircle);
        assert_eq!(semicircle, [[0.0, 0.0], [1.0, -1.0], [2.0, 0.0]]);
    }

    #[test]
    fn unit_pin_info_emits_one_unit_for_symbols_without_units() {
        let symbol = LibSymbol::new("Lib:EMPTY".to_string());
        let info = symbol.unit_pin_info();
        assert_eq!(info.len(), 1);
        assert_eq!(info[0].unit_name, "A");
        assert!(info[0].pin_numbers.is_empty());
    }

    fn push_lib_draw_item(symbol: &mut LibSymbol, item: LibDrawItem) {
        for unit_number in 1..=item.unit_number.max(1) {
            for body_style in 1..=item.body_style.max(1) {
                if symbol.units.iter().any(|existing| {
                    existing.unit_number == unit_number && existing.body_style == body_style
                }) {
                    continue;
                }

                let unit_name = symbol
                    .units
                    .iter()
                    .find(|existing| existing.unit_number == unit_number)
                    .and_then(|existing| existing.unit_name.clone());

                symbol.units.push(LibSymbolUnit {
                    name: format!("{}_{}_{}", symbol.name, unit_number, body_style),
                    unit_number,
                    body_style,
                    unit_name,
                    draw_item_kinds: Vec::new(),
                    draw_items: Vec::new(),
                });
            }
        }

        symbol
            .units
            .sort_by_key(|unit| (unit.unit_number, unit.body_style));
        let materialized_unit_number = item.unit_number.max(1);
        let materialized_body_style = item.body_style.max(1);
        let index = symbol
            .units
            .iter()
            .position(|existing| {
                existing.unit_number == materialized_unit_number
                    && existing.body_style == materialized_body_style
            })
            .expect("materialized lib symbol unit must exist");
        symbol.units[index].draw_item_kinds.push(item.kind.clone());
        symbol.units[index].draw_items.push(item);
    }

    #[test]
    fn placed_symbols_start_with_mandatory_fields() {
        let symbol = Symbol::new();

        assert_eq!(symbol.prefix, "U");
        assert!(symbol.in_netlist);
        assert_eq!(symbol.unit, Some(1));
        assert_eq!(symbol.body_style, Some(1));
        assert_eq!(
            symbol
                .properties
                .iter()
                .map(|property| property.kind)
                .collect::<Vec<_>>(),
            vec![
                PropertyKind::SymbolReference,
                PropertyKind::SymbolValue,
                PropertyKind::SymbolFootprint,
                PropertyKind::SymbolDatasheet,
                PropertyKind::SymbolDescription,
            ]
        );
        assert_eq!(symbol.next_field_ordinal(), 42);
    }

    #[test]
    fn reference_updates_refresh_symbol_prefix() {
        let mut symbol = Symbol::new();

        symbol.set_field_text(PropertyKind::SymbolReference, "J12".to_string());
        assert_eq!(symbol.prefix, "J");
        assert!(symbol.in_netlist);

        symbol.set_field_text(PropertyKind::SymbolReference, "TP?".to_string());
        assert_eq!(symbol.prefix, "TP");
        assert!(symbol.in_netlist);

        symbol.set_field_text(PropertyKind::SymbolReference, "#PWR01".to_string());
        assert_eq!(symbol.prefix, "#PWR");
        assert!(!symbol.in_netlist);

        symbol.set_field_text(PropertyKind::SymbolReference, "".to_string());
        assert_eq!(symbol.prefix, "");
        assert!(symbol.in_netlist);
    }

    #[test]
    fn shared_symbol_field_setter_preserves_mandatory_identity() {
        let mut symbol = Symbol::new();

        symbol.set_field_text(PropertyKind::SymbolValue, "10k".to_string());
        symbol.set_field_text(
            PropertyKind::SymbolFootprint,
            "Resistor_SMD:R_0603".to_string(),
        );

        let value = symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolValue)
            .expect("value field");
        assert_eq!(value.id, Some(2));
        assert_eq!(value.key, "Value");
        assert_eq!(value.value, "10k");

        let footprint = symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolFootprint)
            .expect("footprint field");
        assert_eq!(footprint.id, Some(3));
        assert_eq!(footprint.key, "Footprint");
        assert_eq!(footprint.value, "Resistor_SMD:R_0603");
    }

    #[test]
    fn symbol_syncs_structured_sim_model_fields() {
        let mut symbol = Symbol::new();
        symbol.properties.push(Property::new_named(
            PropertyKind::User,
            "Sim.Device",
            "SPICE".to_string(),
            false,
        ));
        symbol.properties.push(Property::new_named(
            PropertyKind::User,
            "Sim.Params",
            r#"type="Q" model="BC\"547" lib="models.lib""#.to_string(),
            false,
        ));
        symbol.properties.push(Property::new_named(
            PropertyKind::User,
            "Sim.Library",
            "models.kicad_sim".to_string(),
            false,
        ));
        symbol.properties.push(Property::new_named(
            PropertyKind::User,
            "Sim.Name",
            "2N3904".to_string(),
            false,
        ));
        symbol.properties.push(Property::new_named(
            PropertyKind::User,
            "Sim.Ibis.Pin",
            "A1".to_string(),
            false,
        ));
        symbol.properties.push(Property::new_named(
            PropertyKind::User,
            "Sim.Ibis.Model",
            "TX_MODEL".to_string(),
            false,
        ));
        symbol.properties.push(Property::new_named(
            PropertyKind::User,
            "Sim.Ibis.Diff",
            "1".to_string(),
            false,
        ));
        symbol.properties.push(Property::new_named(
            PropertyKind::User,
            "Sim.Pins",
            "1=1 2=2".to_string(),
            false,
        ));

        symbol.sync_sim_model_from_properties();

        assert_eq!(
            symbol
                .sim_model
                .as_ref()
                .and_then(|sim_model| sim_model.device.as_deref()),
            Some("SPICE")
        );
        assert_eq!(
            symbol
                .sim_model
                .as_ref()
                .and_then(|sim_model| sim_model.library.as_deref()),
            Some("models.kicad_sim")
        );
        assert_eq!(
            symbol
                .sim_model
                .as_ref()
                .and_then(|sim_model| sim_model.name.as_deref()),
            Some("2N3904")
        );
        assert_eq!(
            symbol
                .sim_model
                .as_ref()
                .and_then(|sim_model| sim_model.ibis_pin.as_deref()),
            Some("A1")
        );
        assert_eq!(
            symbol
                .sim_model
                .as_ref()
                .and_then(|sim_model| sim_model.ibis_model.as_deref()),
            Some("TX_MODEL")
        );
        assert_eq!(
            symbol
                .sim_model
                .as_ref()
                .map(|sim_model| sim_model.ibis_diff),
            Some(true)
        );
        assert_eq!(
            symbol
                .sim_model
                .as_ref()
                .and_then(|sim_model| sim_model.model_type.as_deref()),
            Some("Q")
        );
        assert_eq!(
            symbol
                .sim_model
                .as_ref()
                .map(|sim_model| sim_model.param_pairs.clone()),
            Some(vec![
                ("type".to_string(), "Q".to_string()),
                ("model".to_string(), "BC\"547".to_string()),
                ("lib".to_string(), "models.lib".to_string()),
            ])
        );
        assert_eq!(
            symbol
                .sim_model
                .as_ref()
                .map(|sim_model| sim_model.param_values.clone()),
            Some(BTreeMap::from([
                ("lib".to_string(), "models.lib".to_string()),
                ("model".to_string(), "BC\"547".to_string()),
                ("type".to_string(), "Q".to_string()),
            ]))
        );
        assert_eq!(
            symbol
                .sim_model
                .as_ref()
                .map(|sim_model| sim_model.pin_pairs.clone()),
            Some(vec![
                ("1".to_string(), "1".to_string()),
                ("2".to_string(), "2".to_string()),
            ])
        );
        assert_eq!(
            symbol
                .sim_model
                .as_ref()
                .map(|sim_model| sim_model.pins.clone()),
            Some(BTreeMap::from([
                ("1".to_string(), "1".to_string()),
                ("2".to_string(), "2".to_string()),
            ]))
        );
        assert_eq!(
            symbol
                .sim_model
                .as_ref()
                .and_then(|sim_model| sim_model.value_binding),
            None
        );
        assert_eq!(
            symbol.sim_model.as_ref().map(|sim_model| sim_model.enabled),
            Some(true)
        );
        assert_eq!(
            symbol
                .sim_model
                .as_ref()
                .and_then(|sim_model| sim_model.origin),
            Some(SimModelOrigin::Ibis)
        );
    }

    #[test]
    fn current_value_backed_sim_binding_variant_exists_for_loader_hydration() {
        let _binding = SimValueBinding::Value;
        assert_eq!(_binding, SimValueBinding::Value);
    }

    #[test]
    fn symbol_treats_explicit_ibis_device_field_as_ibis_state() {
        let mut symbol = Symbol::new();
        symbol.properties.push(Property::new_named(
            PropertyKind::User,
            "Sim.Device",
            "IBIS".to_string(),
            false,
        ));
        symbol.properties.push(Property::new_named(
            PropertyKind::User,
            "Sim.Library",
            "driver.ibs".to_string(),
            false,
        ));
        symbol.properties.push(Property::new_named(
            PropertyKind::User,
            "Sim.Name",
            "DRIVER".to_string(),
            false,
        ));

        symbol.sync_sim_model_from_properties();

        assert_eq!(
            symbol
                .sim_model
                .as_ref()
                .and_then(|sim_model| sim_model.origin),
            Some(SimModelOrigin::Ibis)
        );
    }

    #[test]
    fn symbol_syncs_library_backed_sim_state_from_raw_params() {
        let mut symbol = Symbol::new();
        symbol.properties.push(Property::new_named(
            PropertyKind::User,
            "Sim.Device",
            "SPICE".to_string(),
            false,
        ));
        symbol.properties.push(Property::new_named(
            PropertyKind::User,
            "Sim.Params",
            r#"type="Q" model="BC\"547" lib="models.lib""#.to_string(),
            false,
        ));

        symbol.sync_sim_model_from_properties();

        assert_eq!(
            symbol
                .sim_model
                .as_ref()
                .and_then(|sim_model| sim_model.device.as_deref()),
            Some("SPICE")
        );
        assert_eq!(
            symbol
                .sim_model
                .as_ref()
                .and_then(|sim_model| sim_model.model_type.as_deref()),
            Some("Q")
        );
        assert_eq!(
            symbol
                .sim_model
                .as_ref()
                .and_then(|sim_model| sim_model.library.as_deref()),
            Some("models.lib")
        );
        assert_eq!(
            symbol
                .sim_model
                .as_ref()
                .and_then(|sim_model| sim_model.name.as_deref()),
            Some("BC\"547")
        );
        assert_eq!(
            symbol
                .sim_model
                .as_ref()
                .map(|sim_model| sim_model.param_pairs.clone()),
            Some(vec![
                ("type".to_string(), "Q".to_string()),
                ("model".to_string(), "BC\"547".to_string()),
                ("lib".to_string(), "models.lib".to_string()),
            ])
        );
        assert_eq!(
            symbol
                .sim_model
                .as_ref()
                .map(|sim_model| sim_model.param_values.clone()),
            Some(BTreeMap::from([
                ("lib".to_string(), "models.lib".to_string()),
                ("model".to_string(), "BC\"547".to_string()),
                ("type".to_string(), "Q".to_string()),
            ]))
        );
        assert_eq!(
            symbol
                .sim_model
                .as_ref()
                .and_then(|sim_model| sim_model.value_binding),
            None
        );
        assert_eq!(
            symbol.sim_model.as_ref().map(|sim_model| sim_model.enabled),
            Some(true)
        );
        assert_eq!(
            symbol
                .sim_model
                .as_ref()
                .and_then(|sim_model| sim_model.origin),
            Some(SimModelOrigin::LibraryReference)
        );
    }

    #[test]
    fn symbol_preserves_duplicate_and_ordered_sim_param_pairs() {
        let mut symbol = Symbol::new();
        symbol.properties.push(Property::new_named(
            PropertyKind::User,
            "Sim.Params",
            r#"gain=1 gain=2 mode="fast" extra="x y""#.to_string(),
            false,
        ));

        symbol.sync_sim_model_from_properties();

        assert_eq!(
            symbol
                .sim_model
                .as_ref()
                .map(|sim_model| sim_model.param_pairs.clone()),
            Some(vec![
                ("gain".to_string(), "1".to_string()),
                ("gain".to_string(), "2".to_string()),
                ("mode".to_string(), "fast".to_string()),
                ("extra".to_string(), "x y".to_string()),
            ])
        );
        assert_eq!(
            symbol
                .sim_model
                .as_ref()
                .map(|sim_model| sim_model.param_values.clone()),
            Some(BTreeMap::from([
                ("extra".to_string(), "x y".to_string()),
                ("gain".to_string(), "2".to_string()),
                ("mode".to_string(), "fast".to_string()),
            ]))
        );
    }

    #[test]
    fn symbol_preserves_flag_and_quoted_sim_param_pairs() {
        let mut symbol = Symbol::new();
        symbol.properties.push(Property::new_named(
            PropertyKind::User,
            "Sim.Params",
            r#"flag gain=2 model="BC\"547" extra="x y""#.to_string(),
            false,
        ));

        symbol.sync_sim_model_from_properties();

        assert_eq!(
            symbol
                .sim_model
                .as_ref()
                .map(|sim_model| sim_model.param_pairs.clone()),
            Some(vec![
                ("flag".to_string(), "1".to_string()),
                ("gain".to_string(), "2".to_string()),
                ("model".to_string(), "BC\"547".to_string()),
                ("extra".to_string(), "x y".to_string()),
            ])
        );
        assert_eq!(
            symbol
                .sim_model
                .as_ref()
                .map(|sim_model| sim_model.param_values.clone()),
            Some(BTreeMap::from([
                ("extra".to_string(), "x y".to_string()),
                ("flag".to_string(), "1".to_string()),
                ("gain".to_string(), "2".to_string()),
                ("model".to_string(), "BC\"547".to_string()),
            ]))
        );
    }

    #[test]
    fn symbol_normalizes_sim_param_pair_si_values() {
        let mut symbol = Symbol::new();
        symbol.properties.push(Property::new_named(
            PropertyKind::User,
            "Sim.Params",
            r#"gain=1Meg bias=3,300u extra="x y""#.to_string(),
            false,
        ));

        symbol.sync_sim_model_from_properties();

        assert_eq!(
            symbol
                .sim_model
                .as_ref()
                .map(|sim_model| sim_model.param_pairs.clone()),
            Some(vec![
                // upstream: "1Meg" fails the SI grammar (garbage
                //   suffix) and is stored verbatim
                ("gain".to_string(), "1Meg".to_string()),
                ("bias".to_string(), "3300u".to_string()),
                ("extra".to_string(), "x y".to_string()),
            ])
        );
        assert_eq!(
            symbol
                .sim_model
                .as_ref()
                .map(|sim_model| sim_model.param_values.clone()),
            Some(BTreeMap::from([
                ("bias".to_string(), "3300u".to_string()),
                ("extra".to_string(), "x y".to_string()),
                ("gain".to_string(), "1Meg".to_string()),
            ]))
        );
    }

    #[test]
    fn symbol_preserves_ordered_sim_pin_pairs() {
        let mut symbol = Symbol::new();
        symbol.properties.push(Property::new_named(
            PropertyKind::User,
            "Sim.Pins",
            "2=1 1=2 10=3".to_string(),
            false,
        ));

        symbol.sync_sim_model_from_properties();

        assert_eq!(
            symbol
                .sim_model
                .as_ref()
                .map(|sim_model| sim_model.pin_pairs.clone()),
            Some(vec![
                ("2".to_string(), "1".to_string()),
                ("1".to_string(), "2".to_string()),
                ("10".to_string(), "3".to_string()),
            ])
        );
        assert_eq!(
            symbol
                .sim_model
                .as_ref()
                .map(|sim_model| sim_model.pins.clone()),
            Some(BTreeMap::from([
                ("1".to_string(), "2".to_string()),
                ("2".to_string(), "1".to_string()),
                ("10".to_string(), "3".to_string()),
            ]))
        );
    }

    #[test]
    fn symbol_preserves_quoted_sim_pin_pairs() {
        let mut symbol = Symbol::new();
        symbol.properties.push(Property::new_named(
            PropertyKind::User,
            "Sim.Pins",
            r#"1="PIN A" 2=B"#.to_string(),
            false,
        ));

        symbol.sync_sim_model_from_properties();

        assert_eq!(
            symbol
                .sim_model
                .as_ref()
                .map(|sim_model| sim_model.pin_pairs.clone()),
            Some(vec![
                ("1".to_string(), "PIN A".to_string()),
                ("2".to_string(), "B".to_string()),
            ])
        );
        assert_eq!(
            symbol
                .sim_model
                .as_ref()
                .map(|sim_model| sim_model.pins.clone()),
            Some(BTreeMap::from([
                ("1".to_string(), "PIN A".to_string()),
                ("2".to_string(), "B".to_string()),
            ]))
        );
    }

    #[test]
    fn symbol_tracks_sim_value_binding_placeholders() {
        let mut symbol = Symbol::new();
        symbol.set_field_text(PropertyKind::SymbolValue, "${SIM.PARAMS}".to_string());
        symbol.properties.push(Property::new_named(
            PropertyKind::User,
            "Sim.Device",
            "SPICE".to_string(),
            false,
        ));

        symbol.sync_sim_model_from_properties();

        assert_eq!(
            symbol
                .sim_model
                .as_ref()
                .and_then(|sim_model| sim_model.value_binding),
            Some(SimValueBinding::Params)
        );

        symbol.set_field_text(PropertyKind::SymbolValue, "${SIM.NAME}".to_string());
        symbol.sync_sim_model_from_properties();

        assert_eq!(
            symbol
                .sim_model
                .as_ref()
                .and_then(|sim_model| sim_model.value_binding),
            Some(SimValueBinding::Name)
        );
    }

    #[test]
    fn symbol_tracks_sim_enabled_state() {
        let mut symbol = Symbol::new();
        symbol.excluded_from_sim = true;
        symbol.properties.push(Property::new_named(
            PropertyKind::User,
            "Sim.Device",
            "SPICE".to_string(),
            false,
        ));

        symbol.sync_sim_model_from_properties();

        assert_eq!(
            symbol.sim_model.as_ref().map(|sim_model| sim_model.enabled),
            Some(false)
        );
        assert_eq!(
            symbol
                .sim_model
                .as_ref()
                .and_then(|sim_model| sim_model.origin),
            Some(SimModelOrigin::RawSpice)
        );
    }

    #[test]
    fn symbol_treats_ibis_diff_field_as_ibis_state() {
        let mut symbol = Symbol::new();
        symbol.properties.push(Property::new_named(
            PropertyKind::User,
            "Sim.Ibis.Diff",
            "1".to_string(),
            false,
        ));

        symbol.sync_sim_model_from_properties();

        assert_eq!(
            symbol
                .sim_model
                .as_ref()
                .map(|sim_model| sim_model.ibis_diff),
            Some(true)
        );
        assert_eq!(
            symbol
                .sim_model
                .as_ref()
                .and_then(|sim_model| sim_model.origin),
            Some(SimModelOrigin::Ibis)
        );
    }

    #[test]
    fn hierarchical_references_do_not_seed_live_symbol_state_from_first_instance() {
        let mut symbol = Symbol::new();
        let mut instance = SymbolLocalInstance {
            project: "demo".to_string(),
            path: "/A".to_string(),
            reference: None,
            unit: Some(1),
            value: None,
            footprint: None,
            variants: BTreeMap::new(),
        };
        instance.reference = Some("R7".to_string());
        instance.unit = Some(2);

        symbol
            .instances
            .retain(|existing| existing.path != instance.path);
        symbol.instances.push(instance);

        assert_eq!(symbol.unit, Some(1));
        assert_eq!(
            symbol
                .properties
                .iter()
                .find(|property| property.kind == PropertyKind::SymbolReference)
                .map(|property| property.value.as_str()),
            Some("")
        );
    }

    #[test]
    fn hierarchical_references_overwrite_by_path() {
        let mut symbol = Symbol::new();
        let mut first = SymbolLocalInstance {
            project: "demo".to_string(),
            path: "/A".to_string(),
            reference: None,
            unit: Some(1),
            value: None,
            footprint: None,
            variants: BTreeMap::new(),
        };
        first.reference = Some("R1".to_string());
        let mut second = SymbolLocalInstance {
            project: "demo".to_string(),
            path: "/A".to_string(),
            reference: None,
            unit: Some(1),
            value: None,
            footprint: None,
            variants: BTreeMap::new(),
        };
        second.reference = Some("R2".to_string());
        second.unit = Some(3);

        symbol
            .instances
            .retain(|existing| existing.path != first.path);
        symbol.instances.push(first);
        symbol
            .instances
            .retain(|existing| existing.path != second.path);
        symbol.instances.push(second);

        assert_eq!(symbol.instances.len(), 1);
        assert_eq!(symbol.instances[0].reference.as_deref(), Some("R2"));
        assert_eq!(symbol.instances[0].unit, Some(3));
    }

    #[test]
    fn placed_sheets_start_with_mandatory_fields() {
        let sheet = Sheet::new();

        assert_eq!(sheet.fields_autoplaced, FieldAutoplacement::Auto);
        assert_eq!(sheet.border_width, 0.0);
        assert_eq!(sheet.border_color, None);
        assert_eq!(sheet.background_color, None);
        assert_eq!(
            sheet
                .properties
                .iter()
                .map(|property| property.kind)
                .collect::<Vec<_>>(),
            vec![PropertyKind::SheetName, PropertyKind::SheetFile]
        );
        assert!(sheet.properties.iter().all(|property| !property.show_name));
        assert_eq!(sheet.next_field_ordinal(), 42);
    }

    #[test]
    fn lib_symbol_add_draw_item_routes_by_unit_and_body_style() {
        let mut symbol = LibSymbol::new("Device:R".to_string());

        push_lib_draw_item(&mut symbol, LibDrawItem::new("text", 2, 1));

        assert_eq!(symbol.units[0].draw_items.len(), 0);
        assert_eq!(symbol.units[1].draw_items.len(), 1);
        assert_eq!(symbol.units[1].draw_item_kinds, vec!["text"]);
    }

    #[test]
    fn lib_symbol_materializes_missing_unit_and_body_style_slots() {
        let mut symbol = LibSymbol::new("Device:R".to_string());

        push_lib_draw_item(&mut symbol, LibDrawItem::new("text", 2, 2));

        assert_eq!(
            symbol
                .units
                .iter()
                .map(|unit| (unit.name.as_str(), unit.unit_number, unit.body_style))
                .collect::<Vec<_>>(),
            vec![
                ("R_1_1", 1, 1),
                ("R_1_2", 1, 2),
                ("R_2_1", 2, 1),
                ("R_2_2", 2, 2),
            ]
        );
    }

    #[test]
    fn sheet_instance_lists_preserve_duplicates() {
        let mut sheet = Sheet::new();
        let mut first = SheetLocalInstance {
            project: "demo".to_string(),
            path: "/A".to_string(),
            page: None,
            variants: BTreeMap::new(),
        };
        first.page = Some("2".to_string());
        let mut second = SheetLocalInstance {
            project: "demo".to_string(),
            path: "/A".to_string(),
            page: None,
            variants: BTreeMap::new(),
        };
        second.page = Some("3".to_string());

        sheet.instances = vec![first, second];

        assert_eq!(sheet.instances.len(), 2);
        assert_eq!(sheet.instances[0].page.as_deref(), Some("2"));
        assert_eq!(sheet.instances[1].page.as_deref(), Some("3"));
    }

    #[test]
    fn text_boxes_start_visible() {
        let text_box = TextBox::new();
        let table_cell = TableCell::new();

        assert!(text_box.visible);
        assert!(table_cell.visible);
        assert_eq!(
            text_box.stroke.as_ref().expect("text box stroke").width,
            Some(0.0)
        );
        assert_eq!(
            text_box.fill.as_ref().expect("text box fill").fill_type,
            super::FillType::None
        );
        assert_eq!(
            table_cell.stroke.as_ref().expect("table cell stroke").width,
            Some(0.0)
        );
        assert_eq!(
            table_cell.fill.as_ref().expect("table cell fill").fill_type,
            super::FillType::None
        );
        assert_eq!(table_cell.col_span, 1);
        assert_eq!(table_cell.row_span, 1);
        assert_eq!(table_cell.row, 0);
        assert_eq!(table_cell.column, 0);
    }

    #[test]
    fn tables_place_cells_on_grid_from_spans() {
        let mut table = Table::new(0.0);
        table.column_count = Some(3);

        let mut first = TableCell::new();
        first.col_span = 2;
        table.add_cell(first);

        let second = TableCell::new();
        table.add_cell(second);

        let third = TableCell::new();
        table.add_cell(third);

        assert_eq!(table.cells[0].row, 0);
        assert_eq!(table.cells[0].column, 0);
        assert_eq!(table.cells[1].row, 0);
        assert_eq!(table.cells[1].column, 2);
        assert_eq!(table.cells[2].row, 1);
        assert_eq!(table.cells[2].column, 0);
        assert!(std::ptr::eq(
            table.get_cell(0, 1).expect("spanned cell"),
            &table.cells[0]
        ));
        assert!(std::ptr::eq(
            table.get_cell(0, 2).expect("third column cell"),
            &table.cells[1]
        ));
        assert_eq!(table.row_count(), 2);
    }

    #[test]
    fn tables_place_cells_around_row_spans() {
        let mut table = Table::new(0.0);
        table.column_count = Some(2);

        let mut first = TableCell::new();
        first.row_span = 2;
        table.add_cell(first);

        let second = TableCell::new();
        table.add_cell(second);

        let third = TableCell::new();
        table.add_cell(third);

        let fourth = TableCell::new();
        table.add_cell(fourth);

        assert_eq!(table.cells[0].row, 0);
        assert_eq!(table.cells[0].column, 0);
        assert_eq!(table.cells[1].row, 0);
        assert_eq!(table.cells[1].column, 1);
        assert_eq!(table.cells[2].row, 1);
        assert_eq!(table.cells[2].column, 1);
        assert_eq!(table.cells[3].row, 2);
        assert_eq!(table.cells[3].column, 0);
        assert!(std::ptr::eq(
            table.get_cell(1, 0).expect("row-spanned cell"),
            &table.cells[0]
        ));
        assert_eq!(table.row_count(), 3);
    }

    #[test]
    fn lib_symbol_refresh_updates_draw_item_caches() {
        let mut symbol = LibSymbol::new("Device:R".to_string());

        push_lib_draw_item(
            &mut symbol,
            LibDrawItem {
                kind: "text".to_string(),
                unit_number: 1,
                body_style: 2,
                ..LibDrawItem::new("text", 1, 2)
            },
        );
        push_lib_draw_item(
            &mut symbol,
            LibDrawItem {
                kind: "arc".to_string(),
                unit_number: 1,
                body_style: 2,
                ..LibDrawItem::new("arc", 1, 2)
            },
        );

        symbol.description = symbol
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolDescription)
            .map(|property| property.value.clone())
            .filter(|value| !value.is_empty());
        for unit in &mut symbol.units {
            unit.draw_items.sort_by(LibDrawItem::cmp_kicad_draw_order);
            unit.draw_item_kinds = unit
                .draw_items
                .iter()
                .map(|item| item.kind.clone())
                .collect();
        }

        assert_eq!(symbol.units[1].body_style, 2);
        assert_eq!(symbol.units[1].draw_item_kinds, vec!["arc", "text"]);
    }

    #[test]
    fn lib_symbol_unit_display_names_are_shared_across_body_styles() {
        let mut symbol = LibSymbol::new("Device:R".to_string());
        push_lib_draw_item(&mut symbol, LibDrawItem::new("text", 1, 2));
        for unit in &mut symbol.units {
            if unit.unit_number == 1 {
                unit.unit_name = Some("Amplifier".to_string());
            }
        }

        assert_eq!(symbol.units[0].unit_name.as_deref(), Some("Amplifier"));
        assert_eq!(symbol.units[1].unit_name.as_deref(), Some("Amplifier"));
    }

    #[test]
    fn labels_start_with_upstream_default_shapes() {
        assert_eq!(
            Label::new(LabelKind::Local, "L".to_string()).shape,
            LabelShape::Input
        );
        assert_eq!(
            Label::new(LabelKind::Global, "G".to_string()).shape,
            LabelShape::Bidirectional
        );
        assert_eq!(
            Label::new(LabelKind::Hierarchical, "H".to_string()).shape,
            LabelShape::Input
        );
        assert_eq!(
            Label::new(LabelKind::Directive, "D".to_string()).shape,
            LabelShape::Round
        );
        assert_eq!(
            Label::new(LabelKind::Directive, "D".to_string()).pin_length,
            Some(2.54)
        );
    }

    #[test]
    fn global_labels_start_with_mandatory_intersheet_refs_field() {
        let label = Label::new(LabelKind::Global, "G".to_string());

        assert_eq!(label.properties.len(), 1);
        let property = &label.properties[0];
        assert_eq!(property.kind, PropertyKind::GlobalLabelIntersheetRefs);
        assert_eq!(property.key, "Intersheet References");
        assert_eq!(property.value, "${INTERSHEET_REFS}");
        assert_eq!(property.at, Some([0.0, 0.0]));
        assert_eq!(property.angle, Some(0.0));
        assert!(!property.visible);
    }

    #[test]
    fn properties_start_with_default_geometry() {
        let property = Property::new_named(PropertyKind::User, "User", "V".to_string(), false);

        assert_eq!(property.at, Some([0.0, 0.0]));
        assert_eq!(property.angle, Some(0.0));
        assert!(property.visible);
    }

    #[test]
    fn schematic_text_starts_with_default_position_and_angle() {
        let text = Text::new(TextKind::Text, "note".to_string());

        assert_eq!(text.at, [0.0, 0.0, 0.0]);
        assert!(text.visible);
    }

    #[test]
    fn moving_schematic_text_keeps_angle_separate_from_position() {
        let mut text = Text::new(TextKind::Text, "note".to_string());

        text.set_position([10.0, 20.0]);
        assert_eq!(text.at, [10.0, 20.0, 0.0]);

        text.set_angle(90.0);
        assert_eq!(text.at, [10.0, 20.0, 90.0]);
    }

    #[test]
    fn moving_label_moves_attached_properties_without_changing_orientation() {
        let mut label = Label::new(LabelKind::Global, "G".to_string());
        label.properties[0].at = Some([1.0, 2.0]);
        label.set_position([10.0, 20.0]);

        assert_eq!(label.at, [10.0, 20.0]);
        assert_eq!(label.angle, 0.0);
        assert_eq!(label.spin, LabelSpin::Right);
        assert_eq!(label.properties[0].at, Some([11.0, 22.0]));

        label.set_angle(180.0);
        label.set_spin(LabelSpin::Left);

        assert_eq!(label.angle, 180.0);
        assert_eq!(label.spin, LabelSpin::Left);
        assert_eq!(label.properties[0].at, Some([11.0, 22.0]));
    }

    #[test]
    fn sheet_pins_start_with_default_geometry() {
        let pin = SheetPin::new("IN".to_string(), &Sheet::new());

        assert_eq!(pin.at, [0.0, 0.0]);
        assert_eq!(pin.side, SheetSide::Left);
        assert_eq!(pin.shape, SheetPinShape::Input);
        assert!(pin.visible);
    }

    #[test]
    fn symbol_pins_start_with_empty_optional_state() {
        let pin = SymbolPin::new("1".to_string());

        assert_eq!(pin.number, "1");
        assert_eq!(pin.alternate, None);
        assert_eq!(pin.uuid, None);
    }

    #[test]
    fn moving_symbol_moves_attached_properties_without_changing_angle() {
        let mut symbol = Symbol::new();
        let reference_index = symbol
            .properties
            .iter()
            .position(|property| property.kind == PropertyKind::SymbolReference)
            .expect("reference field");
        symbol.properties[reference_index].at = Some([3.0, 4.0]);

        symbol.set_position([10.0, 20.0]);
        assert_eq!(symbol.at, [10.0, 20.0]);
        assert_eq!(symbol.angle, 0.0);
        assert_eq!(symbol.properties[reference_index].at, Some([13.0, 24.0]));

        symbol.set_angle(270.0);
        assert_eq!(symbol.angle, 270.0);
        assert_eq!(symbol.properties[reference_index].at, Some([13.0, 24.0]));
    }

    #[test]
    fn vertical_sheet_pins_start_on_top_side() {
        let mut sheet = Sheet::new();
        sheet.size = [5.0, 20.0];
        let pin = SheetPin::new("IN".to_string(), &sheet);

        assert_eq!(pin.at, [0.0, 0.0]);
        assert_eq!(pin.side, SheetSide::Top);
    }

    #[test]
    fn sheet_pin_defaults_track_sheet_owner_position() {
        let mut sheet = Sheet::new();
        sheet.set_position([11.0, 22.0]);

        let pin = SheetPin::new("IN".to_string(), &sheet);

        assert_eq!(pin.at, [11.0, 0.0]);
        assert_eq!(pin.side, SheetSide::Left);

        sheet.set_size([5.0, 20.0]);
        let vertical_pin = SheetPin::new("OUT".to_string(), &sheet);

        assert_eq!(vertical_pin.at, [0.0, 22.0]);
        assert_eq!(vertical_pin.side, SheetSide::Top);
    }

    #[test]
    fn moving_sheet_moves_existing_pins_with_owner() {
        let mut sheet = Sheet::new();
        let mut pin = SheetPin::new("IN".to_string(), &sheet);
        pin.at = [0.0, 3.0];
        sheet.pins.push(pin);

        sheet.set_position([11.0, 22.0]);

        assert_eq!(sheet.pins[0].at, [11.0, 25.0]);
    }

    #[test]
    fn resizing_sheet_reconstrains_existing_pins_with_owner() {
        let mut sheet = Sheet::new();
        sheet.set_size([10.0, 20.0]);
        let mut pin = SheetPin::new("IN".to_string(), &sheet);
        pin.at = [0.0, 30.0];
        pin.side = SheetSide::Left;
        sheet.pins.push(pin);

        sheet.set_size([10.0, 15.0]);

        assert_eq!(sheet.pins[0].at, [0.0, 15.0]);
        assert_eq!(sheet.pins[0].side, SheetSide::Left);
    }

    #[test]
    fn constraining_sheet_pin_to_explicit_side_uses_sheet_edges() {
        let mut sheet = Sheet::new();
        sheet.at = [10.0, 20.0];
        sheet.size = [30.0, 40.0];

        let mut pin = SheetPin::new("IN".to_string(), &sheet);
        pin.at = [999.0, 25.0];
        pin.constrain_on_sheet_edge(sheet.at, sheet.size, true);
        pin.set_side_with_sheet_geometry(sheet.at, sheet.size, SheetSide::Right);

        assert_eq!(pin.at, [40.0, 20.0]);
        assert_eq!(pin.side, SheetSide::Right);
    }

    #[test]
    fn resizing_sheet_reconstrains_existing_pins_on_same_side() {
        let mut sheet = Sheet::new();
        sheet.size = [10.0, 20.0];
        let mut pin = SheetPin::new("IN".to_string(), &sheet);
        pin.at = [0.0, 30.0];
        pin.side = SheetSide::Left;

        pin.constrain_on_sheet_edge(sheet.at, sheet.size, false);

        assert_eq!(pin.at, [0.0, 20.0]);
        assert_eq!(pin.side, SheetSide::Left);
    }

    #[test]
    fn lib_symbols_start_with_mandatory_fields() {
        let symbol = LibSymbol::new("Device:R".to_string());

        assert_eq!(symbol.lib_id, "Device:R");
        assert_eq!(symbol.name, "R");
        assert_eq!(symbol.pin_name_offset, Some(0.508));
        assert_eq!(
            symbol
                .properties
                .iter()
                .map(|property| (property.kind, property.visible))
                .collect::<Vec<_>>(),
            vec![
                (PropertyKind::SymbolReference, true),
                (PropertyKind::SymbolValue, true),
                (PropertyKind::SymbolFootprint, true),
                (PropertyKind::SymbolDatasheet, true),
                (PropertyKind::SymbolDescription, true),
            ]
        );
        assert!(symbol.properties.iter().all(|property| !property.show_name));
        assert_eq!(symbol.next_field_ordinal(), 42);
    }

    #[test]
    fn hidden_lib_fields_advance_lib_symbol_ordinals() {
        let mut symbol = LibSymbol::new("Device:R".to_string());

        let mut field = LibDrawItem::new("field", 1, 1);
        field.field_ordinal = Some(42);
        push_lib_draw_item(&mut symbol, field);

        assert_eq!(symbol.next_field_ordinal(), 43);
    }

    #[test]
    fn placed_symbols_start_with_mandatory_field_visibility() {
        let symbol = Symbol::new();

        assert_eq!(
            symbol
                .properties
                .iter()
                .map(|property| (property.kind, property.visible))
                .collect::<Vec<_>>(),
            vec![
                (PropertyKind::SymbolReference, true),
                (PropertyKind::SymbolValue, true),
                (PropertyKind::SymbolFootprint, true),
                (PropertyKind::SymbolDatasheet, true),
                (PropertyKind::SymbolDescription, true),
            ]
        );
        assert!(symbol.properties.iter().all(|property| !property.show_name));
    }

    #[test]
    fn tables_start_with_border_and_separator_defaults() {
        let table = Table::new(0.25);

        assert!(table.border_external);
        assert!(table.border_header);
        assert_eq!(table.border_stroke.width, Some(0.25));
        assert_eq!(table.border_stroke.style, StrokeStyle::Default);
        assert!(table.separators_rows);
        assert!(table.separators_cols);
        assert_eq!(table.separators_stroke.width, Some(0.25));
        assert_eq!(table.separators_stroke.style, StrokeStyle::Default);
    }

    #[test]
    fn lib_symbol_sorts_draw_items_by_kicad_type_order() {
        let mut symbol = LibSymbol::new("Device:R".to_string());
        push_lib_draw_item(&mut symbol, LibDrawItem::new("pin", 1, 1));
        push_lib_draw_item(&mut symbol, LibDrawItem::new("text_box", 1, 1));
        push_lib_draw_item(&mut symbol, LibDrawItem::new("text", 1, 1));
        let mut field = LibDrawItem::new("field", 1, 1);
        field.field_ordinal = Some(42);
        push_lib_draw_item(&mut symbol, field);
        push_lib_draw_item(&mut symbol, LibDrawItem::new("circle", 1, 1));

        for unit in &mut symbol.units {
            unit.draw_items.sort_by(LibDrawItem::cmp_kicad_draw_order);
            unit.draw_item_kinds = unit
                .draw_items
                .iter()
                .map(|item| item.kind.clone())
                .collect();
        }

        assert_eq!(
            symbol.units[0]
                .draw_items
                .iter()
                .map(|item| item.kind.as_str())
                .collect::<Vec<_>>(),
            vec!["circle", "field", "text", "text_box", "pin"]
        );
    }

    #[test]
    fn library_pin_draw_items_follow_sch_pin_compare_order() {
        let mut pin_10 = LibDrawItem::new("pin", 1, 1);
        pin_10.number = Some("10".to_string());
        pin_10.at = Some([0.0, 0.0]);
        let mut pin_2 = LibDrawItem::new("pin", 1, 1);
        pin_2.number = Some("2".to_string());
        pin_2.at = Some([10.0, 0.0]);

        let mut pins = [pin_10, pin_2];
        pins.sort_by(LibDrawItem::cmp_kicad_draw_order);
        assert_eq!(
            pins.iter()
                .map(|pin| pin.number.as_deref())
                .collect::<Vec<_>>(),
            vec![Some("2"), Some("10")]
        );

        // KiCad StrNumCmp compares numeric runs by value, so leading zeroes do not
        // distinguish otherwise identical library pin records.
        let mut pin_01 = LibDrawItem::new("pin", 1, 1);
        pin_01.number = Some("01".to_string());
        let mut pin_1 = LibDrawItem::new("pin", 1, 1);
        pin_1.number = Some("1".to_string());
        assert_eq!(
            pin_01.cmp_kicad_draw_order(&pin_1),
            std::cmp::Ordering::Equal
        );
    }

    #[test]
    fn shapes_start_with_graphic_defaults() {
        let arc = Shape::new(ShapeKind::Arc);
        let circle = Shape::new(ShapeKind::Circle);
        let rectangle = Shape::new(ShapeKind::Rectangle);
        let bezier = Shape::new(ShapeKind::Bezier);
        let polyline = Shape::new(ShapeKind::Polyline);

        assert_eq!(arc.stroke.as_ref().expect("shape stroke").width, Some(0.0));
        assert_eq!(
            arc.fill.as_ref().expect("shape fill").fill_type,
            super::FillType::None
        );
        assert_eq!(arc.points, vec![[0.0, 0.0], [0.0, 0.0], [0.0, 0.0]]);
        assert_eq!(circle.points, vec![[0.0, 0.0]]);
        assert_eq!(circle.radius, Some(0.0));
        assert_eq!(rectangle.points, vec![[0.0, 0.0], [0.0, 0.0]]);
        assert_eq!(
            bezier.points,
            vec![[0.0, 0.0], [0.0, 0.0], [0.0, 0.0], [0.0, 0.0]]
        );
        assert!(polyline.points.is_empty());
        assert!(!arc.has_stroke);
        assert!(!arc.has_fill);
    }

    #[test]
    fn rectangle_hatching_spans_full_bounds() {
        let mut shape = Shape::new(ShapeKind::Rectangle);
        shape.points = vec![[0.0, 0.0], [10.0, 10.0]];
        shape.stroke.as_mut().expect("stroke").width = Some(1.0);
        shape.fill.as_mut().expect("fill").fill_type = FillType::Hatch;

        shape.update_hatching();

        assert!(!shape.hatch_lines.is_empty());
        assert!(shape.hatch_lines.iter().any(|segment| {
            (segment[0] == [0.0, 10.0] && segment[1] == [10.0, 0.0])
                || (segment[0] == [10.0, 0.0] && segment[1] == [0.0, 10.0])
        }));
    }

    #[test]
    fn circle_hatching_clips_to_circle_bounds() {
        let mut shape = Shape::new(ShapeKind::Circle);
        shape.points = vec![[5.0, 5.0]];
        shape.radius = Some(5.0);
        shape.stroke.as_mut().expect("stroke").width = Some(1.0);
        shape.fill.as_mut().expect("fill").fill_type = FillType::Hatch;

        shape.update_hatching();

        assert!(!shape.hatch_lines.is_empty());
        assert!(shape.hatch_lines.iter().all(|segment| {
            segment.iter().all(|point| {
                let dx = point[0] - 5.0;
                let dy = point[1] - 5.0;
                (dx * dx) + (dy * dy) <= 25.0 + 1e-6
            })
        }));
        assert!(shape.hatch_lines.iter().any(|segment| {
            let midpoint = [
                (segment[0][0] + segment[1][0]) / 2.0,
                (segment[0][1] + segment[1][1]) / 2.0,
            ];
            (midpoint[0] - 5.0).abs() < 1e-6 && (midpoint[1] - 5.0).abs() < 1e-6
        }));
    }

    #[test]
    fn rounded_rectangle_hatching_respects_corner_radius() {
        let mut shape = Shape::new(ShapeKind::Rectangle);
        shape.points = vec![[0.0, 0.0], [10.0, 10.0]];
        shape.corner_radius = Some(2.0);
        shape.stroke.as_mut().expect("stroke").width = Some(1.0);
        shape.fill.as_mut().expect("fill").fill_type = FillType::Hatch;

        shape.update_hatching();

        assert!(!shape.hatch_lines.is_empty());
        assert!(!shape.hatch_lines.iter().any(|segment| {
            segment[0] == [0.0, 10.0]
                || segment[1] == [0.0, 10.0]
                || segment[0] == [10.0, 0.0]
                || segment[1] == [10.0, 0.0]
        }));
    }

    #[test]
    fn connectivity_items_start_with_constructor_defaults() {
        let junction = Junction::new();
        let no_connect = NoConnect::new();
        let bus_entry = BusEntry::new();
        let line = Line::new(LineKind::Wire);

        assert_eq!(junction.at, [0.0, 0.0]);
        assert_eq!(no_connect.at, [0.0, 0.0]);
        assert_eq!(no_connect.size, 1.2192);
        assert_eq!(bus_entry.at, [0.0, 0.0]);
        assert_eq!(bus_entry.size, [2.54, 2.54]);
        assert_eq!(
            bus_entry.stroke.as_ref().expect("bus entry stroke").width,
            Some(0.0)
        );
        assert_eq!(line.stroke.as_ref().expect("line stroke").width, Some(0.0));
        assert_eq!(line.points, vec![[0.0, 0.0], [0.0, 0.0]]);
        assert!(!bus_entry.has_stroke);
        assert!(!line.has_stroke);
    }

    #[test]
    fn library_draw_items_start_with_graphic_defaults() {
        let circle = LibDrawItem::new("circle", 1, 1);
        let arc = LibDrawItem::new("arc", 1, 1);
        let text_box = LibDrawItem::new("text_box", 1, 1);

        assert_eq!(
            circle.stroke.as_ref().expect("lib draw stroke").width,
            Some(0.0)
        );
        assert_eq!(
            circle.fill.as_ref().expect("lib draw fill").fill_type,
            super::FillType::None
        );
        assert_eq!(circle.points, vec![[0.0, 0.0]]);
        assert_eq!(circle.radius, Some(1.0));
        assert_eq!(arc.points, vec![[1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]);
        assert_eq!(arc.arc_center, Some([0.0, 0.0]));
        assert_eq!(arc.arc_start_angle, Some(0.0));
        assert_eq!(arc.arc_end_angle, Some(90.0));
        assert_eq!(text_box.angle, Some(0.0));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MirrorAxis {
    X,
    Y,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FieldAutoplacement {
    #[default]
    None,
    Auto,
    Manual,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SymbolPin {
    pub number: String,
    pub alternate: Option<String>,
    pub uuid: Option<String>,
    // upstream: SCH_SYMBOL::UpdatePins() binding of this placed pin child
    //   to its library pin — index into the body-style-filtered,
    //   draw-order-sorted library pin enumeration; None until bound at
    //   link time or when the record bound no library pin
    pub bound_lib_pin_index: Option<usize>,
    // upstream: SCH_PIN alternate selected by UpdatePins() from the
    //   altPinMap (last non-empty alternate per number) resolved against
    //   the bound library pin's alternates — effective (name, type)
    pub effective_alternate: Option<(String, String)>,
}

impl SymbolPin {
    pub fn new(number: String) -> Self {
        Self {
            number,
            alternate: None,
            uuid: None,
            bound_lib_pin_index: None,
            effective_alternate: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Property {
    pub id: Option<i32>,
    pub ordinal: i32,
    pub key: String,
    pub value: String,
    pub base_value: Option<String>,
    pub kind: PropertyKind,
    pub is_private: bool,
    pub at: Option<[f64; 2]>,
    pub angle: Option<f64>,
    pub visible: bool,
    pub show_name: bool,
    pub can_autoplace: bool,
    pub has_effects: bool,
    pub effects: Option<TextEffects>,
}

impl Property {
    pub fn new(kind: PropertyKind, value: String) -> Self {
        let base_value =
            matches!(kind, PropertyKind::GlobalLabelIntersheetRefs).then(|| value.clone());
        Self {
            id: kind.default_field_id(),
            ordinal: kind.default_field_id().unwrap_or(0),
            key: kind.canonical_key().to_string(),
            value,
            base_value,
            kind,
            is_private: false,
            at: Some([0.0, 0.0]),
            angle: Some(0.0),
            visible: true,
            show_name: false,
            can_autoplace: true,
            has_effects: false,
            effects: None,
        }
    }

    pub fn new_named(kind: PropertyKind, name: &str, value: String, is_private: bool) -> Self {
        let base_value =
            matches!(kind, PropertyKind::GlobalLabelIntersheetRefs).then(|| value.clone());
        Self {
            id: kind.default_field_id(),
            ordinal: kind.default_field_id().unwrap_or(0),
            key: match kind {
                PropertyKind::User | PropertyKind::SheetUser => name.to_string(),
                _ => kind.canonical_key().to_string(),
            },
            value,
            base_value,
            kind,
            is_private,
            at: Some([0.0, 0.0]),
            angle: Some(0.0),
            visible: true,
            show_name: false,
            can_autoplace: true,
            has_effects: false,
            effects: None,
        }
    }

    // upstream: SCH_FIELD::GetCanonicalName()
    // parity_status: same
    // local_kind: upstream-native
    // divergence: the translated "Net Class" spelling upstream also matches
    //   is not modeled (English canonical spelling only)
    // local_only_reason: none
    // replaced_by: none
    // remove_when: none
    pub fn canonical_name(&self, parent_is_label: bool) -> String {
        if parent_is_label && self.key == "Net Class" {
            return "Netclass".to_string();
        }

        if self.kind.is_mandatory() {
            self.kind.canonical_key().to_string()
        } else {
            self.key.clone()
        }
    }

    pub fn sort_ordinal(&self) -> i32 {
        if self.kind.is_mandatory() {
            self.id.unwrap_or(self.ordinal)
        } else {
            self.ordinal
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PropertyKind {
    User,
    SymbolReference,
    SymbolValue,
    SymbolFootprint,
    SymbolDatasheet,
    SymbolDescription,
    SheetName,
    SheetFile,
    SheetUser,
    GlobalLabelIntersheetRefs,
}

impl PropertyKind {
    pub const SYMBOL_MANDATORY_FIELDS: [PropertyKind; 5] = [
        PropertyKind::SymbolReference,
        PropertyKind::SymbolValue,
        PropertyKind::SymbolFootprint,
        PropertyKind::SymbolDatasheet,
        PropertyKind::SymbolDescription,
    ];

    pub const SHEET_MANDATORY_FIELDS: [PropertyKind; 2] =
        [PropertyKind::SheetName, PropertyKind::SheetFile];

    pub const GLOBAL_LABEL_MANDATORY_FIELDS: [PropertyKind; 1] =
        [PropertyKind::GlobalLabelIntersheetRefs];

    pub fn is_user_field(self) -> bool {
        matches!(self, PropertyKind::User | PropertyKind::SheetUser)
    }

    pub fn is_mandatory(self) -> bool {
        !self.is_user_field()
    }

    pub fn canonical_key(self) -> &'static str {
        match self {
            PropertyKind::User => "",
            PropertyKind::SymbolReference => "Reference",
            PropertyKind::SymbolValue => "Value",
            PropertyKind::SymbolFootprint => "Footprint",
            PropertyKind::SymbolDatasheet => "Datasheet",
            PropertyKind::SymbolDescription => "Description",
            PropertyKind::SheetName => "Sheetname",
            PropertyKind::SheetFile => "Sheetfile",
            PropertyKind::SheetUser => "",
            PropertyKind::GlobalLabelIntersheetRefs => "Intersheet References",
        }
    }

    pub fn default_field_id(self) -> Option<i32> {
        match self {
            PropertyKind::User => Some(0),
            PropertyKind::SymbolReference => Some(1),
            PropertyKind::SymbolValue => Some(2),
            PropertyKind::SymbolFootprint => Some(3),
            PropertyKind::SymbolDatasheet => Some(4),
            PropertyKind::SymbolDescription => Some(5),
            PropertyKind::GlobalLabelIntersheetRefs => Some(6),
            PropertyKind::SheetName => Some(7),
            PropertyKind::SheetFile => Some(8),
            PropertyKind::SheetUser => Some(9),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SheetPin {
    pub name: String,
    pub shape: SheetPinShape,
    pub at: [f64; 2],
    pub side: SheetSide,
    pub visible: bool,
    pub has_effects: bool,
    pub effects: Option<TextEffects>,
    pub uuid: Option<String>,
}

impl SheetPin {
    pub fn new(name: String, sheet: &Sheet) -> Self {
        let mut pin = Self {
            name,
            shape: SheetPinShape::Input,
            at: [0.0, 0.0],
            side: if sheet.is_vertical_orientation() {
                SheetSide::Top
            } else {
                SheetSide::Left
            },
            visible: true,
            has_effects: false,
            effects: None,
            uuid: None,
        };
        pin.set_side_with_sheet_geometry(sheet.at, sheet.size, pin.side);
        pin
    }

    pub fn set_side_with_sheet_geometry(
        &mut self,
        sheet_at: [f64; 2],
        sheet_size: [f64; 2],
        side: SheetSide,
    ) {
        self.side = side;
        match side {
            SheetSide::Left => {
                self.at[0] = sheet_at[0];
            }
            SheetSide::Right => {
                self.at[0] = sheet_at[0] + sheet_size[0];
            }
            SheetSide::Top => {
                self.at[1] = sheet_at[1];
            }
            SheetSide::Bottom => {
                self.at[1] = sheet_at[1] + sheet_size[1];
            }
        }
    }

    pub fn constrain_on_sheet_edge(
        &mut self,
        sheet_at: [f64; 2],
        sheet_size: [f64; 2],
        allow_edge_switch: bool,
    ) {
        let left = sheet_at[0];
        let right = sheet_at[0] + sheet_size[0];
        let top = sheet_at[1];
        let bottom = sheet_at[1] + sheet_size[1];

        if allow_edge_switch {
            let distances = [
                (0usize, (self.at[1] - top).abs()),
                (1usize, (self.at[0] - right).abs()),
                (2usize, (self.at[1] - bottom).abs()),
                (3usize, (self.at[0] - left).abs()),
            ];
            let nearest = distances
                .into_iter()
                .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
                .map(|(segment, _)| segment)
                .unwrap_or(3);
            let side = match nearest {
                0 => SheetSide::Top,
                1 => SheetSide::Right,
                2 => SheetSide::Bottom,
                _ => SheetSide::Left,
            };
            self.set_side_with_sheet_geometry(sheet_at, sheet_size, side);
        } else {
            self.set_side_with_sheet_geometry(sheet_at, sheet_size, self.side);
        }

        match self.side {
            SheetSide::Left | SheetSide::Right => {
                self.at[1] = self.at[1].clamp(top, bottom);
            }
            SheetSide::Top | SheetSide::Bottom => {
                self.at[0] = self.at[0].clamp(left, right);
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SheetPinShape {
    Input,
    Output,
    Bidirectional,
    TriState,
    Unspecified,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SheetSide {
    Right,
    Top,
    Left,
    Bottom,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SheetInstance {
    pub path: String,
    pub page: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SymbolInstance {
    pub path: String,
    pub reference: Option<String>,
    pub unit: Option<i32>,
    pub value: Option<String>,
    pub footprint: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ItemVariant {
    pub name: String,
    pub dnp: bool,
    pub excluded_from_sim: bool,
    pub in_bom: bool,
    pub on_board: bool,
    pub in_pos_files: bool,
    pub fields: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SheetLocalInstance {
    pub project: String,
    pub path: String,
    pub page: Option<String>,
    pub variants: BTreeMap<String, ItemVariant>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SymbolLocalInstance {
    pub project: String,
    pub path: String,
    pub reference: Option<String>,
    pub unit: Option<i32>,
    pub value: Option<String>,
    pub footprint: Option<String>,
    pub variants: BTreeMap<String, ItemVariant>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BusAlias {
    pub name: String,
    pub members: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EmbeddedFile {
    pub name: Option<String>,
    pub checksum: Option<String>,
    pub file_type: Option<EmbeddedFileType>,
    pub data: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmbeddedFileType {
    Datasheet,
    Font,
    Model,
    Worksheet,
    Other,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub name: Option<String>,
    pub uuid: Option<String>,
    pub lib_id: Option<String>,
    pub members: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SheetReference {
    pub sheet_uuid: Option<String>,
    pub sheet_name: Option<String>,
    pub filename: String,
    pub resolved_path: PathBuf,
}
