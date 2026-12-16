use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use base64::Engine;
use uuid::Uuid;

use crate::diagnostic::Diagnostic;
use crate::error::Error;
use crate::model::{
    BusAlias, BusEntry, EmbeddedFile, EmbeddedFileType, FieldAutoplacement, Fill, FillType, Group,
    Image, ItemVariant, Junction, Label, LabelKind, LabelShape, LabelSpin, LibDrawItem,
    LibPinAlternate, LibSymbol, LibSymbolUnit, Line, LineKind, MirrorAxis, NoConnect, Page, Paper,
    Property, PropertyKind, RootSheet, SchItem, Schematic, Screen, Shape, ShapeKind, Sheet,
    SheetInstance, SheetLocalInstance, SheetPin, SheetPinShape, SheetSide, Stroke, StrokeStyle,
    Symbol, SymbolInstance, SymbolLocalInstance, SymbolPin, Table, TableCell, Text, TextBox,
    TextEffects, TextHJustify, TextKind, TextVJustify, TitleBlock,
};
use crate::sexpr::{ParseError, Span};
use crate::token::{AtomClass, TokKind, Token, lex};

const SEXPR_SCHEMATIC_FILE_VERSION: i32 = 20260306;
const VERSION_GENERATOR_VERSION: i32 = 20231120;
const VERSION_PAGE_RENAMED_TO_PAPER: i32 = 20200506;
const VERSION_EMPTY_TILDE_IS_EMPTY: i32 = 20250318;
const VERSION_SHEET_INSTANCE_ROOT_PATH: i32 = 20221002;
const VERSION_SKIP_EMPTY_ROOT_SHEET_INSTANCE_PATH: i32 = 20221110;
const VERSION_NEW_OVERBAR_NOTATION: i32 = 20210621;
const VERSION_TEXT_OVERBAR_NOTATION: i32 = 20210606;
const VERSION_IMAGE_PPI_SCALE_ADJUSTMENT: i32 = 20230121;
const VERSION_VARIANT_IN_BOM_FIX: i32 = 20260306;
const VERSION_SYMBOL_PIN_UUID: i32 = 20210126;
const VERSION_CUSTOM_BODY_STYLES: i32 = 20250827;
const VERSION_WRONG_SHEET_FIELD_IDS: i32 = 20200310;
const DEFAULT_LINE_WIDTH_MM: f64 = 0.1524;
const DEFAULT_TEXT_SIZE_MM: f64 = 1.27;
const SCH_IU_PER_MM: f64 = 1e4;
const TEXT_MIN_SIZE_MM: f64 = 0.001;
const TEXT_MAX_SIZE_MM: f64 = 250.0;
const MIN_PAGE_SIZE_MM: f64 = 25.4;
const MAX_PAGE_SIZE_EESCHEMA_MM: f64 = 120000.0 * 0.0254;
const SIM_LEGACY_ENABLE_FIELD_V7: &str = "Sim.Enable";

#[derive(Clone, Copy)]
struct StandardPageInfo {
    kind: &'static str,
    dimensions_mm: Option<[f64; 2]>,
}

const STANDARD_PAGE_INFOS: &[StandardPageInfo] = &[
    StandardPageInfo {
        kind: "A5",
        dimensions_mm: Some([210.0, 148.0]),
    },
    StandardPageInfo {
        kind: "A4",
        dimensions_mm: Some([297.0, 210.0]),
    },
    StandardPageInfo {
        kind: "A3",
        dimensions_mm: Some([420.0, 297.0]),
    },
    StandardPageInfo {
        kind: "A2",
        dimensions_mm: Some([594.0, 420.0]),
    },
    StandardPageInfo {
        kind: "A1",
        dimensions_mm: Some([841.0, 594.0]),
    },
    StandardPageInfo {
        kind: "A0",
        dimensions_mm: Some([1189.0, 841.0]),
    },
    StandardPageInfo {
        kind: "A",
        dimensions_mm: Some([279.4, 215.9]),
    },
    StandardPageInfo {
        kind: "B",
        dimensions_mm: Some([431.8, 279.4]),
    },
    StandardPageInfo {
        kind: "C",
        dimensions_mm: Some([558.8, 431.8]),
    },
    StandardPageInfo {
        kind: "D",
        dimensions_mm: Some([863.6, 558.8]),
    },
    StandardPageInfo {
        kind: "E",
        dimensions_mm: Some([1117.6, 863.6]),
    },
    StandardPageInfo {
        kind: "GERBER",
        dimensions_mm: Some([812.8, 812.8]),
    },
    StandardPageInfo {
        kind: "User",
        dimensions_mm: None,
    },
    StandardPageInfo {
        kind: "USLetter",
        dimensions_mm: Some([279.4, 215.9]),
    },
    StandardPageInfo {
        kind: "USLegal",
        dimensions_mm: Some([355.6, 215.9]),
    },
    StandardPageInfo {
        kind: "USLedger",
        dimensions_mm: Some([431.8, 279.4]),
    },
];

fn legacy_sim_enable_disables(value: &str) -> bool {
    value
        .trim()
        .chars()
        .next()
        .is_some_and(|ch| matches!(ch.to_ascii_lowercase(), '0' | 'f' | 'n'))
}
const SIM_LEGACY_ENABLE_FIELD: &str = "Spice_Netlist_Enabled";

#[derive(Clone, Copy)]
enum FieldParent<'a> {
    Symbol(&'a Symbol),
    Sheet(&'a Sheet),
    Label(&'a Label),
}

#[derive(Clone, Copy)]
enum SchTextTarget {
    Text,
    Label(LabelKind),
}

enum ParsedSchText {
    Text(Text),
    Label(Label),
}

enum ParsedTextBoxOwner<'a> {
    TextBox(&'a mut TextBox),
    TableCell(&'a mut TableCell),
}

impl<'a> ParsedTextBoxOwner<'a> {
    fn is_table_cell(&self) -> bool {
        matches!(self, Self::TableCell(_))
    }
}

struct ParsedEdaTextOwner<'a> {
    text: Option<&'a mut String>,
    visible: &'a mut bool,
    has_effects: Option<&'a mut bool>,
    effects: &'a mut Option<TextEffects>,
}

impl<'a> ParsedEdaTextOwner<'a> {
    fn text(text: &'a mut Text) -> Self {
        Self {
            text: Some(&mut text.text),
            visible: &mut text.visible,
            has_effects: Some(&mut text.has_effects),
            effects: &mut text.effects,
        }
    }

    fn label(label: &'a mut Label) -> Self {
        Self {
            text: Some(&mut label.text),
            visible: &mut label.visible,
            has_effects: Some(&mut label.has_effects),
            effects: &mut label.effects,
        }
    }

    fn property(property: &'a mut Property) -> Self {
        Self {
            text: Some(&mut property.value),
            visible: &mut property.visible,
            has_effects: Some(&mut property.has_effects),
            effects: &mut property.effects,
        }
    }

    fn sheet_pin(pin: &'a mut SheetPin) -> Self {
        Self {
            text: None,
            visible: &mut pin.visible,
            has_effects: Some(&mut pin.has_effects),
            effects: &mut pin.effects,
        }
    }

    fn lib_item_text(item: &'a mut LibDrawItem) -> Self {
        Self {
            text: item.text.as_mut(),
            visible: &mut item.visible,
            has_effects: None,
            effects: &mut item.effects,
        }
    }

    fn text_box(text_box: &'a mut TextBox) -> Self {
        Self {
            text: Some(&mut text_box.text),
            visible: &mut text_box.visible,
            has_effects: Some(&mut text_box.has_effects),
            effects: &mut text_box.effects,
        }
    }

    fn table_cell(cell: &'a mut TableCell) -> Self {
        Self {
            text: Some(&mut cell.text),
            visible: &mut cell.visible,
            has_effects: Some(&mut cell.has_effects),
            effects: &mut cell.effects,
        }
    }

    fn detached(
        text: Option<&'a mut String>,
        effects: &'a mut Option<TextEffects>,
        visible: &'a mut bool,
    ) -> Self {
        Self {
            text,
            visible,
            has_effects: None,
            effects,
        }
    }
}

pub fn parse_schematic_file(path: &Path) -> Result<Schematic, Error> {
    let raw = std::fs::read_to_string(path).map_err(|source| Error::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let tokens = lex(&raw).map_err(|source| Error::SExpr {
        path: path.to_path_buf(),
        location: sexpr_error_location(&raw, &source),
        source,
    })?;
    KiCadSchematicParser::new(path.to_path_buf(), raw, tokens).parse_schematic()
}

// upstream: SCH_IO_KICAD_SEXPR::loadHierarchy per-subsheet catch —
//   items parsed before the exception stay on the child screen
// parity_status: partial
// local_kind: upstream-native
// divergence: recovery is at token granularity (the streaming
//   upstream lexer also retains a partially lexed item's earlier
//   tokens); parser-end fixups run best-effort on the partial screen
pub fn parse_schematic_file_partial(
    path: &Path,
) -> Result<(Schematic, Option<Error>), Error> {
    let raw = std::fs::read_to_string(path).map_err(|source| Error::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let (tokens, lex_error) = crate::token::lex_partial(&raw);
    let (schematic, parse_error) =
        KiCadSchematicParser::new(path.to_path_buf(), raw.clone(), tokens)
            .parse_schematic_partial();
    let combined_error = parse_error.or_else(|| {
        lex_error.map(|source| Error::SExpr {
            path: path.to_path_buf(),
            location: sexpr_error_location(&raw, &source),
            source,
        })
    });
    Ok((schematic, combined_error))
}

// upstream: SCH_IO_KICAD_SEXPR_PARSER::ParseLib and LIB_SYMBOL::Flatten
// parity_status: partial
// local_kind: upstream-native
// divergence: currently supports direct `.kicad_sym` symbol-file loading by path without the full
// symbol-library table / nickname resolver that KiCad threads through project settings
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub fn load_flattened_symbol_library_symbol(
    path: &Path,
    lib_nickname: &str,
    item_name: &str,
) -> Result<Option<LibSymbol>, Error> {
    // OLE2/CFB container (.SchLib) — binary, must dispatch before text read.
    {
        use std::io::Read;
        let mut signature = [0u8; 8];
        if let Ok(mut file) = std::fs::File::open(path) {
            if file.read_exact(&mut signature).is_ok()
                && signature == [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]
            {
                return Ok(parse_altium_flattened_symbol_library_symbol(
                    path, lib_nickname, item_name,
                ));
            }
        }
    }
    // upstream: SCH_IO_EASYEDAPRO::LoadSymbol() — .epro/.elibz (and .zip
    //   with a project "symbols" map) containers dispatch to the Pro
    //   parser, never the Std document finder
    if path.to_string_lossy().to_lowercase().ends_with(".epro")
        || path.to_string_lossy().to_lowercase().ends_with(".elibz")
    {
        return Ok(parse_easyeda_pro_flattened_symbol_library_symbol(
            path, lib_nickname, item_name,
        ));
    }
    // upstream: SCH_IO_EASYEDA::LoadSymbol() via FindSchFileInStream —
    //   .zip containers recurse to the first schematic/symbol document
    if path.to_string_lossy().to_lowercase().ends_with(".zip") {
        let bytes = std::fs::read(path).map_err(|source| Error::Io {
            path: path.to_path_buf(),
            source,
        })?;
        if easyedapro_project_json(&bytes)
            .and_then(|project| {
                project
                    .get("symbols")
                    .and_then(|symbols| symbols.as_object())
                    .map(|_| ())
            })
            .is_some()
        {
            return Ok(parse_easyeda_pro_flattened_symbol_library_symbol(
                path, lib_nickname, item_name,
            ));
        }
        return Ok(match easyeda_find_sch_document_in(
            &path.to_string_lossy().to_lowercase(),
            &bytes,
            0,
        ) {
            Some(raw) => parse_easyeda_flattened_symbol_library_symbol(
                path, &raw, lib_nickname, item_name,
            ),
            None => None,
        });
    }
    let raw = std::fs::read_to_string(path).map_err(|source| Error::Io {
        path: path.to_path_buf(),
        source,
    })?;

    // upstream: SCH_IO_KICAD_LEGACY_LIB_CACHE::LoadPart() dispatch by library format
    // parity_status: partial
    // local_kind: upstream-native
    // divergence: format detection is by file header text instead of the typed
    //   library-table row type; parse errors collapse to Ok(None) like the
    //   adapter's null-symbol result instead of throwing IO_ERROR
    // local_only_reason: none
    // replaced_by: none
    // remove_when: none
    let trimmed = raw.trim_start();
    if easyeda_document_type(&raw).is_some() {
        return Ok(parse_easyeda_flattened_symbol_library_symbol(
            path, &raw, lib_nickname, item_name,
        ));
    }
    if eagle_header_present(&raw) {
        return Ok(parse_eagle_flattened_symbol_library_symbol(
            path, &raw, lib_nickname, item_name,
        ));
    }
    if trimmed.starts_with("EESchema-LIBRARY") || raw.contains("\nDEF ") {
        return Ok(parse_legacy_flattened_symbol_library_symbol(
            path, &raw, lib_nickname, item_name,
        ));
    }
    // upstream: ParseLib parses the actual file with its declared
    //   version (version-gated token conversions such as empty-tilde
    //   depend on it); the subset re-parse must carry the same version
    let file_version = symbol_library_file_version(&raw);
    let mut extracted = Vec::<String>::new();
    let mut current_name = Some(item_name.to_string());
    let mut visited = std::collections::BTreeSet::new();

    while let Some(symbol_name) = current_name.take() {
        if !visited.insert(symbol_name.clone()) {
            break;
        }

        let Some(block) = extract_top_level_symbol_block(&raw, &symbol_name) else {
            return Ok(None);
        };
        extracted.push(block.clone());

        let subset_raw = build_symbol_library_subset_text(&extracted, file_version);
        let tokens = lex(&subset_raw).map_err(|source| Error::SExpr {
            path: path.to_path_buf(),
            location: sexpr_error_location(&subset_raw, &source),
            source,
        })?;
        let subset_symbols = KiCadSchematicParser::new(path.to_path_buf(), subset_raw, tokens)
            .parse_symbol_library()?;
        current_name = subset_symbols
            .iter()
            .find(|symbol| symbol.lib_id == symbol_name || symbol.name == symbol_name)
            .and_then(|symbol| symbol.extends.clone());
    }

    let subset_raw = build_symbol_library_subset_text(&extracted, file_version);
    let tokens = lex(&subset_raw).map_err(|source| Error::SExpr {
        path: path.to_path_buf(),
        location: sexpr_error_location(&subset_raw, &source),
        source,
    })?;
    KiCadSchematicParser::new(path.to_path_buf(), subset_raw, tokens)
        .parse_symbol_library()
        .map(|symbols| {
            let symbol_index = symbols
                .iter()
                .cloned()
                .map(|symbol| {
                    let key = symbol
                        .lib_id
                        .rsplit(':')
                        .next()
                        .unwrap_or(symbol.lib_id.as_str())
                        .to_string();
                    (key, symbol)
                })
                .collect::<std::collections::HashMap<_, _>>();
            let mut cache = std::collections::HashMap::new();
            KiCadSchematicParser::flatten_local_lib_symbol(
                item_name,
                &symbol_index,
                &mut cache,
                &mut std::collections::BTreeSet::new(),
            )
            .map(|mut symbol| {
                symbol.lib_id = format!("{lib_nickname}:{item_name}");
                symbol
            })
        })
}


// upstream: SCH_IO_EAGLE::checkHeader() — first 8 lines contain "<eagle"
// parity_status: same
// local_kind: upstream-native
// divergence: none
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn eagle_header_present(raw: &str) -> bool {
    raw.lines().take(8).any(|line| line.contains("<eagle"))
}

struct XmlElem {
    name: String,
    attrs: std::collections::BTreeMap<String, String>,
    children: Vec<XmlElem>,
    text: String,
}

fn xml_unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(idx) = rest.find('&') {
        out.push_str(&rest[..idx]);
        let after = &rest[idx + 1..];
        let Some(end) = after.find(';') else {
            out.push('&');
            break;
        };
        let entity = &after[..end];
        match entity {
            "amp" => out.push('&'),
            "lt" => out.push('<'),
            "gt" => out.push('>'),
            "quot" => out.push('"'),
            "apos" => out.push('\''),
            _ => {
                out.push('&');
                out.push_str(entity);
                out.push(';');
            }
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

// Minimal XML scanner for Eagle .lbr documents (elements/attributes/text;
// comments, processing instructions, directives and CDATA skipped as
// non-markup). Unbalanced or malformed markup yields None, mirroring
// wxXmlDocument::Load failure inside ensureLoadedLibrary().
fn parse_eagle_xml(raw: &str) -> Option<XmlElem> {
    let bytes = raw.as_bytes();
    let mut pos = 0usize;
    let mut stack: Vec<XmlElem> = Vec::new();
    let mut root: Option<XmlElem> = None;
    let skip_ws = |pos: &mut usize| {
        while *pos < bytes.len() && bytes[*pos].is_ascii_whitespace() {
            *pos += 1;
        }
    };
    while pos < bytes.len() {
        if bytes[pos] != b'<' {
            // Text content until next markup.
            let start = pos;
            while pos < bytes.len() && bytes[pos] != b'<' {
                pos += 1;
            }
            if let Some(top) = stack.last_mut() {
                top.text.push_str(&xml_unescape(&raw[start..pos]));
            }
            continue;
        }
        if raw[pos..].starts_with("<!--") {
            let end = raw[pos + 4..].find("-->")? + pos + 4;
            pos = end + 3;
            continue;
        }
        if raw[pos..].starts_with("<![CDATA[") {
            let end = raw[pos + 9..].find("]]>")? + pos + 9;
            if let Some(top) = stack.last_mut() {
                top.text.push_str(&raw[pos + 9..end]);
            }
            pos = end + 3;
            continue;
        }
        if raw[pos..].starts_with("<?") {
            let end = raw[pos + 2..].find("?>")? + pos + 2;
            pos = end + 2;
            continue;
        }
        if raw[pos..].starts_with("<!") {
            let end = raw[pos + 2..].find('>')? + pos + 2;
            pos = end + 1;
            continue;
        }
        if raw[pos..].starts_with("</") {
            let name_start = pos + 2;
            let end = raw[name_start..].find('>')? + name_start;
            let name = raw[name_start..end].trim();
            let elem = stack.pop()?;
            if elem.name != name {
                return None;
            }
            match stack.last_mut() {
                Some(parent) => parent.children.push(elem),
                None => {
                    if root.is_some() {
                        return None;
                    }
                    root = Some(elem);
                }
            }
            pos = end + 1;
            continue;
        }
        // Start tag.
        pos += 1;
        let name_start = pos;
        while pos < bytes.len()
            && !bytes[pos].is_ascii_whitespace()
            && bytes[pos] != b'>'
            && bytes[pos] != b'/'
        {
            pos += 1;
        }
        let name = raw[name_start..pos].to_string();
        if name.is_empty() {
            return None;
        }
        let mut attrs = std::collections::BTreeMap::new();
        let mut self_closing = false;
        loop {
            skip_ws(&mut pos);
            if pos >= bytes.len() {
                return None;
            }
            if bytes[pos] == b'>' {
                pos += 1;
                break;
            }
            if bytes[pos] == b'/' && bytes.get(pos + 1) == Some(&b'>') {
                self_closing = true;
                pos += 2;
                break;
            }
            let attr_start = pos;
            while pos < bytes.len()
                && bytes[pos] != b'='
                && !bytes[pos].is_ascii_whitespace()
                && bytes[pos] != b'>'
                && bytes[pos] != b'/'
            {
                pos += 1;
            }
            let attr_name = raw[attr_start..pos].to_string();
            skip_ws(&mut pos);
            if attr_name.is_empty() || pos >= bytes.len() || bytes[pos] != b'=' {
                return None;
            }
            pos += 1;
            skip_ws(&mut pos);
            if pos >= bytes.len() || (bytes[pos] != b'"' && bytes[pos] != b'\'') {
                return None;
            }
            let quote = bytes[pos];
            pos += 1;
            let value_start = pos;
            while pos < bytes.len() && bytes[pos] != quote {
                pos += 1;
            }
            if pos >= bytes.len() {
                return None;
            }
            attrs.insert(
                attr_name,
                xml_unescape(&raw[value_start..pos]),
            );
            pos += 1;
        }
        let elem = XmlElem {
            name,
            attrs,
            children: Vec::new(),
            text: String::new(),
        };
        if self_closing {
            match stack.last_mut() {
                Some(parent) => parent.children.push(elem),
                None => {
                    if root.is_some() {
                        return None;
                    }
                    root = Some(elem);
                }
            }
        } else {
            stack.push(elem);
        }
    }
    if !stack.is_empty() {
        return None;
    }
    root
}

fn xml_child<'a>(elem: &'a XmlElem, name: &str) -> Option<&'a XmlElem> {
    elem.children.iter().find(|child| child.name == name)
}

fn xml_descendant<'a>(elem: &'a XmlElem, name: &str) -> Option<&'a XmlElem> {
    if elem.name == name {
        return Some(elem);
    }
    elem.children.iter().find_map(|child| xml_descendant(child, name))
}

// upstream: SCH_IO_EAGLE::CanReadLibrary()/ensureLoadedLibrary()
//   enumerate probe — header present, XML loads, root <eagle> carries a
//   <drawing><library> (legacy Eagle 6 used <library> under <drawing> too)
// parity_status: partial
// local_kind: upstream-native
// divergence: structural XML scan instead of wxXmlDocument + full
//   EAGLE_DOC conversion; symbol conversion errors beyond malformed XML
//   are not probed here (they settle at load time instead)
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(crate) fn eagle_symbol_library_opens(path: &Path) -> bool {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return false;
    };
    if !eagle_header_present(&raw) {
        return false;
    }
    let Some(root) = parse_eagle_xml(&raw) else {
        return false;
    };
    root.name == "eagle" && xml_descendant(&root, "library").is_some()
}

// upstream: PCB_IO_EAGLE::cacheLib() + loadLibrary() package templates
//   (FootprintEnumerate/FootprintLoad) — templates keyed by package name
//   with illegal filename chars replaced; cacheLib swallows every load
//   error, so unopenable/malformed files simply yield no templates
// parity_status: partial
// local_kind: upstream-native
// divergence: structural scan only — package bodies are not converted
//   (a package whose body conversion throws upstream still enumerates
//   here), and <layers> must contain at least one <layer> (kicad-cli
//   probe: empty <layers/> yields no templates upstream)
pub(crate) fn eagle_footprint_packages(path: &Path) -> Vec<String> {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let Some(root) = parse_eagle_xml(&raw) else {
        return Vec::new();
    };
    if root.name != "eagle" {
        return Vec::new();
    }
    let Some(drawing) = xml_child(&root, "drawing") else {
        return Vec::new();
    };
    let Some(layers) = xml_child(drawing, "layers") else {
        return Vec::new();
    };
    if !layers.children.iter().any(|child| child.name == "layer") {
        return Vec::new();
    }
    let Some(library) = xml_child(drawing, "library") else {
        return Vec::new();
    };
    let Some(packages) = xml_child(library, "packages") else {
        return Vec::new();
    };
    packages
        .children
        .iter()
        .filter(|child| child.name == "package")
        .filter_map(|child| child.attrs.get("name"))
        .filter(|name| !name.is_empty())
        .map(|name| name.replace(['/', ':'], "_"))
        .collect()
}

// upstream: SCH_IO_EAGLE::loadLibrary() + loadSymbol()/loadPin() for the
//   requested deviceset+device: gates become units (sorted by gate name,
//   upstream std::map iteration), pins numbered sequentially per gate
//   (connect-pad mapping unported), positions (x,-y) in mils->mm,
//   orientation from rot, lengths short/middle/long/point = 100/200/300/0
//   mils (absent = long), types via pinDirectionsMap (default bidi).
//   Graphics elements are not converted (recorded divergence: ERC
//   mismatch comparison against embedded copies will differ).
// parity_status: partial
// local_kind: upstream-native
// divergence: see above; <connects> pad-number mapping unported (pins
//   keep sequential numbers); description text is taken verbatim
//   (upstream convertDescription unescapes HTML entities)
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn parse_eagle_flattened_symbol_library_symbol(
    path: &Path,
    raw: &str,
    lib_nickname: &str,
    item_name: &str,
) -> Option<LibSymbol> {
    let _ = path;
    let root = parse_eagle_xml(raw)?;
    let library = xml_descendant(&root, "library")?;
    let symbols_elem = xml_child(library, "symbols")?;
    let devicesets_elem = xml_child(library, "devicesets")?;

    let eagle_attr = |elem: &XmlElem, key: &str| elem.attrs.get(key).cloned().unwrap_or_default();
    let mils_to_mm = |value: &str| value.parse::<f64>().unwrap_or(0.0) * 0.0254;

    for deviceset in devicesets_elem
        .children
        .iter()
        .filter(|child| child.name == "deviceset")
    {
        let ds_name = eagle_attr(deviceset, "name");
        let Some(devices_elem) = xml_child(deviceset, "devices") else {
            continue;
        };
        for device in devices_elem
            .children
            .iter()
            .filter(|child| child.name == "device")
        {
            let symbol_name = format!("{}{}", ds_name, eagle_attr(device, "name"))
                .replace('*', "");
            if symbol_name != item_name {
                continue;
            }

            let mut symbol = LibSymbol::new(item_name.to_string());
            symbol.lib_id = format!("{lib_nickname}:{item_name}");
            symbol.locked_units = true;
            if let Some(description) = xml_child(deviceset, "description") {
                let text = description.text.trim().to_string();
                if !text.is_empty() {
                    symbol.description = Some(text);
                }
            }
            let prefix = eagle_attr(deviceset, "prefix");
            let package = eagle_attr(device, "package");
            for property in &mut symbol.properties {
                match property.kind {
                    crate::model::PropertyKind::SymbolReference => {
                        if prefix.is_empty() {
                            property.visible = false;
                        } else if package.is_empty() {
                            property.value = format!("#{prefix}");
                        } else {
                            property.value = prefix.clone();
                        }
                    }
                    crate::model::PropertyKind::SymbolValue => {
                        property.value = symbol_name.clone();
                    }
                    crate::model::PropertyKind::SymbolFootprint => {
                        if !package.is_empty() {
                            property.value = format!("{lib_nickname}:{package}");
                        }
                    }
                    _ => {}
                }
            }

            let mut units: Vec<crate::model::LibSymbolUnit> = Vec::new();
            let mut any_supply_pin = false;
            if let Some(gates_elem) = xml_child(deviceset, "gates") {
                let mut gates: Vec<&XmlElem> = gates_elem
                    .children
                    .iter()
                    .filter(|child| child.name == "gate")
                    .collect();
                gates.sort_by_key(|gate| eagle_attr(gate, "name"));
                let mut gate_number = 0i32;
                for gate in gates {
                    let gate_symbol_name = eagle_attr(gate, "symbol");
                    let Some(gate_symbol) = symbols_elem
                        .children
                        .iter()
                        .find(|child| child.name == "symbol" && eagle_attr(child, "name") == gate_symbol_name)
                    else {
                        continue;
                    };
                    gate_number += 1;
                    let mut draw_items = Vec::new();
                    let mut pin_count = 0i32;
                    for pin_elem in gate_symbol.children.iter().filter(|c| c.name == "pin") {
                        pin_count += 1;
                        let direction = eagle_attr(pin_elem, "direction").to_lowercase();
                        if direction == "sup" {
                            any_supply_pin = true;
                        }
                        let electrical_type = match direction.as_str() {
                            "in" => "input",
                            "out" => "output",
                            "io" | "" => "bidirectional",
                            "pas" => "passive",
                            "nc" => "no_connect",
                            "oc" => "open_collector",
                            "hiz" => "tri_state",
                            "pwr" | "sup" => "power_in",
                            _ => "bidirectional",
                        };
                        let rot_text = eagle_attr(pin_elem, "rot");
                        let rot_digits = rot_text
                            .trim_start_matches("MR")
                            .trim_start_matches('R');
                        let rot = rot_digits.parse::<i32>().unwrap_or(0);
                        let angle = (360 - rot).rem_euclid(360) as f64;
                        let length = match eagle_attr(pin_elem, "length").as_str() {
                            "short" => 2.54,
                            "middle" => 5.08,
                            "point" => 0.0,
                            _ => 7.62,
                        };
                        let graphic_shape = match eagle_attr(pin_elem, "function").as_str() {
                            "dot" => "inverted",
                            "clk" => "clock",
                            "dotclk" => "inverted_clock",
                            _ => "line",
                        };
                        draw_items.push(crate::model::LibDrawItem {
                            kind: "pin".to_string(),
                            is_private: false,
                            field_ordinal: None,
                            field_id: None,
                            unit_number: gate_number,
                            body_style: 1,
                            visible: true,
                            show_name: false,
                            can_autoplace: false,
                            at: Some([
                                mils_to_mm(&eagle_attr(pin_elem, "x")),
                                -mils_to_mm(&eagle_attr(pin_elem, "y")),
                            ]),
                            angle: Some(angle),
                            points: Vec::new(),
                            end: None,
                            radius: None,
                            arc_center: None,
                            arc_start_angle: None,
                            arc_end_angle: None,
                            length: Some(length),
                            text: None,
                            name: Some(eagle_attr(pin_elem, "name")),
                            number: Some(pin_count.to_string()),
                            name_effects: None,
                            number_effects: None,
                            electrical_type: Some(electrical_type.to_string()),
                            graphic_shape: Some(graphic_shape.to_string()),
                            alternates: std::collections::BTreeMap::new(),
                            stroke: None,
                            fill: None,
                            effects: None,
                            margins: None,
                        });
                    }
                    let has_pins = !draw_items.is_empty();
                    units.push(crate::model::LibSymbolUnit {
                        name: format!("{item_name}_{gate_number}_1"),
                        unit_number: gate_number,
                        body_style: 1,
                        unit_name: None,
                        draw_item_kinds: if has_pins { vec!["pin".to_string()] } else { Vec::new() },
                        draw_items,
                    });
                }
            }
            if any_supply_pin && units.len() == 1 {
                symbol.power = true;
            }
            if !units.is_empty() {
                symbol.units = units;
            }
            return Some(symbol);
        }
    }
    None
}

// upstream: CFB::CompoundFileReader (OLE2 compound file) as used by
//   ALTIUM_COMPOUND_FILE — FAT/DIFAT/miniFAT chain walking over the
//   in-memory buffer
// parity_status: partial
// local_kind: upstream-native
// divergence: read-only subset (regular + mini FAT streams); transaction
//   signatures, sector validation depth and error taxonomy are reduced
//   to Ok/None
// local_only_reason: none
// replaced_by: none
// remove_when: none
struct CfbEntry {
    name: String,
    is_stream: bool,
    data: Vec<u8>,
}

// upstream: wxZipInputStream sequential entry iteration (EasyEDA
//   FindBoardInStream/FindSchFileInStream zip recursion and
//   EASYEDAPRO::FindJsonFile) — central-directory based minimal reader:
//   stored (0) and deflate (8) entries only, in archive order
// parity_status: partial
// local_kind: upstream-native
// divergence: bzip2/lzma/zstd/deflate64 entry methods are skipped
//   (unreadable) instead of decompressed; entry sizes resolved
//   through ZIP64 extras are truncated to u32 (multi-GiB entries
//   unsupported)
// local_only_reason: none
// replaced_by: none
// remove_when: none
struct ZipEntryData {
    name: String,
    data: Vec<u8>,
}

fn zip_entries(data: &[u8]) -> Vec<ZipEntryData> {
    use std::io::Read as _;
    let u16_at = |off: usize| -> Option<u16> {
        data.get(off..off + 2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
    };
    let u32_at = |off: usize| -> Option<u32> {
        data.get(off..off + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    // Locate End of Central Directory (scan backwards from EOF;
    //   validate the comment length lands exactly on EOF so nested
    //   archives' signatures inside entry data do not false-match).
    let mut eocd_found = None;
    let search_start = data.len().saturating_sub(22 + 65536);
    for pos in (search_start..=data.len().saturating_sub(22)).rev() {
        if u32_at(pos) == Some(0x0605_4b50) {
            let comment_len = u16_at(pos + 20).unwrap_or(0) as usize;
            if pos + 22 + comment_len == data.len() {
                eocd_found = Some(pos);
                break;
            }
        }
    }
    let Some(eocd) = eocd_found else {
        return Vec::new();
    };
    let u64_at = |off: usize| -> Option<u64> {
        data.get(off..off + 8)
            .map(|b| u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]))
    };
    let Some(mut entry_count) = u16_at(eocd + 10).map(|v| v as u64) else {
        return Vec::new();
    };
    let Some(mut cd_offset) = u32_at(eocd + 16).map(|v| v as u64) else {
        return Vec::new();
    };
    // ZIP64: End of Central Directory locator (20 bytes immediately
    //   before the EOCD) points at the ZIP64 EOCD record carrying the
    //   real count/offset when the classic fields hold sentinels
    if entry_count == 0xFFFF || cd_offset == 0xFFFF_FFFF {
        if let Some(locator) = eocd.checked_sub(20) {
            if u32_at(locator) == Some(0x0706_4b50) {
                if let Some(rec_off) = u64_at(locator + 8).map(|v| v as usize) {
                    if u32_at(rec_off) == Some(0x0606_4b50) {
                        if entry_count == 0xFFFF {
                            entry_count = u64_at(rec_off + 32).unwrap_or(0);
                        }
                        if cd_offset == 0xFFFF_FFFF {
                            cd_offset = u64_at(rec_off + 48).unwrap_or(0);
                        }
                    }
                }
            }
        }
    }
    let mut pos = cd_offset as usize;
    let mut entries = Vec::new();
    while entry_count > 0 {
        entry_count -= 1;
        if u32_at(pos) != Some(0x0201_4b50) {
            break;
        }
        let (Some(method), Some(mut comp_size), Some(mut uncomp_size), Some(name_len), Some(extra_len), Some(comment_len), Some(mut local_off)) = (
            u16_at(pos + 10),
            u32_at(pos + 20),
            u32_at(pos + 24),
            u16_at(pos + 28),
            u16_at(pos + 30),
            u16_at(pos + 32),
            u32_at(pos + 42),
        ) else {
            break;
        };
        let name_start = pos + 46;
        let Some(name_bytes) = data.get(name_start..name_start + name_len as usize) else {
            break;
        };
        let name = String::from_utf8_lossy(name_bytes).into_owned();
        // ZIP64 extra field (0x0001): 8-byte values in order for each
        //   classic field holding its sentinel (uncomp, comp, offset)
        if uncomp_size == 0xFFFF_FFFF || comp_size == 0xFFFF_FFFF || local_off == 0xFFFF_FFFF {
            let extra_start = name_start + name_len as usize;
            let extra_end = extra_start + extra_len as usize;
            let mut cursor = extra_start;
            let mut resolved = true;
            while cursor + 4 <= extra_end {
                let (Some(tag), Some(size)) = (u16_at(cursor), u16_at(cursor + 2)) else {
                    resolved = false;
                    break;
                };
                let block_start = cursor + 4;
                let block_end = block_start + size as usize;
                if tag == 0x0001 {
                    let mut p = block_start;
                    let take64 = |p: &mut usize| -> Option<u64> {
                        let v = u64_at(*p)?;
                        *p += 8;
                        Some(v)
                    };
                    if uncomp_size == 0xFFFF_FFFF {
                        match take64(&mut p) {
                            Some(v) => uncomp_size = v as u32,
                            None => resolved = false,
                        }
                    }
                    if resolved && comp_size == 0xFFFF_FFFF {
                        match take64(&mut p) {
                            Some(v) => comp_size = v as u32,
                            None => resolved = false,
                        }
                    }
                    if resolved && local_off == 0xFFFF_FFFF {
                        match take64(&mut p) {
                            Some(v) => local_off = v as u32,
                            None => resolved = false,
                        }
                    }
                    break;
                }
                cursor = block_end;
            }
            if !resolved {
                pos = name_start + name_len as usize + extra_len as usize + comment_len as usize;
                continue;
            }
            let _ = uncomp_size;
        }
        pos = name_start + name_len as usize + extra_len as usize + comment_len as usize;
        // Local header: skip fixed part + name + extra to reach data.
        let lo = local_off as usize;
        if u32_at(lo) != Some(0x0403_4b50) {
            continue;
        }
        let (Some(l_name_len), Some(l_extra_len)) = (u16_at(lo + 26), u16_at(lo + 28)) else {
            continue;
        };
        let data_start = lo + 30 + l_name_len as usize + l_extra_len as usize;
        let Some(comp) = data.get(data_start..data_start + comp_size as usize) else {
            continue;
        };
        let decoded = match method {
            0 => Some(comp.to_vec()),
            8 => {
                let mut decoder = flate2::read::DeflateDecoder::new(comp);
                let mut out = Vec::new();
                decoder.read_to_end(&mut out).ok().map(|_| out)
            }
            _ => None,
        };
        if let Some(data) = decoded {
            entries.push(ZipEntryData { name, data });
        }
    }
    entries
}

struct CfbReader {
    buffer: Vec<u8>,
    sector_size: usize,
    mini_size: usize,
    mini_cutoff: u32,
    fat: Vec<i64>,
    mini_fat: Vec<i64>,
    root_start: i64,
    entries: Vec<CfbEntry>,
}

fn cfb_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    let chunk = bytes.get(offset..offset + 2)?;
    Some(u16::from_le_bytes([chunk[0], chunk[1]]))
}

fn cfb_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    let chunk = bytes.get(offset..offset + 4)?;
    Some(u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
}

impl CfbReader {
    fn sector(&self, index: i64) -> Option<&[u8]> {
        let start = 512usize.checked_add((index as usize).checked_mul(self.sector_size)?)?;
        self.buffer.get(start..start + self.sector_size)
    }

    fn chain(&self, mut sector: i64, table: &[i64]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut guard = 0;
        while sector >= 0 {
            guard += 1;
            if guard >= 1_000_000 {
                break;
            }
            match table.get(sector as usize) {
                Some(&next) => {
                    let Some(bytes) = self.sector(sector).map(|bytes| bytes.to_vec()) else {
                        break;
                    };
                    out.extend_from_slice(&bytes);
                    sector = next;
                }
                None => break,
            }
        }
        out
    }

    fn open(path: &Path) -> Option<Self> {
        let buffer = std::fs::read(path).ok()?;
        Self::open_bytes(buffer)
    }

    fn open_bytes(buffer: Vec<u8>) -> Option<Self> {
        if buffer.len() < 512
            || buffer[..8] != [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]
        {
            return None;
        }
        let sector_shift = cfb_u16(&buffer, 30)? as usize;
        let sector_size = 1usize << sector_shift;
        if !(512..=4096).contains(&sector_size) {
            return None;
        }
        let mini_size = 1usize << (cfb_u16(&buffer, 32)? as usize);
        let mini_cutoff = cfb_u32(&buffer, 56).unwrap_or(4096);
        let first_dir = cfb_u32(&buffer, 48)? as i64;

        // DIFAT: header array (109 entries) + extension sector chain.
        let mut difat: Vec<i64> = (0..109)
            .filter_map(|i| cfb_u32(&buffer, 76 + i * 4))
            .filter(|&v| v < 0xFFFFFFFA)
            .map(|v| v as i64)
            .collect();
        let mut difat_sector = cfb_u32(&buffer, 68)? as i64;
        let mut guard = 0;
        while difat_sector >= 0 && difat_sector < 0xFFFFFFFA && guard < 100_000 {
            guard += 1;
            let start = 512 + (difat_sector as usize) * sector_size;
            let entries_per = sector_size / 4 - 1;
            if start + sector_size > buffer.len() {
                break;
            }
            for i in 0..entries_per {
                let value = cfb_u32(&buffer, start + i * 4).unwrap_or(0xFFFFFFFF);
                if value < 0xFFFFFFFA {
                    difat.push(value as i64);
                }
            }
            difat_sector = cfb_u32(&buffer, start + entries_per * 4)? as i64;
        }

        let mut reader = Self {
            buffer,
            sector_size,
            mini_size,
            mini_cutoff,
            fat: Vec::new(),
            mini_fat: Vec::new(),
            root_start: -1,
            entries: Vec::new(),
        };
        for &sector in &difat {
            let Some(bytes) = reader.sector(sector).map(|bytes| bytes.to_vec()) else {
                continue;
            };
            for chunk in bytes.chunks_exact(4) {
                reader
                    .fat
                    .push(i32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]) as i64);
            }
        }
        if reader.fat.is_empty() {
            return None;
        }

        // Directory chain.
        let dir_bytes = reader.chain(first_dir, &reader.fat.clone());
        struct RawEntry {
            name: String,
            obj_type: u8,
            start: i64,
            size: u64,
            left: i64,
            right: i64,
            child: i64,
        }
        let mut raw_entries: Vec<RawEntry> = Vec::new();
        for chunk in dir_bytes.chunks_exact(128) {
            let name_len = cfb_u16(chunk, 64).unwrap_or(0) as usize;
            if name_len < 2 || name_len > 64 {
                continue;
            }
            let mut units: Vec<u8> = Vec::new();
            for i in (0..name_len - 2).step_by(2) {
                units.extend_from_slice(&chunk[i..i + 2]);
            }
            let name = String::from_utf16_lossy(
                &units
                    .chunks_exact(2)
                    .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                    .collect::<Vec<_>>(),
            );
            raw_entries.push(RawEntry {
                name,
                obj_type: chunk[66],
                start: i32::from_le_bytes([
                    chunk[116],
                    chunk[117],
                    chunk[118],
                    chunk[119],
                ]) as i64,
                size: u64::from_le_bytes([
                    chunk[120], chunk[121], chunk[122], chunk[123], chunk[124], chunk[125],
                    chunk[126], chunk[127],
                ]),
                left: i32::from_le_bytes([chunk[68], chunk[69], chunk[70], chunk[71]]) as i64,
                right: i32::from_le_bytes([chunk[72], chunk[73], chunk[74], chunk[75]]) as i64,
                child: i32::from_le_bytes([chunk[76], chunk[77], chunk[78], chunk[79]]) as i64,
            });
        }
        if raw_entries.is_empty() {
            return None;
        }
        let root = &raw_entries[0];
        reader.root_start = root.start;
        let root_stream_size = root.size;

        // MiniFAT chain.
        let first_minifat = cfb_u32(&reader.buffer, 60).unwrap_or(0xFFFFFFFF) as i64;
        if first_minifat >= 0 && first_minifat < 0xFFFFFFFA {
            let minifat_bytes = reader.chain(first_minifat, &reader.fat.clone());
            for chunk in minifat_bytes.chunks_exact(4) {
                reader
                    .mini_fat
                    .push(i32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]) as i64);
            }
        }
        let mini_stream = if reader.root_start >= 0 {
            let mut data = reader.chain(reader.root_start, &reader.fat.clone());
            data.truncate(root_stream_size as usize);
            data
        } else {
            Vec::new()
        };

        // Flatten the storage tree (child/sibling links), prefixing paths.
        fn visit(
            reader: &CfbReader,
            raw_entries: &[RawEntry],
            mini_stream: &[u8],
            index: i64,
            prefix: &str,
            out: &mut Vec<CfbEntry>,
            depth: usize,
        ) {
            if index < 0 || depth > 64 {
                return;
            }
            let Some(entry) = raw_entries.get(index as usize) else {
                return;
            };
            visit(reader, raw_entries, mini_stream, entry.left, prefix, out, depth + 1);
            visit(reader, raw_entries, mini_stream, entry.right, prefix, out, depth + 1);
            let name = if prefix.is_empty() {
                entry.name.clone()
            } else {
                format!("{prefix}/{}", entry.name)
            };
            if entry.obj_type == 2 {
                let size = entry.size as usize;
                let data = if (size as u64) < reader.mini_cutoff as u64 {
                    let mut data = Vec::new();
                    let mut sector = entry.start;
                    let mut guard = 0;
                    while sector >= 0 {
                        guard += 1;
                        if guard >= 1_000_000 {
                            break;
                        }
                        let start = (sector as usize) * reader.mini_size;
                        let piece = mini_stream
                            .get(start..(start + reader.mini_size).min(mini_stream.len()))
                            .map(|piece| piece.to_vec());
                        match piece {
                            Some(piece) => data.extend_from_slice(&piece),
                            None => break,
                        }
                        match reader.mini_fat.get(sector as usize) {
                            Some(&next) => sector = next,
                            None => break,
                        }
                    }
                    data.truncate(size);
                    data
                } else {
                    let mut data = reader.chain(entry.start, &reader.fat.clone());
                    data.truncate(size);
                    data
                };
                out.push(CfbEntry {
                    name: name.clone(),
                    is_stream: true,
                    data,
                });
            } else if entry.obj_type == 5 {
                out.push(CfbEntry {
                    name: name.clone(),
                    is_stream: false,
                    data: Vec::new(),
                });
            }
            visit(reader, raw_entries, mini_stream, entry.child, &name, out, depth + 1);
        }
        let mut entries = Vec::new();
        if raw_entries[0].obj_type == 5 {
            visit(&reader, &raw_entries, &mini_stream, raw_entries[0].child, "", &mut entries, 0);
        }
        reader.entries = entries;
        Some(reader)
    }

    fn stream(&self, path: &str) -> Option<&[u8]> {
        self.entries
            .iter()
            .find(|entry| entry.is_stream && entry.name.eq_ignore_ascii_case(path))
            .map(|entry| entry.data.as_slice())
    }
}

// upstream: ALTIUM_BINARY_PARSER::ReadProperties() record framing —
//   u32 LE length (top byte flags binary), payload text
//   "|KEY=VALUE|...\0"; binary records dispatch to the pin handler
// parity_status: partial
// local_kind: upstream-native
// divergence: values are byte strings trimmed of the trailing NUL only
//   (upstream converts ISO-8859-1 to wxString; non-ASCII bytes pass
//   through lossily here)
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn altium_read_properties(
    bytes: &[u8],
    pos: &mut usize,
) -> Option<std::collections::BTreeMap<String, String>> {
    if bytes.len() - *pos < 4 {
        return None;
    }
    let length_word = u32::from_le_bytes([
        bytes[*pos],
        bytes[*pos + 1],
        bytes[*pos + 2],
        bytes[*pos + 3],
    ]);
    *pos += 4;
    let is_binary = length_word & 0xFF00_0000 != 0;
    let length = (length_word & 0x00FF_FFFF) as usize;
    if length > bytes.len() - *pos {
        return None;
    }
    let payload = &bytes[*pos..*pos + length];
    *pos += length;
    if length == 0 {
        return Some(std::collections::BTreeMap::new());
    }
    if is_binary {
        return altium_read_binary_pin(payload);
    }
    let text = &payload[..payload.len() - usize::from(payload.last() == Some(&0))];
    let text = String::from_utf8_lossy(text);
    let mut props = std::collections::BTreeMap::new();
    for token in text.split('|') {
        if token.is_empty() {
            continue;
        }
        match token.split_once('=') {
            Some((key, value)) => {
                props.insert(key.to_string(), value.to_string());
            }
            None => {
                props.insert(token.to_string(), String::new());
            }
        }
    }
    Some(props)
}

// upstream: handleBinaryPinLambda in ParseLibFile — binary PIN record
//   layout (int32 id, byte, i16 ownerpartid, bytes, pascal strings...)
// parity_status: partial
// local_kind: upstream-native
// divergence: trailing COLOR/PART fields are read by the same layout;
//   bytes consumed beyond the documented prefix are ignored
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn altium_read_binary_pin(data: &[u8]) -> Option<std::collections::BTreeMap<String, String>> {
    struct Cursor<'a> {
        bytes: &'a [u8],
        pos: usize,
    }
    impl Cursor<'_> {
        fn take(&mut self, n: usize) -> Option<&[u8]> {
            let out = self.bytes.get(self.pos..self.pos + n)?;
            self.pos += n;
            Some(out)
        }
        fn byte(&mut self) -> Option<u8> {
            Some(self.take(1)?[0])
        }
        fn i16(&mut self) -> Option<i32> {
            let b = self.take(2)?;
            Some(i16::from_le_bytes([b[0], b[1]]) as i32)
        }
        fn i32(&mut self) -> Option<i32> {
            let b = self.take(4)?;
            Some(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        }
        fn short_pascal(&mut self) -> Option<String> {
            let len = self.byte()? as usize;
            Some(String::from_utf8_lossy(self.take(len)?).into_owned())
        }
    }
    let mut cur = Cursor { bytes: data, pos: 0 };
    if cur.i32()? != 2 {
        return None;
    }
    let mut props = std::collections::BTreeMap::new();
    props.insert("RECORD".to_string(), "2".to_string());
    cur.byte()?;
    props.insert(
        "OWNERPARTID".to_string(),
        cur.i16()?.to_string(),
    );
    props.insert(
        "OWNERPARTDISPLAYMODE".to_string(),
        cur.byte()?.to_string(),
    );
    props.insert("SYMBOL_INNEREDGE".to_string(), cur.byte()?.to_string());
    props.insert("SYMBOL_OUTEREDGE".to_string(), cur.byte()?.to_string());
    props.insert("SYMBOL_INNER".to_string(), cur.byte()?.to_string());
    props.insert("SYMBOL_OUTER".to_string(), cur.byte()?.to_string());
    props.insert("TEXT".to_string(), cur.short_pascal()?);
    cur.byte()?;
    props.insert("ELECTRICAL".to_string(), cur.byte()?.to_string());
    props.insert("PINCONGLOMERATE".to_string(), cur.byte()?.to_string());
    props.insert("PINLENGTH".to_string(), cur.i16()?.to_string());
    props.insert("LOCATION.X".to_string(), cur.i16()?.to_string());
    props.insert("LOCATION.Y".to_string(), cur.i16()?.to_string());
    cur.i32()?;
    props.insert("NAME".to_string(), cur.short_pascal()?);
    props.insert("DESIGNATOR".to_string(), cur.short_pascal()?);
    props.insert("SWAPIDGROUP".to_string(), cur.short_pascal()?);
    Some(props)
}

fn altium_prop_int(
    props: &std::collections::BTreeMap<String, String>,
    key: &str,
) -> i64 {
    props
        .get(key)
        .and_then(|v| v.trim().parse::<i64>().ok())
        .unwrap_or(0)
}

fn altium_prop_str<'a>(
    props: &'a std::collections::BTreeMap<String, String>,
    key: &str,
) -> &'a str {
    props.get(key).map(String::as_str).unwrap_or("")
}

// upstream: SCH_IO_ALTIUM::ParseLibHeader() — FileHeader stream must
//   carry HEADER "Protel for Windows - Schematic Library Editor Binary
//   File Version 5.0" (case-insensitive), non-empty properties
// parity_status: partial
// local_kind: upstream-native
// divergence: FONTID/SIZE font-size table parsing unported (only the
//   header gate is probed; conversion does not build text objects)
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn altium_header_ok(reader: &CfbReader) -> bool {
    let Some(bytes) = reader.stream("FileHeader") else {
        return false;
    };
    if bytes.is_empty() {
        return false;
    }
    let mut pos = 0;
    let Some(props) = altium_read_properties(bytes, &mut pos) else {
        return false;
    };
    props.get("HEADER").is_some_and(|header| {
        header.eq_ignore_ascii_case(
            "Protel for Windows - Schematic Library Editor Binary File Version 5.0",
        )
    })
}

// upstream: ALTIUM_COMPOUND_FILE::DecodeIntLibStream() — first byte
//   0x02 zlib-deflates the rest, 0x00 stores the nested compound file
//   verbatim after the marker byte; anything else is rejected
// parity_status: partial
// local_kind: upstream-native
// divergence: none for the two defined markers
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn altium_decode_intlib_stream(data: &[u8]) -> Option<Vec<u8>> {
    use std::io::Read as _;
    match data.first().copied()? {
        0x02 => {
            let mut decoder = flate2::read::ZlibDecoder::new(&data[1..]);
            let mut out = Vec::new();
            decoder.read_to_end(&mut out).ok().map(|_| out)
        }
        0x00 => Some(data[1..].to_vec()),
        _ => None,
    }
}

// upstream: SCH_IO_ALTIUM/PCB_IO_ALTIUM_DESIGNER IntLib loading —
//   decode every stream directly under the named storage
//   (EnumDir "SchLib" / "PCBLib"); undecodable streams are skipped
fn altium_intlib_decoded_readers(path: &Path, storage: &str) -> Vec<CfbReader> {
    let Some(outer) = CfbReader::open(path) else {
        return Vec::new();
    };
    let mut readers = Vec::new();
    for entry in &outer.entries {
        if !entry.is_stream {
            continue;
        }
        let Some((dir, _leaf)) = entry.name.split_once('/') else {
            continue;
        };
        if !dir.eq_ignore_ascii_case(storage) || entry.name.matches('/').count() != 1 {
            continue;
        }
        if let Some(decoded) = altium_decode_intlib_stream(&entry.data) {
            if let Some(reader) = CfbReader::open_bytes(decoded) {
                readers.push(reader);
            }
        }
    }
    readers
}

// upstream: SCH_IO_ALTIUM::CanReadLibrary()/ensureLoadedLibrary()
//   enumerate probe for .SchLib compound files
// parity_status: partial
// local_kind: upstream-native
// divergence: none beyond the header gate itself
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(crate) fn altium_symbol_library_opens(path: &Path) -> bool {
    if path.to_string_lossy().to_lowercase().ends_with(".intlib") {
        return altium_intlib_decoded_readers(path, "SchLib")
            .iter()
            .any(altium_header_ok);
    }
    let Some(reader) = CfbReader::open(path) else {
        return false;
    };
    altium_header_ok(&reader)
}

// upstream: PCB_IO_ALTIUM_DESIGNER::loadAltiumLibrary() suffix dispatch
//   (.pcblib direct compound, .intlib nested PCBLib streams decoded,
//   anything else yields an empty library that still loads)
// parity_status: partial
// local_kind: upstream-native
// divergence: none beyond the nested-reader structural limits
fn altium_pcb_suffix_kind(path: &Path) -> Option<bool> {
    let lower = path.to_string_lossy().to_lowercase();
    if lower.ends_with(".pcblib") {
        Some(true)
    } else if lower.ends_with(".intlib") {
        Some(false)
    } else {
        None
    }
}

// upstream: ALTIUM_PCB_COMPOUND_FILE::cacheLibFootprintNames() —
//   depth-1 storages holding a Parameters stream; map key is the
//   storage (dir) name case-insensitively, value is its PATTERN
//   property (unicode form)
// parity_status: partial
// local_kind: upstream-native
// divergence: PATTERN values pass through lossy UTF-8 (upstream
//   converts the stored codepage); a malformed Parameters record
//   fails the whole map (upstream throws CFBException during
//   enumeration, settling LOAD_ERROR)
fn altium_pcb_pattern_map(
    reader: &CfbReader,
) -> Option<std::collections::BTreeMap<String, String>> {
    let mut map = std::collections::BTreeMap::new();
    for entry in &reader.entries {
        if !entry.is_stream {
            continue;
        }
        let Some((storage, stream)) = entry.name.rsplit_once('/') else {
            continue;
        };
        if storage.contains('/') || !stream.eq_ignore_ascii_case("Parameters") {
            continue;
        }
        let mut pos = 0;
        let props = altium_read_properties(&entry.data, &mut pos)?;
        let pattern = props.get("PATTERN").cloned().unwrap_or_default();
        map.insert(storage.to_lowercase(), pattern);
    }
    Some(map)
}

// upstream: PCB_IO_ALTIUM_DESIGNER::FootprintEnumerate() Data-stream
//   index walk (properties, u32 count truncated to the pattern map,
//   per-index subrecord dir-name strings resolved through the map,
//   full-consumption check unless truncated)
// parity_status: partial
// local_kind: upstream-native
// divergence: subrecord length past stream end fails the probe
//   (upstream pointer arithmetic makes this incidental)
fn altium_pcb_enumerate_ok(reader: &CfbReader) -> bool {
    let Some(pattern_map) = altium_pcb_pattern_map(reader) else {
        return false;
    };
    let Some(data) = reader.stream("Library/Data") else {
        return false;
    };
    let mut pos = 0usize;
    if altium_read_properties(data, &mut pos).is_none() {
        return false;
    }
    if data.len() - pos < 4 {
        return false;
    }
    let mut count = u32::from_le_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]) as usize;
    pos += 4;
    let truncated = count > pattern_map.len();
    if truncated {
        count = pattern_map.len();
    }
    for _ in 0..count {
        if data.len() - pos < 4 {
            return false;
        }
        let sub_len =
            u32::from_le_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]) as usize;
        pos += 4;
        let sub_end = pos + sub_len;
        if sub_end > data.len() || data.len() - pos < 1 {
            return false;
        }
        let name_len = data[pos] as usize;
        pos += 1;
        if data.len() - pos < name_len {
            return false;
        }
        let dir_name = String::from_utf8_lossy(&data[pos..pos + name_len]).into_owned();
        pos += name_len;
        if !pattern_map.contains_key(&dir_name.to_lowercase()) {
            return false;
        }
        if sub_end < pos {
            return false;
        }
        pos = sub_end;
    }
    truncated || pos == data.len()
}

// upstream: PCB_IO_ALTIUM_DESIGNER::FootprintEnumerate() via
//   FOOTPRINT_LIBRARY_ADAPTER::LoadOne — CFB open failures, missing
//   Library/Data streams and index/properties malformations throw
//   (LOAD_ERROR); non-.pcblib/.intlib paths load as empty libraries
// parity_status: partial
// local_kind: upstream-native
// divergence: .IntLib nested PCBLib streams decoded here; a stream
//   whose decoding fails is skipped upstream, matching the skip below
pub(crate) fn altium_footprint_library_opens(path: &Path) -> bool {
    match altium_pcb_suffix_kind(path) {
        None => true,
        Some(false) => {
            // upstream: loadAltiumLibrary decodes each PCBLib stream
            //   (failures skipped), then FootprintEnumerate throws if
            //   any decoded library fails its Data-stream walk
            CfbReader::open(path).is_some()
                && altium_intlib_decoded_readers(path, "PCBLib")
                    .iter()
                    .all(altium_pcb_enumerate_ok)
        }
        Some(true) => {
            let Some(reader) = CfbReader::open(path) else {
                return false;
            };
            altium_pcb_enumerate_ok(&reader)
        }
    }
}

// upstream: PCB_IO_ALTIUM_DESIGNER::FootprintLoad() template lookup —
//   FootprintExists (default PCB_IO impl) resolves through
//   FindLibFootprintDirName over the PATTERN-name cache; a miss throws
//   IO_ERROR upstream (ki2's caller reports MissingFootprint instead
//   of aborting the ERC job — recorded divergence)
// parity_status: partial
// local_kind: upstream-native
// divergence: see pattern-map/property notes above
pub(crate) fn altium_footprint_names(path: &Path) -> Vec<String> {
    match altium_pcb_suffix_kind(path) {
        Some(true) => {
            let Some(reader) = CfbReader::open(path) else {
                return Vec::new();
            };
            altium_pcb_pattern_map(&reader)
                .map(|map| map.into_values().collect())
                .unwrap_or_default()
        }
        Some(false) => altium_intlib_decoded_readers(path, "PCBLib")
            .iter()
            .flat_map(|reader| {
                altium_pcb_pattern_map(reader)
                    .map(|map| map.into_values().collect::<Vec<_>>())
                    .unwrap_or_default()
            })
            .collect(),
        None => Vec::new(),
    }
}

// upstream: SCH_IO_ALTIUM::ParseLibFile() + ASCH_PIN conversion
//   (altium_parser_sch.cpp) for the requested symbol: COMPONENT record
//   first, PIN records become KiCad pins (connection point = root +
//   length along orientation, Altium y-up flipped, fracs in 1e-4 mil
//   units via Altium2KiCadUnit). Graphics records are skipped.
// parity_status: partial
// local_kind: upstream-native
// divergence: graphics records (line/arc/polygon/text/...) unconverted;
//   PinFrac fractional corrections unported; PART/SEQ split of binary
//   pins unported; field setup is Reference-from-DESIGNATOR-record and
//   Value-from-symbol-name only
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn parse_altium_flattened_symbol_library_symbol(
    path: &Path,
    lib_nickname: &str,
    item_name: &str,
) -> Option<LibSymbol> {
    // upstream: SCH_IO_ALTIUM::LoadSymbol() searches every decoded
    //   .SchLib compound in an .IntLib container (cache spans all)
    if path.to_string_lossy().to_lowercase().ends_with(".intlib") {
        return altium_intlib_decoded_readers(path, "SchLib")
            .iter()
            .find_map(|reader| parse_altium_symbol_from_reader(reader, lib_nickname, item_name));
    }
    let reader = CfbReader::open(path)?;
    parse_altium_symbol_from_reader(&reader, lib_nickname, item_name)
}

fn parse_altium_symbol_from_reader(
    reader: &CfbReader,
    lib_nickname: &str,
    item_name: &str,
) -> Option<LibSymbol> {
    if !altium_header_ok(reader) {
        return None;
    }
    // Symbol folders are root-level storages named after the symbol,
    // each carrying a "Data" stream (upstream CASE_INSENSITIVE_MAP).
    let data_stream = reader.entries.iter().find(|entry| {
        entry.is_stream
            && entry
                .name
                .rsplit('/')
                .next()
                .is_some_and(|leaf| leaf.eq_ignore_ascii_case("Data"))
            && entry
                .name
                .rsplit('/')
                .nth(1)
                .is_some_and(|folder| folder.eq_ignore_ascii_case(item_name))
    })?;
    let bytes = &data_stream.data;
    let mut pos = 0usize;
    let first = altium_read_properties(bytes, &mut pos)?;
    if altium_prop_int(&first, "RECORD") != 1 {
        return None;
    }

    let mut symbol = LibSymbol::new(item_name.to_string());
    symbol.lib_id = format!("{lib_nickname}:{item_name}");
    for property in &mut symbol.properties {
        if property.kind == crate::model::PropertyKind::SymbolValue {
            property.value = item_name.to_string();
        }
    }

    let unit_mm = |val: i64, frac: i64| (val as f64) * 0.0254 + (frac as f64) * 0.00000254;
    let mut draw_items = Vec::new();
    while pos < bytes.len() {
        let Some(props) = altium_read_properties(bytes, &mut pos) else {
            return None;
        };
        if props.is_empty() {
            continue;
        }
        match altium_prop_int(&props, "RECORD") {
            2 => {
                let conglomerate = altium_prop_int(&props, "PINCONGLOMERATE");
                let orientation = conglomerate & 0x03;
                let hidden = conglomerate & 0x04 != 0;
                let root_x = unit_mm(
                    altium_prop_int(&props, "LOCATION.X"),
                    altium_prop_int(&props, "LOCATION.X_FRAC"),
                );
                let root_y = unit_mm(
                    altium_prop_int(&props, "LOCATION.Y"),
                    altium_prop_int(&props, "LOCATION.Y_FRAC"),
                );
                let pin_len = unit_mm(
                    altium_prop_int(&props, "PINLENGTH"),
                    altium_prop_int(&props, "PINLENGTH_FRAC"),
                );
                let (dx, dy) = match orientation {
                    0 => (pin_len, 0.0f64),
                    1 => (0.0, pin_len),
                    2 => (-pin_len, 0.0),
                    _ => (0.0, -pin_len),
                };
                // ki2 storage: x as-is, y flipped from Altium y-up coords
                // (parser flips KiCad file y on load; connection point is
                // root + length along orientation in Altium coords).
                let conn = [root_x + dx, -(root_y + dy)];
                let angle = match orientation {
                    0 => 180.0,
                    1 => 90.0,
                    2 => 0.0,
                    _ => 270.0,
                };
                let electrical_type = match altium_prop_int(&props, "ELECTRICAL") {
                    0 => "input",
                    1 => "bidirectional",
                    2 => "output",
                    3 => "open_collector",
                    4 => "passive",
                    5 => "tri_state",
                    6 => "open_emitter",
                    _ => "power_in",
                };
                draw_items.push(crate::model::LibDrawItem {
                    kind: "pin".to_string(),
                    is_private: false,
                    field_ordinal: None,
                    field_id: None,
                    unit_number: 1,
                    body_style: 1,
                    visible: !hidden,
                    show_name: false,
                    can_autoplace: false,
                    at: Some(conn),
                    angle: Some(angle),
                    points: Vec::new(),
                    end: None,
                    radius: None,
                    arc_center: None,
                    arc_start_angle: None,
                    arc_end_angle: None,
                    length: Some(pin_len),
                    text: None,
                    name: Some(altium_prop_str(&props, "NAME").to_string()),
                    number: Some(altium_prop_str(&props, "DESIGNATOR").to_string()),
                    name_effects: None,
                    number_effects: None,
                    electrical_type: Some(electrical_type.to_string()),
                    graphic_shape: Some("line".to_string()),
                    alternates: std::collections::BTreeMap::new(),
                    stroke: None,
                    fill: None,
                    effects: None,
                    margins: None,
                });
            }
            34 => {
                // DESIGNATOR record (record id 34 in ALTIUM_SCH_RECORD):
                // upstream ParseLibDesignator sets the reference field text.
                let text = altium_prop_str(&props, "TEXT");
                if !text.is_empty() {
                    for property in &mut symbol.properties {
                        if property.kind == crate::model::PropertyKind::SymbolReference {
                            property.value = text.to_string();
                        }
                    }
                }
            }
            _ => {}
        }
    }
    let kinds = if draw_items.is_empty() {
        Vec::new()
    } else {
        vec!["pin".to_string()]
    };
    symbol.units = vec![crate::model::LibSymbolUnit {
        name: format!("{item_name}_1_1"),
        unit_number: 1,
        body_style: 1,
        unit_name: None,
        draw_item_kinds: kinds,
        draw_items,
    }];
    Some(symbol)
}

// upstream: SCH_IO_KICAD_LEGACY_LIB_CACHE::LoadPart() / loadAliases() / loadField() /
//   .json document whose docType (top-level or head) is SCHEMATIC_SHEET
//   (1), SYMBOL (2) or SCHEMATIC_LIST (5)
// parity_status: partial
// local_kind: upstream-native
// divergence: JSON parse failures via serde_json instead of
//   nlohmann's lenient discarded-on-error parse; zip entry methods
//   beyond stored/deflate are skipped (see zip_entries)
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn easyeda_doc_type_of(value: &serde_json::Value) -> Option<i64> {
    value
        .get("docType")
        .and_then(|v| v.as_i64())
        .or_else(|| value.get("head").and_then(|h| h.get("docType")).and_then(|v| v.as_i64()))
}

fn easyeda_document_type(raw: &str) -> Option<i64> {
    let value: serde_json::Value = serde_json::from_str(raw).ok()?;
    matches!(easyeda_doc_type_of(&value), Some(1 | 2 | 5)).then_some(easyeda_doc_type_of(&value)?)
}

// upstream: SCH_IO_EASYEDA::FindSchFileInStream() — name-suffix dispatch
//   (.json parse / .zip entry recursion), first docType 1/2/5 document
fn easyeda_find_sch_document_in(
    name_lower: &str,
    bytes: &[u8],
    depth: usize,
) -> Option<String> {
    if depth > 8 {
        return None;
    }
    if name_lower.ends_with(".json") {
        let raw = std::str::from_utf8(bytes).ok()?;
        easyeda_document_type(raw)?;
        return Some(raw.to_string());
    }
    if name_lower.ends_with(".zip") {
        for entry in zip_entries(bytes) {
            if let Some(found) =
                easyeda_find_sch_document_in(&entry.name.to_lowercase(), &entry.data, depth + 1)
            {
                return Some(found);
            }
        }
    }
    None
}

// upstream: SCH_IO_EASYEDA::CanReadLibrary() enumerate probe
// parity_status: partial
// local_kind: upstream-native
// divergence: see easyeda_document_type
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(crate) fn easyeda_symbol_library_opens(path: &Path) -> bool {
    let Ok(bytes) = std::fs::read(path) else {
        return false;
    };
    easyeda_find_sch_document_in(&path.to_string_lossy().to_lowercase(), &bytes, 0).is_some()
}

// upstream: PCB_IO_EASYEDA::FindBoardInStream() + FootprintEnumerate()
//   LIB-shape package naming
// parity_status: partial
// local_kind: upstream-native
// divergence: zip entry methods beyond stored/deflate are skipped
//   (see zip_entries); DOCUMENT deserialization checks only docType
//   plus the PCB_COMPONENT "layers" requirement (from_json j.at
//   throws); FootprintLoad conversion errors for matched names are
//   not probed
fn easyeda_std_footprint_document(raw: &str) -> Option<serde_json::Value> {
    let value: serde_json::Value = serde_json::from_str(raw).ok()?;
    easyeda_std_board_value_ok(&value).then_some(value)
}

fn easyeda_std_board_value_ok(value: &serde_json::Value) -> bool {
    let Some(doc_type) = easyeda_doc_type_of(value) else {
        return false;
    };
    matches!(doc_type, 3 | 4 | 14)
        && (doc_type != 4
            || value
                .get("layers")
                .is_some_and(|layers| layers.is_array()))
}

// upstream: PCB_IO_EASYEDA::FindBoardInStream() — name-suffix dispatch
//   (.json parse / .zip entry recursion), first PCB-ish document
fn easyeda_std_find_board_in(
    name_lower: &str,
    bytes: &[u8],
    depth: usize,
) -> Option<serde_json::Value> {
    if depth > 8 {
        return None;
    }
    if name_lower.ends_with(".json") {
        let raw = std::str::from_utf8(bytes).ok()?;
        return easyeda_std_footprint_document(raw);
    }
    if name_lower.ends_with(".zip") {
        for entry in zip_entries(bytes) {
            if let Some(found) =
                easyeda_std_find_board_in(&entry.name.to_lowercase(), &entry.data, depth + 1)
            {
                return Some(found);
            }
        }
    }
    None
}

fn easyeda_std_find_board(path: &Path) -> Option<serde_json::Value> {
    let bytes = std::fs::read(path).ok()?;
    easyeda_std_find_board_in(&path.to_string_lossy().to_lowercase(), &bytes, 0)
}

pub(crate) fn easyeda_std_footprint_library_opens(path: &Path) -> bool {
    easyeda_std_find_board(path).is_some()
}

pub(crate) fn easyeda_std_footprint_names(path: &Path) -> Vec<String> {
    let Some(value) = easyeda_std_find_board(path) else {
        return Vec::new();
    };
    let doc_type = value
        .get("docType")
        .and_then(|v| v.as_i64())
        .or_else(|| value.get("head").and_then(|h| h.get("docType")).and_then(|v| v.as_i64()))
        .unwrap_or(0);
    let mut names = Vec::new();
    if doc_type == 4 {
        // upstream: DOCUMENT_PCB c_para (top level) else head c_para;
        //   uuid is never populated by from_json, hence the
        //   "Unknown_Unknown" fallback
        let c_para = value.get("c_para").or_else(|| {
            value.get("head").and_then(|h| h.get("c_para"))
        });
        let package = c_para
            .and_then(|c| c.get("package"))
            .and_then(|v| v.as_str());
        names.push(
            package
                .map(str::to_string)
                .unwrap_or_else(|| "Unknown_Unknown".to_string()),
        );
        return names;
    }
    let Some(shapes) = value.get("shape").and_then(|s| s.as_array()) else {
        return names;
    };
    for shape in shapes {
        let Some(shape) = shape.as_str() else {
            continue;
        };
        let first_line = shape.replace("#@$", "\n");
        let first_line = first_line.lines().next().unwrap_or_default();
        let root: Vec<&str> = first_line.split('~').collect();
        if root.first() != Some(&"LIB") || root.len() < 4 {
            continue;
        }
        let mut package_name = format!("Unknown_{}_{}", root[1], root[2]);
        let parts: Vec<&str> = root[3].split('`').collect();
        let mut i = 1;
        while i < parts.len() {
            if parts[i - 1] == "package" {
                package_name = parts[i].to_string();
            }
            i += 2;
        }
        names.push(package_name);
    }
    names
}

// upstream: EASYEDAPRO::ReadProjectOrDeviceFile() — first zip entry
//   named project.json/device.json/footprint.json/symbol.json, parsed
//   as JSON (missing/invalid -> IO_ERROR)
// parity_status: partial
// local_kind: upstream-native
// divergence: zip entry methods beyond stored/deflate are skipped
//   (see zip_entries); a matched entry with malformed JSON fails the
//   probe here (upstream throws IO_ERROR into LoadOne the same way)
fn easyedapro_project_json(bytes: &[u8]) -> Option<serde_json::Value> {
    for entry in zip_entries(bytes) {
        if matches!(
            entry.name.as_str(),
            "project.json" | "device.json" | "footprint.json" | "symbol.json"
        ) {
            return serde_json::from_slice(&entry.data).ok();
        }
    }
    None
}

fn easyedapro_map_titles(
    project: &serde_json::Value,
    key: &str,
) -> Option<Vec<String>> {
    let entries = project.get(key)?.as_object()?;
    let mut titles = Vec::new();
    for data in entries.values() {
        let title = data
            .get("display_title")
            .and_then(|v| v.as_str())
            .or_else(|| data.get("title").and_then(|v| v.as_str()))?;
        titles.push(title.to_string());
    }
    Some(titles)
}

fn easyedapro_footprint_titles(
    project: &serde_json::Value,
) -> Option<Vec<String>> {
    easyedapro_map_titles(project, "footprints")
}

// upstream: PCB_IO_EASYEDAPRO::FootprintLoad() .elibz/.epro/.zip branch
//   — title match selects the footprint uuid, then a zip entry whose
//   base name (after last slash, before first dot) equals the uuid and
//   whose name ends ".efoo" must parse; no entry -> nullptr (exists
//   false), no title match -> THROW (ki2 reports MissingFootprint)
fn easyedapro_project_footprint_exists(path: &Path, footprint: &str) -> bool {
    let Ok(bytes) = std::fs::read(path) else {
        return false;
    };
    let Some(project) = easyedapro_project_json(&bytes) else {
        return false;
    };
    let Some(footprints) = project.get("footprints").and_then(|v| v.as_object()) else {
        return false;
    };
    let Some(uuid) = footprints.iter().find_map(|(uuid, data)| {
        let title = data
            .get("display_title")
            .and_then(|v| v.as_str())
            .or_else(|| data.get("title").and_then(|v| v.as_str()));
        (title == Some(footprint)).then(|| uuid.clone())
    }) else {
        return false;
    };
    zip_entries(&bytes).iter().any(|entry| {
        entry.name.ends_with(".efoo")
            && entry
                .name
                .rsplit('/').next().unwrap_or(&entry.name)
                .rsplit('\\').next().unwrap_or(&entry.name)
                .split('.').next()
                .is_some_and(|base| base == uuid)
    })
}

// upstream: PCB_IO_EASYEDAPRO::FootprintEnumerate()/FootprintLoad()
//   .efoo branch — ATTR JSON lines with [7]=="Footprint" name the
//   footprint at [8]; load returns nullptr on the first mismatching
//   Footprint ATTR and otherwise succeeds even with no such line.
//   .elibz/.epro/.zip branch reads the project footprints map titles.
// parity_status: partial
// local_kind: upstream-native
// divergence: malformed ATTR lines fail the probe here (upstream
//   throws uncaught); zip methods beyond stored/deflate skipped;
//   project footprint conversion (title match -> .efoo parse) is
//   structural only
fn easyeda_pro_efoo_attrs(raw: &str) -> Option<Vec<serde_json::Value>> {
    let mut attrs = Vec::new();
    for line in raw.lines() {
        if !line.contains("ATTR") {
            continue;
        }
        let value: serde_json::Value = serde_json::from_str(line).ok()?;
        let Some(items) = value.as_array() else {
            return None;
        };
        if items.len() <= 8 {
            return None;
        }
        attrs.push(value);
    }
    Some(attrs)
}

pub(crate) fn easyeda_pro_footprint_library_opens(path: &Path) -> bool {
    let ext = path.extension().map(|e| e.to_string_lossy().into_owned());
    match ext.as_deref() {
        Some("efoo") => {
            let Ok(raw) = std::fs::read_to_string(path) else {
                return true;
            };
            easyeda_pro_efoo_attrs(&raw).is_some()
        }
        Some("elibz" | "epro" | "zip") => {
            let Ok(bytes) = std::fs::read(path) else {
                return false;
            };
            easyedapro_project_json(&bytes)
                .and_then(|project| easyedapro_footprint_titles(&project))
                .is_some()
        }
        _ => true,
    }
}

#[allow(dead_code)]
pub(crate) fn easyeda_pro_footprint_names(path: &Path) -> Vec<String> {
    let ext = path.extension().map(|e| e.to_string_lossy().into_owned());
    match ext.as_deref() {
        Some("efoo") => {
            let Ok(raw) = std::fs::read_to_string(path) else {
                return Vec::new();
            };
            let Some(attrs) = easyeda_pro_efoo_attrs(&raw) else {
                return Vec::new();
            };
            attrs
                .iter()
                .filter(|attr| {
                    attr.get(0).and_then(|v| v.as_str()) == Some("ATTR")
                        && attr.get(7).and_then(|v| v.as_str()) == Some("Footprint")
                })
                .filter_map(|attr| attr.get(8).and_then(|v| v.as_str()).map(str::to_string))
                .collect()
        }
        Some("elibz" | "epro" | "zip") => {
            let Ok(bytes) = std::fs::read(path) else {
                return Vec::new();
            };
            easyedapro_project_json(&bytes)
                .and_then(|project| easyedapro_footprint_titles(&project))
                .unwrap_or_default()
        }
        _ => Vec::new(),
    }
}

// upstream: PCB_IO_CADSTAR_ARCHIVE::checkBoardHeader() +
//   CADSTAR_PCB_ARCHIVE_LOADER::LoadLibrary() component definitions
//   (LIBRARY section SYMDEF names -> footprint templates)
// parity_status: partial
// local_kind: upstream-native
// divergence: structural scan only — full archive parse (stackup,
//   figures/pads conversion, documentation-symbol layer skip) is not
//   modeled; ki2-kicad-cli header-only archives crash upstream in
//   loadBoardStackup where ki2 reports LOAD_ERROR
fn cadstar_footprint_names(path: &Path) -> Option<Vec<String>> {
    let raw = std::fs::read_to_string(path).ok()?;
    let first_line = raw
        .lines()
        .map(|line| line.trim_start())
        .find(|line| !line.is_empty())?;
    if !first_line.starts_with("(CADSTARPCB") {
        return None;
    }
    #[derive(Debug, PartialEq)]
    enum Tok {
        Left,
        Right,
        Atom(String),
        Str(String),
    }
    let mut toks: Vec<Tok> = Vec::new();
    let mut chars = raw.chars().peekable();
    let mut depth: i32 = 0;
    while let Some(ch) = chars.next() {
        match ch {
            '(' => {
                depth += 1;
                toks.push(Tok::Left);
            }
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
                toks.push(Tok::Right);
            }
            '"' => {
                let mut text = String::new();
                let mut closed = false;
                while let Some(next) = chars.next() {
                    match next {
                        '"' => {
                            closed = true;
                            break;
                        }
                        '\\' => match chars.next() {
                            Some(escaped) => text.push(escaped),
                            None => return None,
                        },
                        other => text.push(other),
                    }
                }
                if !closed {
                    return None;
                }
                toks.push(Tok::Str(text));
            }
            c if c.is_whitespace() => {}
            _ => {
                let mut atom = ch.to_string();
                while let Some(&next) = chars.peek() {
                    if next.is_whitespace() || next == '(' || next == ')' || next == '"' {
                        break;
                    }
                    atom.push(chars.next().expect("peeked char"));
                }
                toks.push(Tok::Atom(atom));
            }
        }
    }
    if depth != 0 {
        return None;
    }
    let mut in_library = false;
    let mut names = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        if toks[i] == Tok::Left {
            if let Some(Tok::Atom(head)) = toks.get(i + 1) {
                if head == "LIBRARY" {
                    in_library = true;
                } else if in_library && head == "SYMDEF" {
                    if let (Some(Tok::Atom(_)), Some(Tok::Str(name))) =
                        (toks.get(i + 2), toks.get(i + 3))
                    {
                        names.push(name.clone());
                    }
                }
            }
        }
        i += 1;
    }
    if !in_library {
        return None;
    }
    Some(names)
}

// upstream: PCB_IO_CADSTAR_ARCHIVE::FootprintEnumerate() via
//   ensureLoadedLibrary() (LoadLibrary throws on malformed archives)
// parity_status: partial
// local_kind: upstream-native
// divergence: see cadstar_footprint_names
pub(crate) fn cadstar_footprint_library_opens(path: &Path) -> bool {
    cadstar_footprint_names(path).is_some()
}

// upstream: PCB_IO_CADSTAR_ARCHIVE::FootprintExists() — template map
//   lookup by lib item name (clean false on miss)
// parity_status: partial
// local_kind: upstream-native
// divergence: see cadstar_footprint_names
pub(crate) fn cadstar_footprint_names_list(path: &Path) -> Vec<String> {
    cadstar_footprint_names(path).unwrap_or_default()
}

pub(crate) fn easyeda_pro_footprint_exists(path: &Path, footprint: &str) -> bool {
    let ext = path.extension().map(|e| e.to_string_lossy().into_owned());
    if matches!(ext.as_deref(), Some("elibz" | "epro" | "zip")) {
        // upstream FootprintLoad throws on a title miss (ERC job
        // aborts); ki2 reports MissingFootprint instead
        return easyedapro_project_footprint_exists(path, footprint);
    }
    if ext.as_deref() != Some("efoo") {
        return false;
    }
    let raw = std::fs::read_to_string(path).unwrap_or_default();
    let Some(attrs) = easyeda_pro_efoo_attrs(&raw) else {
        return false;
    };
    for attr in &attrs {
        if attr.get(0).and_then(|v| v.as_str()) == Some("ATTR")
            && attr.get(7).and_then(|v| v.as_str()) == Some("Footprint")
            && attr.get(8).and_then(|v| v.as_str()) != Some(footprint)
        {
            return false;
        }
    }
    true
}

// upstream: SCH_IO_EASYEDAPRO::EnumerateSymbolLib() .esym branch —
//   lines containing "ATTR" parse as JSON; ["ATTR", .., "Symbol", name]
//   at [3]/[4] enumerates name; parse/.at failures throw (LOAD_ERROR)
// parity_status: partial
// local_kind: upstream-native
// divergence: malformed lines fail the probe (upstream throws)
fn easyeda_pro_esym_symbol_names(raw: &str) -> Option<Vec<String>> {
    let mut names = Vec::new();
    for line in raw.lines() {
        if !line.contains("ATTR") {
            continue;
        }
        let value: serde_json::Value = serde_json::from_str(line).ok()?;
        let items = value.as_array()?;
        let head = items.first()?;
        if head.as_str() != Some("ATTR") {
            continue;
        }
        let key = items.get(3)?;
        if key.as_str() != Some("Symbol") {
            continue;
        }
        names.push(items.get(4)?.as_str()?.to_string());
    }
    Some(names)
}

// upstream: SCH_IO_EASYEDAPRO::EnumerateSymbolLib() — .esym ATTR scan;
//   .elibz/.epro/.zip project "symbols" map (display_title else title);
//   other extensions enumerate empty (loaded)
// parity_status: partial
// local_kind: upstream-native
// divergence: zip methods beyond stored/deflate skipped (zip_entries)
pub(crate) fn easyeda_pro_symbol_library_opens(path: &Path) -> bool {
    let ext = path.extension().map(|e| e.to_string_lossy().into_owned());
    match ext.as_deref() {
        Some("esym") => {
            let Ok(raw) = std::fs::read_to_string(path) else {
                return true;
            };
            easyeda_pro_esym_symbol_names(&raw).is_some()
        }
        Some("elibz" | "epro" | "zip") => {
            let Ok(bytes) = std::fs::read(path) else {
                return false;
            };
            easyedapro_project_json(&bytes)
                .and_then(|project| easyedapro_map_titles(&project, "symbols"))
                .is_some()
        }
        _ => true,
    }
}

#[allow(dead_code)]
pub(crate) fn easyeda_pro_symbol_names(path: &Path) -> Vec<String> {
    let ext = path.extension().map(|e| e.to_string_lossy().into_owned());
    match ext.as_deref() {
        Some("esym") => {
            let Ok(raw) = std::fs::read_to_string(path) else {
                return Vec::new();
            };
            easyeda_pro_esym_symbol_names(&raw).unwrap_or_default()
        }
        Some("elibz" | "epro" | "zip") => {
            let Ok(bytes) = std::fs::read(path) else {
                return Vec::new();
            };
            easyedapro_project_json(&bytes)
                .and_then(|project| easyedapro_map_titles(&project, "symbols"))
                .unwrap_or_default()
        }
        _ => Vec::new(),
    }
}

fn easyeda_pro_json_id(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(text) => Some(text.clone()),
        serde_json::Value::Number(number) => Some(number.to_string()),
        serde_json::Value::Bool(flag) => Some(flag.to_string()),
        _ => None,
    }
}

// upstream: EASYEDAPRO::from_json(SCH_ATTR) — [1] id, [2] parentId,
//   [3] key, [4] value (string only, else empty), [6] valVisible
//   (number/bool); short arrays throw at .at() upstream
struct EasyedaProAttr {
    parent_id: String,
    key: String,
    value: String,
}

fn easyeda_pro_attr(value: &serde_json::Value) -> Option<EasyedaProAttr> {
    let items = value.as_array()?;
    if items.len() < 11 {
        return None;
    }
    Some(EasyedaProAttr {
        parent_id: easyeda_pro_json_id(&items[2])?,
        key: easyeda_pro_json_id(&items[3])?,
        value: items[4].as_str().unwrap_or_default().to_string(),
    })
}

// upstream: SCH_IO_EASYEDAPRO::LoadSymbol() zip branch +
//   SCH_EASYEDAPRO_PARSER::ParseSymbol() — title match selects the
//   symbol uuid, device attributes keyed by Symbol==uuid, the zip
//   entry ending ".esym" with base name == uuid is parsed (PART units,
//   PIN lines parented by id with ATTR Pin Name/Number/Type, HEAD
//   symbolType 18/19 power ports, Designator reference prefix);
//   a title/uuid/entry miss returns nullptr
// parity_status: partial
// local_kind: upstream-native
// divergence: graphics records (RECT/CIRCLE/ARC/TEXT/...) unconverted
//   (pins/fields only, like the Altium loader); line/font styles and
//   pin name/number text sizes unmodeled; malformed graphics lines
//   that upstream throws on do not fail the load here; an .esym with
//   a trailing newline throws out of upstream LoadSymbol (the ERC
//   job aborts) and collapses to not-found here; description and
//   keywords keep ki2's None for upstream's empty string
fn parse_easyeda_pro_flattened_symbol_library_symbol(
    path: &Path,
    lib_nickname: &str,
    item_name: &str,
) -> Option<LibSymbol> {
    let bytes = std::fs::read(path).ok()?;
    let project = easyedapro_project_json(&bytes)?;
    let symbols = project.get("symbols")?.as_object()?;
    // upstream find_if over std::map<uuid, PRJ_SYMBOL> on title, where
    //   PRJ_SYMBOL::from_json resolves title = display_title else title
    let mut symbol_uuid: Option<String> = None;
    for (uuid, data) in symbols {
        let title = data
            .get("display_title")
            .or_else(|| data.get("title"))
            .and_then(|v| v.as_str());
        if title == Some(item_name) {
            symbol_uuid = Some(uuid.clone());
            break;
        }
    }
    let symbol_uuid = symbol_uuid?;

    // upstream device loop: last matching device wins unless its
    // Footprint attribute resolves into the footprints map (break)
    let footprints = project.get("footprints").and_then(|v| v.as_object());
    let mut description = String::new();
    let mut device_attributes: std::collections::BTreeMap<String, String> =
        std::collections::BTreeMap::new();
    let mut fp_title = String::new();
    if let Some(devices) = project.get("devices").and_then(|v| v.as_object()) {
        for device in devices.values() {
            let attrs = device.get("attributes").and_then(|v| v.as_object());
            let attr_str = |name: &str| -> Option<String> {
                attrs
                    .and_then(|attrs| attrs.get(name))
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
            };
            if attr_str("Symbol").as_deref() != Some(symbol_uuid.as_str()) {
                continue;
            }
            description = device
                .get("desc")
                .or_else(|| device.get("description"))
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            device_attributes.clear();
            if let Some(attrs) = attrs {
                for (key, value) in attrs {
                    if let Some(text) = value.as_str() {
                        device_attributes.insert(key.clone(), text.to_string());
                    } else if let Some(number) = value.as_f64() {
                        // upstream AnyMapToStringMap uses FromCDouble;
                        // integral formatting follows %g for typical ids
                        device_attributes.insert(
                            key.clone(),
                            if number == number.trunc() && number.abs() < 1e15 {
                                format!("{}", number as i64)
                            } else {
                                format!("{number}")
                            },
                        );
                    }
                }
            }
            if let Some(fp_uuid) = attr_str("Footprint") {
                if let Some(title) = footprints
                    .and_then(|fps| fps.get(&fp_uuid))
                    .and_then(|fp| {
                        fp.get("display_title")
                            .or_else(|| fp.get("title"))
                            .and_then(|v| v.as_str())
                    })
                {
                    fp_title = title.to_string();
                    break;
                }
            }
        }
    }

    // upstream IterateZipFiles callback: .esym entry whose base name
    // (after last slash/backslash, before first dot) equals the uuid;
    // every line must parse as JSON (upstream throws into LoadSymbol)
    let mut esym_raw: Option<String> = None;
    for entry in zip_entries(&bytes) {
        if !entry.name.ends_with(".esym") {
            continue;
        }
        let base = entry
            .name
            .rsplit('/')
            .next()
            .unwrap_or(&entry.name)
            .rsplit('\\')
            .next()
            .unwrap_or(&entry.name)
            .split('.')
            .next()
            .unwrap_or_default();
        if base == symbol_uuid {
            esym_raw = Some(String::from_utf8_lossy(&entry.data).into_owned());
            break;
        }
    }
    let esym_raw = esym_raw?;
    // upstream reads with wxTextInputStream::ReadLine in an unguarded
    //   loop: an empty line (including the one after a trailing
    //   newline, which real .esym files lack) fails json::parse and
    //   throws out of LoadSymbol; ki2 collapses that to no symbol
    let mut lines: Vec<serde_json::Value> = Vec::new();
    for line in esym_raw.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        lines.push(serde_json::from_str(line).ok()?);
    }

    // upstream ParseSymbol pass 1: PART ids -> (++totalUnits) in order
    let mut part_units: std::collections::BTreeMap<String, i32> =
        std::collections::BTreeMap::new();
    let mut total_units: i32 = 0;
    let mut symbol_type: i64 = 2;
    for line in &lines {
        let items = line.as_array()?;
        let kind = items.first()?.as_str()?;
        match kind {
            "PART" => {
                total_units += 1;
                part_units.insert(easyeda_pro_json_id(items.get(1)?)?, total_units);
            }
            "HEAD" => {
                if let Some(config) = items.get(1).and_then(|v| v.as_object()) {
                    symbol_type = config
                        .get("symbolType")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(2);
                }
            }
            _ => {}
        }
    }
    let is_power_port = symbol_type == 18;
    let is_global_power = is_power_port || symbol_type == 19;

    // upstream pass 2 collections: unit attrs (parentId empty, first
    // per key via emplace) and pin-parented lines per (unit, pin id)
    let mut unit_attrs: std::collections::BTreeMap<String, String> =
        std::collections::BTreeMap::new();
    let mut parented: std::collections::BTreeMap<
        (i32, String),
        Vec<serde_json::Value>,
    > = std::collections::BTreeMap::new();
    let mut current_unit: i32 = 1;
    for line in &lines {
        let items = line.as_array()?;
        let kind = items.first()?.as_str()?;
        match kind {
            "PART" => {
                current_unit = *part_units.get(&easyeda_pro_json_id(items.get(1)?)?)?;
            }
            "PIN" => {
                let pin_id = easyeda_pro_json_id(items.get(1)?)?;
                parented
                    .entry((current_unit, pin_id))
                    .or_default()
                    .push(line.clone());
            }
            "ATTR" => {
                let attr = easyeda_pro_attr(line)?;
                if attr.parent_id.is_empty() {
                    unit_attrs.entry(attr.key).or_insert(attr.value);
                } else {
                    parented
                        .entry((current_unit, attr.parent_id))
                        .or_default()
                        .push(line.clone());
                }
            }
            _ => {}
        }
    }

    let mut symbol = LibSymbol::new(item_name.to_string());
    symbol.lib_id = format!("{lib_nickname}:{item_name}");
    symbol.name = item_name.to_string();
    for property in &mut symbol.properties {
        if property.kind == crate::model::PropertyKind::SymbolValue {
            property.value = item_name.to_string();
        }
    }

    if is_global_power {
        symbol.power = true;
        symbol.show_pin_names = false;
        symbol.show_pin_numbers = false;
        for property in &mut symbol.properties {
            match property.kind {
                crate::model::PropertyKind::SymbolReference => {
                    property.value = "#PWR".to_string();
                    property.visible = false;
                }
                crate::model::PropertyKind::SymbolValue => {
                    if let Some(net) = unit_attrs.get("Global Net Name") {
                        property.value = net.clone();
                    }
                    property.visible = true;
                }
                _ => {}
            }
        }
        // upstream ParseSymbol sets a "Power symbol creates a global
        //   label..." description here, but the LoadSymbol callback then
        //   unconditionally overwrites it with the device description
    } else {
        if let Some(designator) = unit_attrs.get("Designator") {
            if !designator.is_empty() {
                let prefix = designator.strip_suffix('?').unwrap_or(designator);
                for property in &mut symbol.properties {
                    if property.kind == crate::model::PropertyKind::SymbolReference {
                        property.value = prefix.to_string();
                    }
                }
            }
        }
        // upstream: device attributes whitelist onto fields (existing
        // Reference-adjacent mandatory fields found case-insensitively;
        // Value/Datasheet land on the mandatory fields, rest are new
        // hidden USER fields)
        for attr_name in [
            "Value",
            "Datasheet",
            "Manufacturer Part",
            "Manufacturer",
            "BOM_Manufacturer Part",
            "BOM_Manufacturer",
            "Supplier Part",
            "Supplier",
            "BOM_Supplier Part",
            "BOM_Supplier",
            "LCSC Part Name",
        ] {
            let Some(value) = device_attributes.get(attr_name).filter(|v| !v.is_empty())
            else {
                continue;
            };
            let value = value.replace('\u{2103}', "°C");
            let existing = symbol.properties.iter_mut().find(|property| {
                property.key.eq_ignore_ascii_case(attr_name)
                    || matches!(
                        (attr_name, property.kind),
                        (
                            "Value",
                            crate::model::PropertyKind::SymbolValue
                        ) | (
                            "Datasheet",
                            crate::model::PropertyKind::SymbolDatasheet
                        )
                    )
            });
            match existing {
                Some(property) => {
                    property.value = value;
                    property.visible = false;
                }
                None => {
                    let mut property = crate::model::Property::new_named(
                        crate::model::PropertyKind::User,
                        attr_name,
                        value,
                        false,
                    );
                    property.visible = false;
                    property.at = Some([0.0, 0.0]);
                    symbol.properties.push(property);
                }
            }
        }
    }

    // upstream pin build over (unit, pin id) std::map iteration order
    let scale = |v: f64| v * 0.254;
    let mut units: std::collections::BTreeMap<i32, Vec<crate::model::LibDrawItem>> =
        std::collections::BTreeMap::new();
    for ((unit, _pin_id), group_lines) in &parented {
        let mut pin_line: Option<&serde_json::Value> = None;
        let mut pin_attrs: std::collections::BTreeMap<String, String> =
            std::collections::BTreeMap::new();
        for group_line in group_lines {
            let items = group_line.as_array()?;
            match items.first()?.as_str()? {
                "ATTR" => {
                    let attr = easyeda_pro_attr(group_line)?;
                    pin_attrs.entry(attr.key).or_insert(attr.value);
                }
                "PIN" => pin_line = Some(group_line),
                _ => {}
            }
        }
        let Some(pin_line) = pin_line else {
            continue;
        };
        let pin_items = pin_line.as_array()?;
        if pin_items.len() < 10 {
            return None;
        }
        let number_at = |index: usize| -> f64 {
            pin_items.get(index).and_then(|v| v.as_f64()).unwrap_or(0.0)
        };
        let position = [scale(number_at(4)), -scale(number_at(5))];
        let length = scale(number_at(6));
        let rotation = number_at(7);
        // upstream: 0 RIGHT, 90 UP, 180 LEFT, 270 DOWN (default RIGHT);
        //   .kicad_sym angles: RIGHT 0, DOWN 90, LEFT 180, UP 270
        let angle = if rotation == 90.0 {
            270.0
        } else if rotation == 180.0 {
            180.0
        } else if rotation == 270.0 {
            90.0
        } else {
            0.0
        };
        let (name, mut electrical_type) = if is_power_port {
            // upstream sets the pin name from the still-empty symbol name
            (String::new(), "power_in")
        } else {
            let name = pin_attrs
                .get("Pin Name")
                .or_else(|| pin_attrs.get("NAME"))
                .cloned()
                .unwrap_or_default();
            let electrical_type = match pin_attrs
                .get("Pin Type")
                .map(|v| v.as_str())
            {
                Some("IN") => "input",
                Some("OUT") => "output",
                Some("BI") => "bidirectional",
                _ => "unspecified",
            };
            (name, electrical_type)
        };
        if pin_attrs.contains_key("NO_CONNECT") {
            electrical_type = "no_connect";
        }
        let number = pin_attrs
            .get("Pin Number")
            .or_else(|| pin_attrs.get("NUMBER"))
            .cloned()
            .unwrap_or_default();
        units.entry(*unit).or_default().push(crate::model::LibDrawItem {
            kind: "pin".to_string(),
            is_private: false,
            field_ordinal: None,
            field_id: None,
            unit_number: *unit,
            body_style: 1,
            visible: true,
            show_name: false,
            can_autoplace: false,
            at: Some(position),
            angle: Some(angle),
            points: Vec::new(),
            end: None,
            radius: None,
            arc_center: None,
            arc_start_angle: None,
            arc_end_angle: None,
            length: Some(length),
            text: None,
            name: Some(name),
            number: Some(number),
            name_effects: None,
            number_effects: None,
            electrical_type: Some(electrical_type.to_string()),
            graphic_shape: Some("line".to_string()),
            alternates: std::collections::BTreeMap::new(),
            stroke: None,
            fill: None,
            effects: None,
            margins: None,
        });
    }

    let unit_count = total_units.max(1);
    let mut lib_units = Vec::new();
    for unit_number in 1..=unit_count.max(*units.keys().max().unwrap_or(&1)) {
        let draw_items = units.remove(&unit_number).unwrap_or_default();
        let kinds: Vec<String> = {
            let mut kinds = Vec::new();
            for item in &draw_items {
                if !kinds.contains(&item.kind) {
                    kinds.push(item.kind.clone());
                }
            }
            kinds
        };
        lib_units.push(crate::model::LibSymbolUnit {
            name: format!("{item_name}_{unit_number}_1"),
            unit_number,
            body_style: 1,
            unit_name: None,
            draw_item_kinds: kinds,
            draw_items,
        });
    }
    symbol.units = lib_units;

    // upstream LoadSymbol tail: footprint field from
    //   FixIllegalChars(file stem of the library path), description
    //   from the matched device; keywords always end empty
    //   (custom_tags is object-or-null after from_json, so
    //   is_string() never holds) — ki2 keeps None there
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let fixed_stem: String = stem
        .chars()
        .map(|c| {
            if c < ' ' || c == '\\' || c == ':' {
                '_'
            } else {
                c
            }
        })
        .collect();
    let footprint_text = format!("{fixed_stem}:{fp_title}");
    for property in &mut symbol.properties {
        if property.kind == crate::model::PropertyKind::SymbolFootprint {
            property.value = footprint_text.clone();
        }
    }
    let description = description.replace('\u{2103}', "°C");
    if !description.is_empty() {
        symbol.description = Some(description);
    }
    Some(symbol)
}

fn easyeda_number(value: Option<&serde_json::Value>) -> f64 {
    value.and_then(|v| v.as_f64()).unwrap_or(0.0)
}

fn easyeda_string_map(value: Option<&serde_json::Value>) -> std::collections::BTreeMap<String, String> {
    let mut map = std::collections::BTreeMap::new();
    if let Some(obj) = value.and_then(|v| v.as_object()) {
        for (key, val) in obj {
            if let Some(s) = val.as_str() {
                map.insert(key.clone(), s.to_string());
            }
        }
    }
    map
}

// upstream: SCH_IO_EASYEDA::loadSymbol() wrapper + ParseSymbol() —
//   SYMBOL docs convert their single symbol; SCHEMATIC docs contribute
//   embedded LIB shapes (spiceSymbolName with serial dedup). Pin shapes
//   ("P") convert with upstream ConvertElecType codes, path-regex
//   rotation derivation, and RelPosSym origin-relative positions
//   (EasyEDA units are 10 mil). Graphics shapes are not converted.
// parity_status: partial
// local_kind: upstream-native
// divergence: graphics shapes (PL/PG/PT/R/E/A/C/T/B/image) are skipped
//   (upstream converts them to draw items; ERC mismatch comparison
//   against embedded copies will differ); pin dot/clock decorations
//   (segments 5/6) unported; malformed pin segments are skipped
//   instead of throwing IO_ERROR
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn parse_easyeda_flattened_symbol_library_symbol(
    path: &Path,
    raw: &str,
    lib_nickname: &str,
    item_name: &str,
) -> Option<LibSymbol> {
    let _ = path;
    let doc_type = easyeda_document_type(raw)?;
    let value: serde_json::Value = serde_json::from_str(raw).ok()?;

    let convert = |origin: [f64; 2],
                   params: &std::collections::BTreeMap<String, String>,
                   shapes: &[String]|
     -> LibSymbol {
        let name = params
            .get("name")
            .filter(|s| !s.is_empty())
            .or_else(|| params.get("spiceSymbolName"))
            .cloned()
            .unwrap_or_else(|| "Unknown".to_string());
        let mut symbol = LibSymbol::new(name.clone());
        symbol.lib_id = format!("{lib_nickname}:{item_name}");
        let prefix = params
            .get("pre")
            .or_else(|| params.get("spicePre"))
            .cloned()
            .unwrap_or_default();
        for property in &mut symbol.properties {
            match property.kind {
                crate::model::PropertyKind::SymbolReference => {
                    property.value = prefix
                        .chars()
                        .take_while(|c| !c.is_ascii_digit())
                        .collect();
                }
                crate::model::PropertyKind::SymbolValue => {
                    property.value = name.clone();
                }
                _ => {}
            }
        }
        for attr in [
            "Datasheet",
            "Manufacturer Part",
            "Manufacturer",
            "BOM_Manufacturer Part",
            "BOM_Manufacturer",
            "Supplier Part",
            "Supplier",
            "BOM_Supplier Part",
            "BOM_Supplier",
            "LCSC Part Name",
        ] {
            let src = if attr == "Datasheet" { "link" } else { attr };
            if let Some(val) = params.get(src).filter(|s| !s.is_empty()) {
                let mut property =
                    crate::model::Property::new_named(crate::model::PropertyKind::User, attr, val.clone(), false);
                property.visible = false;
                property.at = Some([0.0, 0.0]);
                symbol.properties.push(property);
            }
        }

        let rel = |x: f64, y: f64| [(x - origin[0]) * 0.254, -(y - origin[1]) * 0.254];
        let mut draw_items = Vec::new();
        for shape in shapes {
            let Some(pin) = parse_easyeda_pin_shape(shape, &rel) else {
                continue;
            };
            draw_items.push(pin);
        }
        let kinds: Vec<String> = {
            let mut kinds = Vec::new();
            for item in &draw_items {
                if !kinds.contains(&item.kind) {
                    kinds.push(item.kind.clone());
                }
            }
            kinds
        };
        symbol.units = vec![crate::model::LibSymbolUnit {
            name: format!("{name}_1_1"),
            unit_number: 1,
            body_style: 1,
            unit_name: None,
            draw_item_kinds: kinds,
            draw_items,
        }];
        symbol
    };

    if doc_type == 2 {
        // SYMBOL document
        let head = value.get("head");
        let c_para = {
            let own = easyeda_string_map(value.get("c_para"));
            if own.is_empty() {
                easyeda_string_map(head.and_then(|h| h.get("c_para")))
            } else {
                own
            }
        };
        if c_para.is_empty() {
            return None;
        }
        let name = c_para
            .get("name")
            .cloned()
            .unwrap_or_else(|| "Unknown".to_string());
        if name != item_name {
            return None;
        }
        let origin = [
            easyeda_number(head.and_then(|h| h.get("x"))),
            easyeda_number(head.and_then(|h| h.get("y"))),
        ];
        let shapes: Vec<String> = value
            .get("shape")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|s| s.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        return Some(convert(origin, &c_para, &shapes));
    }

    // SCHEMATIC_SHEET / SCHEMATIC_LIST: embedded LIB shapes.
    let mut sheet_shapes: Vec<Vec<String>> = Vec::new();
    if doc_type == 1 {
        if let Some(arr) = value.get("shape").and_then(|v| v.as_array()) {
            sheet_shapes.push(
                arr.iter()
                    .filter_map(|s| s.as_str().map(str::to_string))
                    .collect(),
            );
        }
    } else if let Some(schematics) = value.get("schematics").and_then(|v| v.as_array()) {
        for sub in schematics {
            let sub_type = sub
                .get("docType")
                .and_then(|v| v.as_i64())
                .or_else(|| sub.get("head").and_then(|h| h.get("docType")).and_then(|v| v.as_i64()));
            if sub_type != Some(1) {
                continue;
            }
            let Some(data_str) = sub.get("dataStr").and_then(|v| v.as_str()) else {
                continue;
            };
            let Ok(sub_value) = serde_json::from_str::<serde_json::Value>(data_str) else {
                continue;
            };
            if let Some(arr) = sub_value.get("shape").and_then(|v| v.as_array()) {
                sheet_shapes.push(
                    arr.iter()
                        .filter_map(|s| s.as_str().map(str::to_string))
                        .collect(),
                );
            }
        }
    }

    let mut names_counter: std::collections::BTreeMap<String, i32> = std::collections::BTreeMap::new();
    for shapes in &sheet_shapes {
        for shape in shapes {
            if !shape.contains("LIB") {
                continue;
            }
            let flattened = shape.replace("#@$", "\n");
            let parts: Vec<&str> = flattened.split('\n').collect();
            if parts.is_empty() {
                continue;
            }
            let root: Vec<&str> = parts[0].split('~').collect();
            if root.first() != Some(&"LIB") || root.len() < 4 {
                continue;
            }
            let origin = [
                root[1].parse::<f64>().unwrap_or(0.0),
                root[2].parse::<f64>().unwrap_or(0.0),
            ];
            let param_parts: Vec<&str> = root[3].split('`').collect();
            let mut params = std::collections::BTreeMap::new();
            let mut i = 0;
            while i + 1 < param_parts.len() {
                params.insert(param_parts[i].to_string(), param_parts[i + 1].to_string());
                i += 2;
            }
            let mut symbol_name = format!("Unknown_{}_{}", root[1], root[2]);
            if let Some(spice) = params.get("spiceSymbolName").filter(|s| !s.is_empty()) {
                symbol_name = spice.clone();
            }
            let serial = names_counter.entry(symbol_name.clone()).or_insert(0);
            if *serial > 0 {
                symbol_name = format!("{symbol_name}_{serial}");
            }
            *serial += 1;
            params.insert("spiceSymbolName".to_string(), symbol_name.clone());
            if symbol_name == item_name {
                let pin_shapes: Vec<String> =
                    parts[1..].iter().map(|s| s.to_string()).collect();
                return Some(convert(origin, &params, &pin_shapes));
            }
        }
    }
    None
}

// upstream: SCH_EASYEDA_PARSER::ParseSymbolShapes() "P" (pin) branch
// parity_status: partial
// local_kind: upstream-native
// divergence: pin dot/clock decoration segments (5/6) unported; pin
//   name/number text visibility flags (segments 3/4 head) unported
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn parse_easyeda_pin_shape(
    shape: &str,
    rel: &dyn Fn(f64, f64) -> [f64; 2],
) -> Option<crate::model::LibDrawItem> {
    let flattened = shape.replace("^^", "\n");
    let segments: Vec<&str> = flattened.split('\n').collect();
    if segments.first() != Some(&shape.split('~').next().unwrap_or_default()) {
        // not a pin shape unless the first segment starts with "P~"
    }
    let main: Vec<&str> = segments.first()?.split('~').collect();
    if main.first() != Some(&"P") || main.len() < 6 {
        return None;
    }
    let electrical_type = match main[2] {
        "1" => "input",
        "2" => "output",
        "3" => "bidirectional",
        "4" => "passive",
        _ => "unspecified",
    };
    let pin_number = main[3].to_string();
    let pin_x: f64 = main[4].parse().ok()?;
    let pin_y: f64 = main[5].parse().ok()?;

    if segments.len() < 5 {
        return None;
    }
    let path_parts: Vec<&str> = segments[2].split('~').collect();
    // Path segment: "M <x> <y> <h|v> <len>" (upstream regex, lenient here)
    let (start_x, start_y, vertical, pin_len) = {
        // Upstream regex: ^M\s*([-\d.]+)[,\s]([-\d.]+)\s*([h|v])\s*([-\d.]+)\s*$
        let text = path_parts.first().copied().unwrap_or_default();
        let parse_path = |text: &str| -> Option<(f64, f64, bool, f64)> {
            let body = text.strip_prefix('M')?;
            let mut chars = body.chars().peekable();
            let skip = |chars: &mut std::iter::Peekable<std::str::Chars>| {
                while matches!(chars.peek(), Some(c) if c.is_whitespace() || *c == ',') {
                    chars.next();
                }
            };
            let number = |chars: &mut std::iter::Peekable<std::str::Chars>| -> Option<f64> {
                let mut token = String::new();
                while matches!(chars.peek(), Some(c) if c.is_ascii_digit() || *c == '-' || *c == '.' || *c == '+') {
                    token.push(chars.next().unwrap());
                }
                token.parse::<f64>().ok()
            };
            skip(&mut chars);
            let x = number(&mut chars)?;
            skip(&mut chars);
            let y = number(&mut chars)?;
            skip(&mut chars);
            let dir = chars.next()?;
            if dir != 'h' && dir != 'v' {
                return None;
            }
            skip(&mut chars);
            let len = number(&mut chars)?;
            skip(&mut chars);
            if chars.next().is_some() {
                return None;
            }
            Some((x, y, dir == 'v', len))
        };
        parse_path(text).unwrap_or((0.0, 0.0, false, 0.0))
    };

    let pin_rotation = if !vertical {
        if start_x == pin_x && pin_len < 0.0 {
            180
        } else if start_x == pin_x && pin_len > 0.0 {
            0
        } else if start_x != pin_x && pin_len < 0.0 {
            0
        } else if start_x != pin_x && pin_len > 0.0 {
            180
        } else {
            0
        }
    } else if start_y == pin_y && pin_len < 0.0 {
        90
    } else if start_y == pin_y && pin_len > 0.0 {
        270
    } else if start_y != pin_y && pin_len < 0.0 {
        270
    } else if start_y != pin_y && pin_len > 0.0 {
        90
    } else {
        0
    };
    // upstream PIN_ORIENTATION -> .kicad_sym angle: RIGHT 0, DOWN 90,
    // LEFT 180, UP 270 (clockwise in y-down file coords, stored verbatim)
    let angle = match pin_rotation {
        0 => 0.0,
        90 => 270.0,
        180 => 180.0,
        _ => 90.0,
    };

    let name_parts: Vec<&str> = segments[3].split('~').collect();
    let pin_name = name_parts.get(4).copied().unwrap_or_default().to_string();

    Some(crate::model::LibDrawItem {
        kind: "pin".to_string(),
        is_private: false,
        field_ordinal: None,
        field_id: None,
        unit_number: 1,
        body_style: 1,
        visible: true,
        show_name: false,
        can_autoplace: false,
        at: Some(rel(pin_x, pin_y)),
        angle: Some(angle),
        points: Vec::new(),
        end: None,
        radius: None,
        arc_center: None,
        arc_start_angle: None,
        arc_end_angle: None,
        length: Some(pin_len.abs() * 0.254),
        text: None,
        name: Some(pin_name),
        number: Some(pin_number),
        name_effects: None,
        number_effects: None,
        electrical_type: Some(electrical_type.to_string()),
        graphic_shape: Some("line".to_string()),
        alternates: std::collections::BTreeMap::new(),
        stroke: None,
        fill: None,
        effects: None,
        margins: None,
    })
}

// upstream: SCH_IO_KICAD_LEGACY_LIB_CACHE::LoadPart() / loadAliases() / loadField() /
//   loadDrawEntries() / loadPin() / loadArc() / loadCircle() / loadRect() / loadPolyLine() /
//   loadBezier() / loadText() / loadFootprintFilters() in
//   eeschema/sch_io/kicad_legacy/sch_io_kicad_legacy_lib_cache.cpp
// parity_status: partial
// local_kind: upstream-native
// divergence: arcs convert to upstream save (start/mid/end) form via MapAnglesV6 +
//   GetArcMid in IU-exact arithmetic (verified vs sym upgrade); stroke style maps legacy
//   SOLID to the local Solid style; invisible texts are dropped
//   (upstream carries them as unnamed SCH_FIELDs, which the sexpr writer drops on save —
//   reload rejects (property "" ...), verified against kicad-cli). Unit bucketing mirrors
//   the sexpr parser's ensure_unit_index materialization (common items land in bucket
//   (1,1) via max(1) clamping, never cloned); upstream LIB_SYMBOL compares flat lists
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn parse_legacy_flattened_symbol_library_symbol(
    path: &Path,
    raw: &str,
    lib_nickname: &str,
    item_name: &str,
) -> Option<LibSymbol> {
    let symbols = parse_legacy_symbol_library(raw)?;
    let symbol_index: std::collections::HashMap<String, LibSymbol> = symbols
        .into_iter()
        .map(|symbol| (symbol.lib_id.clone(), symbol))
        .collect();
    let mut cache = std::collections::HashMap::new();
    let mut flattened = KiCadSchematicParser::flatten_local_lib_symbol(
        item_name,
        &symbol_index,
        &mut cache,
        &mut std::collections::BTreeSet::new(),
    )?;
    let _ = path;
    flattened.lib_id = format!("{lib_nickname}:{item_name}");
    Some(flattened)
}

fn legacy_mils_to_mm(mils: i64) -> f64 {
    // Integer-mils values land exactly on 4-decimal mm values; computing via
    // integer arithmetic keeps the f64 identical to parsing the decimal form.
    (mils * 254) as f64 / 10000.0
}

struct LegacyCursor {
    chars: Vec<char>,
    pos: usize,
}

impl LegacyCursor {
    fn new(text: &str) -> Self {
        Self {
            chars: text.chars().collect(),
            pos: 0,
        }
    }

    fn skip_ws(&mut self) {
        while self.pos < self.chars.len() && self.chars[self.pos].is_whitespace() {
            self.pos += 1;
        }
    }

    fn at_eol(&mut self) -> bool {
        self.skip_ws();
        self.pos >= self.chars.len()
    }

    fn parse_int(&mut self) -> Option<i64> {
        self.skip_ws();
        let start = self.pos;
        if self.pos < self.chars.len() && (self.chars[self.pos] == '-' || self.chars[self.pos] == '+')
        {
            self.pos += 1;
        }
        let digits_start = self.pos;
        while self.pos < self.chars.len() && self.chars[self.pos].is_ascii_digit() {
            self.pos += 1;
        }
        if self.pos == digits_start {
            return None;
        }
        self.chars[start..self.pos]
            .iter()
            .collect::<String>()
            .parse()
            .ok()
    }

    fn parse_char(&mut self) -> Option<char> {
        self.skip_ws();
        let ch = *self.chars.get(self.pos)?;
        self.pos += 1;
        Some(ch)
    }

    fn parse_token(&mut self) -> Option<String> {
        self.skip_ws();
        let start = self.pos;
        while self.pos < self.chars.len() && !self.chars[self.pos].is_whitespace() {
            self.pos += 1;
        }
        if self.pos == start {
            return None;
        }
        Some(self.chars[start..self.pos].iter().collect())
    }

    fn parse_quoted(&mut self) -> Option<String> {
        // upstream: parseQuotedString() — the escape byte is dropped only
        // when followed by '"' or '\\'; any other escaped char keeps the
        // backslash (so \n stays two characters, not a newline)
        self.skip_ws();
        if self.chars.get(self.pos) != Some(&'"') {
            return None;
        }
        self.pos += 1;
        let mut out = String::new();
        while self.pos < self.chars.len() {
            let ch = self.chars[self.pos];
            self.pos += 1;
            match ch {
                '"' => return Some(out),
                '\\' => {
                    let escaped = *self.chars.get(self.pos)?;
                    self.pos += 1;
                    if escaped != '"' && escaped != '\\' {
                        out.push('\\');
                    }
                    out.push(escaped);
                }
                other => out.push(other),
            }
        }
        None
    }
}

fn legacy_overbar(text: String) -> String {
    // Reuse the parser instance converter (same routine family as the sexpr pin path).
    KiCadSchematicParser::new(
        std::path::PathBuf::from("legacy.lib"),
        String::new(),
        Vec::new(),
    )
    .convert_old_overbar_notation(text)
}

fn legacy_fill_type(token: char) -> Option<crate::model::FillType> {
    // upstream: FILL_T::FILLED_SHAPE saves as sexpr (fill (type outline));
    //   FILLED_WITH_BG_BODYCOLOR saves as (type background)
    match token {
        'N' => Some(crate::model::FillType::None),
        'f' => Some(crate::model::FillType::Background),
        'F' => Some(crate::model::FillType::Outline),
        _ => None,
    }
}

fn legacy_neg_mm(mils: i64) -> f64 {
    let value = legacy_mils_to_mm(mils);
    if value == 0.0 {
        0.0
    } else {
        -value
    }
}

fn legacy_stroke(mils: i64) -> crate::model::Stroke {
    // upstream load*() constructs STROKE_PARAMS( width, LINE_STYLE::SOLID );
    // embedded sexpr copies without an explicit stroke type keep DEFAULT (-1),
    // so EDA_SHAPE::Compare reports a style difference for legacy shapes
    let mut stroke = crate::model::Stroke::new();
    stroke.width = Some(legacy_mils_to_mm(mils));
    stroke.style = crate::model::StrokeStyle::Solid;
    stroke
}

fn legacy_fill(token: Option<char>) -> Option<crate::model::Fill> {
    let fill_type = legacy_fill_type(token?)?;
    let mut fill = crate::model::Fill::new();
    fill.fill_type = fill_type;
    Some(fill)
}

fn parse_legacy_symbol_library(raw: &str) -> Option<Vec<LibSymbol>> {
    let lines: Vec<&str> = raw.lines().collect();
    let mut major_version = 2i64;
    let mut minor_version = 0i64;
    if let Some(first) = lines.first() {
        let mut parts = first.split_whitespace();
        if parts.next() == Some("EESchema-LIBRARY") {
            if let Some(version) = parts.find(|part| *part != "Version") {
                let mut split = version.split('.');
                major_version = split.next().and_then(|v| v.parse().ok()).unwrap_or(2);
                minor_version = split.next().and_then(|v| v.parse().ok()).unwrap_or(0);
            }
        }
    }

    let mut symbols: Vec<LibSymbol> = Vec::new();
    let mut index = 0usize;

    while index < lines.len() {
        let line = lines[index].trim_end();
        index += 1;

        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if !line.starts_with("DEF ") {
            continue;
        }

        let tokens: Vec<&str> = line.split_whitespace().collect();
        // tokens[0] == "DEF"; upstream requires at least 8 tokens after it.
        if tokens.len() < 9 {
            return None;
        }
        let raw_name = tokens[1];
        let prefix = tokens[2].to_string();
        let _pin_count = tokens[3];
        let pin_name_offset: i64 = tokens[4].parse().ok()?;
        if !matches!(tokens[5], "Y" | "N") || !matches!(tokens[6], "Y" | "N") {
            return None;
        }
        let show_pin_numbers = tokens[5] == "Y";
        let show_pin_names = tokens[6] == "Y";
        let unit_count: usize = tokens[7].parse::<i64>().ok()?.max(1) as usize;
        let locked_token = tokens[8];
        let locked_units = if (1..=2).contains(&major_version) && minor_version <= 2 {
            false
        } else if locked_token == "L" {
            true
        } else if locked_token == "F" || locked_token == "0" {
            false
        } else {
            return None;
        };
        let power_token = tokens.get(9).copied();

        let unescaped = crate::string_utils::unescape_string_netname(raw_name);
        let (symbol_name, value_hidden_by_name) = if unescaped.is_empty() {
            ("~".to_string(), false)
        } else if let Some(stripped) = unescaped.strip_prefix('~') {
            (stripped.to_string(), true)
        } else {
            (unescaped, false)
        };

        let mut symbol = LibSymbol::new(symbol_name.clone());
        symbol.pin_name_offset = Some(legacy_mils_to_mm(pin_name_offset));
        symbol.show_pin_numbers = show_pin_numbers;
        symbol.show_pin_names = show_pin_names;
        symbol.locked_units = locked_units;
        match power_token {
            Some("P") => {
                symbol.power = true;
                symbol.local_power = false;
            }
            Some("N") | None => {}
            Some(_) => return None,
        }

        // Reference field text comes from the DEF prefix before F0 overrides it.
        if let Some(reference) = symbol
            .properties
            .iter_mut()
            .find(|property| property.kind == PropertyKind::SymbolReference)
        {
            if prefix == "~" {
                reference.value.clear();
                reference.visible = false;
            } else {
                reference.value.clone_from(&prefix);
            }
        }
        if value_hidden_by_name {
            if let Some(value) = symbol
                .properties
                .iter_mut()
                .find(|property| property.kind == PropertyKind::SymbolValue)
            {
                value.visible = false;
            }
        }

        let mut flat_items: Vec<LibDrawItem> = Vec::new();
        let mut aliases: Vec<LibSymbol> = Vec::new();
        let mut saw_enddef = false;

        while index < lines.len() {
            let body_line = lines[index].trim_end();
            index += 1;

            if body_line.starts_with('#') || body_line.is_empty() {
                continue;
            }
            if body_line.starts_with("Ti ") || body_line == "Ti" {
                continue;
            }
            if body_line.starts_with("ALIAS") {
                for alias_name in body_line["ALIAS".len()..].split_whitespace() {
                    let alias_name = crate::string_utils::unescape_string_netname(alias_name);
                    let mut alias = LibSymbol::new(alias_name.clone());
                    alias.extends = Some(symbol_name.clone());
                    for property in &mut alias.properties {
                        if let Some(parent_property) = symbol
                            .properties
                            .iter()
                            .find(|candidate| candidate.kind == property.kind)
                        {
                            *property = parent_property.clone();
                        }
                        if property.kind == PropertyKind::SymbolValue {
                            property.value.clone_from(&alias_name);
                        }
                    }
                    aliases.push(alias);
                }
                continue;
            }
            if body_line.starts_with('F') && body_line[1..].chars().next().is_some_and(|c| c.is_ascii_digit()) {
                parse_legacy_field(&mut symbol, body_line)?;
                continue;
            }
            if body_line.starts_with("DRAW") {
                while index < lines.len() {
                    let draw_line = lines[index].trim_end();
                    index += 1;
                    if draw_line.starts_with("ENDDRAW") {
                        break;
                    }
                    if draw_line.is_empty() || draw_line.starts_with('#') {
                        continue;
                    }
                    match parse_legacy_draw_entry(&mut LegacyCursor::new(draw_line))? {
                        LegacyDrawResult::Item(item) => flat_items.push(item),
                        LegacyDrawResult::Skip => {}
                    }
                }
                continue;
            }
            if body_line.starts_with("$FPLIST") {
                symbol.fp_filters_specified = true;
                while index < lines.len() {
                    let filter_line = lines[index].trim();
                    index += 1;
                    if filter_line.starts_with("$ENDFPLIST") {
                        break;
                    }
                    if !filter_line.is_empty() {
                        symbol.fp_filters.push(filter_line.to_string());
                    }
                }
                continue;
            }
            if body_line.starts_with("ENDDEF") {
                saw_enddef = true;
                break;
            }
            return None;
        }

        if !saw_enddef {
            return None;
        }

        symbol.has_demorgan = flat_items.iter().any(|item| item.body_style > 1);

        // upstream: sexpr save writes common (unit/bodyStyle 0) items only into
        //   the _0_1 sub-symbol; the local sexpr parser materializes that into
        //   bucket (1,1) via ensure_unit_index (max(1) clamping) without cloning
        //   into other units — mirror that single-assignment bucketing here
        let materialized_unit_count = flat_items
            .iter()
            .map(|item| item.unit_number)
            .max()
            .unwrap_or(0)
            .max(unit_count as i32);
        let materialized_body_style_count = flat_items
            .iter()
            .map(|item| item.body_style)
            .max()
            .unwrap_or(0)
            .max(1);
        let mut units: Vec<LibSymbolUnit> = Vec::new();
        for unit in 1..=materialized_unit_count {
            for body_style in 1..=materialized_body_style_count {
                let mut items: Vec<LibDrawItem> = flat_items
                    .iter()
                    .filter(|item| {
                        item.unit_number.max(1) == unit
                            && item.body_style.max(1) == body_style
                    })
                    .cloned()
                    .collect();
                items.sort_by(|left, right| left.cmp_kicad_draw_order(right));
                let draw_item_kinds = items.iter().map(|item| item.kind.clone()).collect();
                let name_unit = if items.iter().any(|item| item.unit_number == unit) {
                    unit
                } else {
                    0
                };
                let name_body_style =
                    if items.iter().any(|item| item.body_style == body_style) {
                        body_style
                    } else {
                        0
                    };
                units.push(LibSymbolUnit {
                    name: format!("{}_{}_{}", symbol.name, name_unit, name_body_style),
                    unit_number: unit,
                    body_style,
                    unit_name: None,
                    draw_item_kinds,
                    draw_items: items,
                });
            }
        }
        if units.is_empty() {
            units.push(LibSymbolUnit {
                name: format!("{}_1_1", symbol.name),
                unit_number: 1,
                body_style: 1,
                unit_name: None,
                draw_item_kinds: Vec::new(),
                draw_items: Vec::new(),
            });
        }
        symbol.units = units;

        symbols.push(symbol);
        symbols.extend(aliases);
    }

    if symbols.is_empty() {
        None
    } else {
        Some(symbols)
    }
}

fn parse_legacy_field(symbol: &mut LibSymbol, line: &str) -> Option<()> {
    let mut cursor = LegacyCursor::new(&line[1..]);
    let legacy_id = cursor.parse_int()?;
    if legacy_id < 0 {
        return None;
    }
    let kind = match legacy_id {
        0 => Some(PropertyKind::SymbolReference),
        1 => Some(PropertyKind::SymbolValue),
        2 => Some(PropertyKind::SymbolFootprint),
        3 => Some(PropertyKind::SymbolDatasheet),
        _ => None,
    };

    let mut text = cursor.parse_quoted()?;
    if kind == Some(PropertyKind::SymbolValue) {
        text = text.replace('"', "{dblquote}");
    }
    if text == "~" {
        text.clear();
    } else {
        text = legacy_overbar(text);
    }

    let x = cursor.parse_int()?;
    let y = cursor.parse_int()?;
    let size = cursor.parse_int()?;
    let orient = cursor.parse_char()?;
    let angle = match orient {
        'H' => 0.0,
        'V' => 90.0,
        _ => return None,
    };
    let visible_char = cursor.parse_char()?;
    let visible = match visible_char {
        'V' => true,
        'I' => false,
        _ => return None,
    };

    let mut effects = TextEffects::default();
    effects.font_size = Some([legacy_mils_to_mm(size), legacy_mils_to_mm(size)]);

    if !cursor.at_eol() {
        // Optional justification + attributes tail; a quoted field name for
        // user fields follows instead when the next char is a quote.
        let save = cursor.pos;
        let next = cursor.chars.get(cursor.pos).copied();
        if next != Some('"') {
            let h_ch = cursor.parse_char()?;
            effects.h_justify = match h_ch {
                'C' => TextHJustify::Center,
                'L' => TextHJustify::Left,
                'R' => TextHJustify::Right,
                _ => return None,
            };
            let attributes = cursor.parse_token()?;
            let attr_chars: Vec<char> = attributes.chars().collect();
            if attr_chars.len() != 1 && attr_chars.len() != 3 {
                return None;
            }
            effects.v_justify = match attr_chars[0] {
                'C' => TextVJustify::Center,
                'B' => TextVJustify::Bottom,
                'T' => TextVJustify::Top,
                _ => return None,
            };
            if attr_chars.len() == 3 {
                match attr_chars[1] {
                    'I' => effects.italic = true,
                    'N' => {}
                    _ => return None,
                }
                match attr_chars[2] {
                    'B' => effects.bold = true,
                    'N' => {}
                    _ => return None,
                }
            }
        } else {
            cursor.pos = save;
        }
    }

    let at = [legacy_mils_to_mm(x), legacy_neg_mm(y)];

    if let Some(kind) = kind {
        let property = symbol
            .properties
            .iter_mut()
            .find(|property| property.kind == kind)?;
        property.value.clone_from(&text);
        if kind == PropertyKind::SymbolValue {
            property.value.clone_from(&symbol.name);
        }
        property.at = Some(at);
        property.angle = Some(angle);
        property.visible = visible;
        property.effects = Some(effects);
        property.has_effects = true;
        return Some(());
    }

    // User field: optional quoted field name after the attributes.
    if cursor.at_eol() || cursor.chars.get(cursor.pos) != Some(&'"') {
        return Some(());
    }
    let field_name = cursor.parse_quoted()?;
    if field_name.is_empty() {
        return Some(());
    }
    let mut candidate = field_name.clone();
    let mut suffix = 0;
    while symbol
        .properties
        .iter()
        .any(|property| property.key == candidate)
    {
        suffix += 1;
        candidate = format!("{field_name}_{suffix}");
    }
    let mut property = Property::new(PropertyKind::User, text);
    property.key = candidate;
    property.at = Some(at);
    property.angle = Some(angle);
    property.visible = visible;
    property.effects = Some(effects);
    property.has_effects = true;
    symbol.properties.push(property);
    Some(())
}

enum LegacyDrawResult {
    Item(LibDrawItem),
    Skip,
}

fn parse_legacy_draw_entry(cursor: &mut LegacyCursor) -> Option<LegacyDrawResult> {
    let head = *cursor.chars.first()?;
    match head {
        'S' => {
            cursor.pos = 1;
            let x1 = cursor.parse_int()?;
            let y1 = cursor.parse_int()?;
            let x2 = cursor.parse_int()?;
            let y2 = cursor.parse_int()?;
            let unit = cursor.parse_int()? as i32;
            let body_style = cursor.parse_int()? as i32;
            let thickness = cursor.parse_int()?;
            let mut item = LibDrawItem::new("rectangle", unit, body_style);
            item.points = vec![[legacy_mils_to_mm(x1), legacy_neg_mm(y1)]];
            item.end = Some([legacy_mils_to_mm(x2), legacy_neg_mm(y2)]);
            item.radius = None;
            item.stroke = Some(legacy_stroke(thickness));
            if !cursor.at_eol() {
                item.fill = legacy_fill(cursor.parse_char());
            }
            Some(LegacyDrawResult::Item(item))
        }
        'C' => {
            cursor.pos = 1;
            let cx = cursor.parse_int()?;
            let cy = cursor.parse_int()?;
            let radius = cursor.parse_int()?;
            let unit = cursor.parse_int()? as i32;
            let body_style = cursor.parse_int()? as i32;
            let thickness = cursor.parse_int()?;
            let mut item = LibDrawItem::new("circle", unit, body_style);
            item.points = vec![[legacy_mils_to_mm(cx), legacy_neg_mm(cy)]];
            item.radius = Some(legacy_mils_to_mm(radius));
            item.stroke = Some(legacy_stroke(thickness));
            if !cursor.at_eol() {
                item.fill = legacy_fill(cursor.parse_char());
            }
            Some(LegacyDrawResult::Item(item))
        }
        'A' => {
            cursor.pos = 1;
            let cx_iu = cursor.parse_int()? * 254;
            let cy_iu = -cursor.parse_int()? * 254;
            let radius_iu = cursor.parse_int()? * 254;
            let mut angle1 = cursor.parse_int()?;
            let mut angle2 = cursor.parse_int()?;
            let unit = cursor.parse_int()? as i32;
            let body_style = cursor.parse_int()? as i32;
            let thickness = cursor.parse_int()?;
            let mut fill = None;
            let mut explicit_ends = None;
            if !cursor.at_eol() {
                fill = legacy_fill(cursor.parse_char());
            }
            if !cursor.at_eol() {
                let sx = cursor.parse_int()? * 254;
                let sy = -cursor.parse_int()? * 254;
                let ex = cursor.parse_int()? * 254;
                let ey = -cursor.parse_int()? * 254;
                explicit_ends = Some(([sx, sy], [ex, ey]));
            }
            angle1 = ((angle1 % 3600) + 3600) % 3600;
            angle2 = ((angle2 % 3600) + 3600) % 3600;
            // upstream loadArc(): endpoints from file when present, otherwise
            // RotatePoint( (radius, 0), angle ) around the center, using the
            // KiCad integer RotatePoint formula (x' = y*sin + x*cos).
            let rotate_kicad = |offset: [i64; 2], angle_tenths: i64| -> [i64; 2] {
                let radians = (angle_tenths as f64 / 10.0).to_radians();
                let (sin, cos) = radians.sin_cos();
                [
                    (offset[1] as f64 * sin + offset[0] as f64 * cos).round() as i64,
                    (offset[1] as f64 * cos - offset[0] as f64 * sin).round() as i64,
                ]
            };
            let center_iu = [cx_iu, cy_iu];
            let (mut start, mut end) = match explicit_ends {
                Some((start, end)) => (start, end),
                None => {
                    let start_offset = rotate_kicad([radius_iu, 0], angle1);
                    let end_offset = rotate_kicad([radius_iu, 0], angle2);
                    (
                        [center_iu[0] + start_offset[0], center_iu[1] + start_offset[1]],
                        [center_iu[0] + end_offset[0], center_iu[1] + end_offset[1]],
                    )
                }
            };
            if legacy_map_angles_v6(&mut angle1, &mut angle2) {
                std::mem::swap(&mut start, &mut end);
            }
            // upstream saveArc() writes (start)(mid)(end); GetArcMid() rotates
            // the start offset by -arcAngle/2 around the center
            let start_angle = ((start[1] - center_iu[1]) as f64)
                .atan2((start[0] - center_iu[0]) as f64);
            let mut end_angle = ((end[1] - center_iu[1]) as f64)
                .atan2((end[0] - center_iu[0]) as f64);
            while end_angle < start_angle {
                end_angle += std::f64::consts::TAU;
            }
            if (end_angle - start_angle).abs() < f64::EPSILON {
                end_angle += std::f64::consts::TAU;
            }
            let half = (end_angle - start_angle) / 2.0;
            let (sin_half, cos_half) = (-half).sin_cos();
            let start_offset = [
                (start[0] - center_iu[0]) as f64,
                (start[1] - center_iu[1]) as f64,
            ];
            let mid = [
                center_iu[0]
                    + (start_offset[1] * sin_half + start_offset[0] * cos_half).round() as i64,
                center_iu[1]
                    + (start_offset[1] * cos_half - start_offset[0] * sin_half).round() as i64,
            ];
            let to_mm = |iu: [i64; 2]| [iu[0] as f64 / 10000.0, iu[1] as f64 / 10000.0];
            let mut item = LibDrawItem::new("arc", unit, body_style);
            item.points = vec![to_mm(start), to_mm(mid), to_mm(end)];
            item.arc_center = None;
            item.radius = None;
            item.arc_start_angle = None;
            item.arc_end_angle = None;
            item.stroke = Some(legacy_stroke(thickness));
            item.fill = fill;
            Some(LegacyDrawResult::Item(item))
        }
        'P' => {
            cursor.pos = 1;
            let count = cursor.parse_int()?;
            if count < 0 {
                return None;
            }
            let unit = cursor.parse_int()? as i32;
            let body_style = cursor.parse_int()? as i32;
            let thickness = cursor.parse_int()?;
            let mut points = Vec::new();
            for _ in 0..count {
                let x = cursor.parse_int()?;
                let y = cursor.parse_int()?;
                points.push([legacy_mils_to_mm(x), legacy_neg_mm(y)]);
            }
            let mut item = LibDrawItem::new("polyline", unit, body_style);
            item.points = points;
            item.stroke = Some(legacy_stroke(thickness));
            if !cursor.at_eol() {
                item.fill = legacy_fill(cursor.parse_char());
            }
            Some(LegacyDrawResult::Item(item))
        }
        'B' => {
            cursor.pos = 1;
            let count = cursor.parse_int()?;
            if count != 4 {
                return None;
            }
            let unit = cursor.parse_int()? as i32;
            let body_style = cursor.parse_int()? as i32;
            let thickness = cursor.parse_int()?;
            let mut points = Vec::new();
            for _ in 0..4 {
                let x = cursor.parse_int()?;
                let y = cursor.parse_int()?;
                points.push([legacy_mils_to_mm(x), legacy_neg_mm(y)]);
            }
            let mut item = LibDrawItem::new("bezier", unit, body_style);
            item.points = points;
            item.stroke = Some(legacy_stroke(thickness));
            if !cursor.at_eol() {
                item.fill = legacy_fill(cursor.parse_char());
            }
            Some(LegacyDrawResult::Item(item))
        }
        'X' => parse_legacy_pin(cursor).map(LegacyDrawResult::Item),
        'T' => parse_legacy_text(cursor),
        _ => None,
    }
}

fn legacy_map_angles_v6(angle1: &mut i64, angle2: &mut i64) -> bool {
    // upstream: MapAnglesV6() in sch_io_kicad_legacy_lib_cache.cpp (tenths of a degree)
    let to_radians = |deg: i64| deg as f64 * std::f64::consts::PI / 1800.0;
    let to_tenths = |rad: f64| -> i64 {
        let normalized = ((rad * 1800.0 / std::f64::consts::PI).round() as i64).rem_euclid(3600);
        normalized
    };

    let delta = *angle2 - *angle1;
    if delta >= 1800 {
        *angle1 -= 1;
        *angle2 += 1;
    }

    for which in 0..2 {
        let angle = if which == 0 { &mut *angle1 } else { &mut *angle2 };
        let rad = to_radians(*angle);
        let y = -rad.sin();
        let x = rad.cos();
        *angle = to_tenths(y.atan2(x));
    }

    let mut swap = false;
    if *angle2 < *angle1 {
        *angle2 += 3600;
    }
    if *angle2 - *angle1 > 1800 {
        std::mem::swap(angle1, angle2);
        *angle1 = (*angle1).rem_euclid(3600);
        *angle2 = (*angle2).rem_euclid(3600);
        if *angle2 < *angle1 {
            *angle2 += 3600;
        }
        swap = true;
    }
    if delta >= 1800 {
        *angle1 += 1;
        *angle2 -= 1;
    }
    swap
}

fn parse_legacy_pin(cursor: &mut LegacyCursor) -> Option<LibDrawItem> {
    cursor.pos = 1;
    let name_token = cursor.parse_token()?;
    let number_token = cursor.parse_token()?;
    let x = cursor.parse_int()?;
    let y = cursor.parse_int()?;
    let length = cursor.parse_int()?;
    let orient = cursor.parse_char()?;
    let number_text_size = cursor.parse_int()?;
    let name_text_size = cursor.parse_int()?;
    let unit = cursor.parse_int()? as i32;
    let body_style = cursor.parse_int()? as i32;
    let type_char = cursor.parse_char()?;

    let electrical_type = match type_char {
        'I' => "input",
        'O' => "output",
        'B' => "bidirectional",
        'T' => "tri_state",
        'P' => "passive",
        'U' => "unspecified",
        'W' => "power_in",
        'w' => "power_out",
        'C' => "open_collector",
        'E' => "open_emitter",
        'N' => "no_connect",
        _ => return None,
    };
    let angle = match orient {
        'U' => 90.0,
        'D' => 270.0,
        'L' => 180.0,
        'R' => 0.0,
        _other => {
            if _other == ' ' {
                0.0
            } else {
                return None;
            }
        }
    };

    let (graphic_shape, visible) = if cursor.at_eol() {
        ("line".to_string(), true)
    } else {
        let flags_token = cursor.parse_token()?;
        let mut flags = 0u32;
        let mut visible = true;
        for ch in flags_token.chars().rev() {
            match ch {
                '~' => {}
                'N' => visible = false,
                'I' => flags |= 1 << 0,
                'C' => flags |= 1 << 1,
                'L' => flags |= 1 << 2,
                'V' => flags |= 1 << 3,
                'F' => flags |= 1 << 4,
                'X' => flags |= 1 << 5,
                _ => return None,
            }
        }
        let shape = match flags {
            0 => "line",
            1 => "inverted",
            2 => "clock",
            3 => "inverted_clock",
            4 => "input_low",
            6 => "clock_low",
            8 => "output_low",
            16 => "edge_clock_high",
            32 => "non_logic",
            _ => return None,
        };
        (shape.to_string(), visible)
    };

    let mut item = LibDrawItem::new("pin", unit, body_style);
    item.at = Some([legacy_mils_to_mm(x), legacy_neg_mm(y)]);
    item.angle = Some(angle);
    item.length = Some(legacy_mils_to_mm(length));
    item.name = Some(legacy_overbar(name_token));
    item.number = Some(legacy_overbar(number_token));
    item.electrical_type = Some(electrical_type.to_string());
    item.graphic_shape = Some(graphic_shape);
    item.visible = visible;
    item.name_effects = Some(TextEffects {
        font_size: Some([legacy_mils_to_mm(name_text_size), legacy_mils_to_mm(name_text_size)]),
        ..TextEffects::default()
    });
    item.number_effects = Some(TextEffects {
        font_size: Some([
            legacy_mils_to_mm(number_text_size),
            legacy_mils_to_mm(number_text_size),
        ]),
        ..TextEffects::default()
    });
    Some(item)
}

fn parse_legacy_text(cursor: &mut LegacyCursor) -> Option<LegacyDrawResult> {
    cursor.pos = 1;
    let angle_tenths = cursor.parse_int()?;
    let x = cursor.parse_int()?;
    let y = cursor.parse_int()?;
    let size = cursor.parse_int()?;
    let hide = cursor.parse_int()?;
    let unit = cursor.parse_int()? as i32;
    let body_style = cursor.parse_int()? as i32;

    cursor.skip_ws();
    let mut text = if cursor.chars.get(cursor.pos) == Some(&'"') {
        let quoted = cursor.parse_quoted()?;
        legacy_overbar(quoted)
    } else {
        cursor.parse_token()?.replace('~', " ")
    };
    if !text.is_empty() {
        text = text.replace("''", "\"");
    }

    // upstream loadText(): invisible texts become unnamed SCH_FIELDs; the
    //   style/justify tail is parsed on the shared EDA_TEXT base either way
    let visible = hide == 0;

    let mut effects = TextEffects::default();
    effects.font_size = Some([legacy_mils_to_mm(size), legacy_mils_to_mm(size)]);

    if !cursor.at_eol() {
        let style = cursor.parse_token()?;
        if style == "Italic" {
            effects.italic = true;
        } else if style != "Normal" {
            return None;
        }
        if cursor.parse_int()? > 0 {
            effects.bold = true;
        }
        if !cursor.at_eol() {
            effects.h_justify = match cursor.parse_char()? {
                'L' => TextHJustify::Left,
                'C' => TextHJustify::Center,
                'R' => TextHJustify::Right,
                _ => return None,
            };
            effects.v_justify = match cursor.parse_char()? {
                'T' => TextVJustify::Top,
                'C' => TextVJustify::Center,
                'B' => TextVJustify::Bottom,
                _ => return None,
            };
        }
    }

    if !visible {
        // upstream loadText() makes an unnamed SCH_FIELD; the sexpr writer
        // drops unnamed fields on save (reload rejects (property "" ...)),
        // so embedded copies never carry them — skip the item entirely,
        // matching what a saved embedded copy would contain
        return Some(LegacyDrawResult::Skip);
    }

    let mut item = LibDrawItem::new("text", unit, body_style);
    item.at = Some([legacy_mils_to_mm(x), legacy_neg_mm(y)]);
    item.angle = Some(angle_tenths as f64 / 10.0);
    item.text = Some(text);
    item.effects = Some(effects);
    Some(LegacyDrawResult::Item(item))
}

// upstream: none
// parity_status: local-only
// local_kind: local-only-transitional
// divergence: KiCad's library adapter parses the whole symbol library through typed caches; this
// helper extracts only the exercised top-level symbol blocks needed by local ERC compare
// local_only_reason: avoids whole-library parser stack growth on large installed libraries until a
// real symbol-library subsystem owns cached library loading
// replaced_by: typed symbol-library table / project source layer
// remove_when: project/library-owned symbol loading exists
fn extract_top_level_symbol_block(raw: &str, symbol_name: &str) -> Option<String> {
    // upstream: library symbol lookup is by item name within the
    //   library buffer; stored names may carry a nickname prefix
    //   (e.g. rescue libraries: "v_i_sources-rescue:R-Device")
    if let Some(block) = extract_top_level_symbol_block_named(raw, symbol_name) {
        return Some(block);
    }
    let mut search_from = 0usize;
    while let Some(relative_index) = raw[search_from..].find("(symbol \"") {
        let start = search_from + relative_index;
        let name_start = start + "(symbol \"".len();
        let Some(name_end) = raw[name_start..].find('"') else {
            return None;
        };
        let stored_name = &raw[name_start..name_start + name_end];
        if stored_name.rsplit(':').next() != Some(symbol_name) {
            search_from = name_start + name_end;
            continue;
        }
        if let Some(block) = extract_top_level_symbol_block_named(raw, stored_name) {
            return Some(block);
        }
        search_from = name_start + name_end;
    }
    None
}

fn extract_top_level_symbol_block_named(raw: &str, symbol_name: &str) -> Option<String> {
    let needle = format!("(symbol \"{symbol_name}\"");
    let mut search_from = 0usize;

    while let Some(relative_index) = raw[search_from..].find(&needle) {
        let start = search_from + relative_index;
        let prefix = &raw[..start];
        if prefix.ends_with("(symbol \"") {
            search_from = start + needle.len();
            continue;
        }

        let mut depth = 0i32;
        let mut end = None;

        for (offset, ch) in raw[start..].char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(start + offset + ch.len_utf8());
                        break;
                    }
                }
                _ => {}
            }
        }

        return end.map(|end| raw[start..end].to_string());
    }

    None
}

// upstream: none
// parity_status: local-only
// local_kind: local-only-transitional
// divergence: builds a synthetic minimal `kicad_symbol_lib` wrapper around extracted symbol blocks
// instead of using KiCad's real library container object graph
// local_only_reason: keeps narrowed symbol-library compare on parser-owned lib-symbol construction
// without parsing the whole library file
// replaced_by: typed symbol-library table / project source layer
// remove_when: project/library-owned symbol loading exists
fn symbol_library_file_version(raw: &str) -> i32 {
    let header_end = raw.find("(symbol").unwrap_or(raw.len());
    let Some(version_at) = raw[..header_end].find("(version") else {
        return SEXPR_SCHEMATIC_FILE_VERSION;
    };
    let rest = raw[version_at + "(version".len()..].trim_start();
    let digits: String = rest.chars().take_while(|ch| ch.is_ascii_digit()).collect();
    digits
        .parse::<i32>()
        .unwrap_or(SEXPR_SCHEMATIC_FILE_VERSION)
}

fn build_symbol_library_subset_text(symbol_blocks: &[String], version: i32) -> String {
    let mut out = format!("(kicad_symbol_lib\n  (version {version})\n");

    for block in symbol_blocks.iter().rev() {
        out.push_str("  ");
        out.push_str(block);
        out.push('\n');
    }

    out.push(')');
    out
}

// Upstream parity: local render helper for lexer parse errors. This is not a 1:1 KiCad routine
// because the Rust CLI surfaces byte-oriented lexer failures directly, but it stays needed to
// keep local `Error::SExpr` locations aligned with the parser's line/column diagnostics.
fn sexpr_error_location(raw: &str, source: &ParseError) -> String {
    let offset = match source {
        ParseError::UnexpectedToken(offset) | ParseError::MaxNestingExceeded(offset) => {
            Some(*offset)
        }
        ParseError::UnexpectedEof => Some(raw.len()),
        ParseError::ExpectedSingleRoot(_) => None,
    };

    let Some(offset) = offset else {
        return String::new();
    };

    let clamped = offset.min(raw.len());
    let mut line = 1usize;
    let mut column = 1usize;

    for ch in raw[..clamped].chars() {
        if ch == '\n' {
            line += 1;
            column = 1;
        } else {
            column += 1;
        }
    }

    format!(":{line}:{column} (byte {offset})")
}

struct KiCadSchematicParser {
    path: PathBuf,
    source: String,
    tokens: Vec<Token>,
    idx: usize,
    version: Option<i32>,
    generator: Option<String>,
    generator_version: Option<String>,
    root_uuid: Option<String>,
    used_uuids: HashSet<String>,
    lib_unit: i32,
    lib_body_style: i32,
    lib_next_field_ordinal: i32,
    screen: Screen,
    pending_groups: Vec<PendingGroupInfo>,
}

#[derive(Debug, Clone)]
struct PendingGroupInfo {
    name: Option<String>,
    uuid: Option<String>,
    lib_id: Option<String>,
    member_uuids: Vec<String>,
}

impl KiCadSchematicParser {
    fn new(path: PathBuf, source: String, tokens: Vec<Token>) -> Self {
        let page_info = Self::find_standard_page_info("A4").expect("A4 page info must exist");
        let [width, height] = page_info.dimensions_mm.expect("A4 dimensions must exist");

        Self {
            path,
            source,
            tokens,
            idx: 0,
            version: None,
            generator: None,
            generator_version: None,
            root_uuid: None,
            used_uuids: HashSet::new(),
            lib_unit: 1,
            lib_body_style: 1,
            lib_next_field_ordinal: 42,
            screen: Screen {
                file_format_version_at_load: None,
                uuid: None,
                paper: Some(Paper {
                    kind: page_info.kind.to_string(),
                    width: Some(width),
                    height: Some(height),
                    portrait: false,
                }),
                page: None,
                root_sheet_page: None,
                page_number: None,
                page_count: None,
                virtual_page_number: None,
                content_modified: false,
                title_block: None,
                embedded_fonts: None,
                embedded_files: Vec::new(),
                parse_warnings: Vec::new(),
                bus_aliases: Vec::new(),
                lib_symbols: Vec::new(),
                items: Vec::new(),
                sheet_instances: Vec::new(),
                symbol_instances: Vec::new(),
                text_offset_ratio: 0.15,
                is_root_screen: false,
                sheet_path_occurrences: 1,
                default_wire_width_iu: 1524,
                default_bus_width_iu: 3048,
            },
            pending_groups: Vec::new(),
        }
    }

    // Upstream parity: local owner for `SCH_IO_KICAD_SEXPR_PARSER::ParseSchematic()`. This is not
    // a 1:1 KiCad routine because the Rust tree enters from an already-read token stream and does
    // not model `aIsCopyableOnly`, screen/controller objects, or the same parser object
    // lifetime. It does preserve the same top-level ordering shape for header/version handling,
    // root-UUID fill-in, body dispatch, parser-side final fixups, group resolution, and
    // end-of-file validation. Remaining divergence is the missing controller/copyable-only path
    // and narrower diagnostic/rendering exactness.
    fn parse_schematic(mut self) -> Result<Schematic, Error> {
        self.parse_schematic_head()?;
        self.parse_schematic_body()?;
        let version = self
            .version
            .ok_or_else(|| self.error_here("missing version"))?;
        self.fixup_legacy_lib_symbol_alternate_body_styles();
        self.update_local_lib_symbol_links();
        self.fixup_embedded_data();

        self.resolve_groups();
        self.need_right()?;
        if !matches!(self.current().kind, TokKind::Eof) {
            return Err(self.expecting("end of file"));
        }

        // Upstream: if file has no uuid, auto-generate one regardless of version.
        // (The C++ code at the end of ParseSchematic always fills in root UUID from
        // the screen's auto-generated UUID when fileHasUuid is false.)
        if self.root_uuid.is_none() {
            let generated = Uuid::new_v4().to_string();
            self.screen.uuid = Some(generated.clone());
            self.root_uuid = Some(generated);
        }

        Ok(Schematic {
            path: self.path,
            version,
            generator: self.generator.unwrap_or_default(),
            generator_version: self.generator_version,
            root_sheet: RootSheet {
                uuid: self.root_uuid.clone(),
            },
            screen: self.screen,
        })
    }

    fn parse_schematic_head(&mut self) -> Result<(), Error> {
        self.need_left()?;
        if self.need_unquoted_symbol_atom("kicad_sch")? != "kicad_sch" {
            return Err(self.expecting("kicad_sch"));
        }

        if matches!(self.current().kind, TokKind::Left)
            && matches!(
                self.tokens.get(self.idx + 1).map(|token| &token.kind),
                Some(TokKind::Atom(value)) if value == "version"
            )
        {
            self.need_left()?;
            if self.need_unquoted_symbol_atom("version")? != "version" {
                return Err(self.expecting("version"));
            }
            if self.version.is_some() {
                return Err(self.error_here("duplicate version section"));
            }
            self.version = Some(self.parse_i32_atom("version")?);
            self.need_right()?;
        } else {
            self.version = Some(SEXPR_SCHEMATIC_FILE_VERSION);
        }

        if self.version.unwrap_or(SEXPR_SCHEMATIC_FILE_VERSION) < 20210406
            && self.root_uuid.is_none()
        {
            let generated = Uuid::new_v4().to_string();
            self.screen.uuid = Some(generated.clone());
            self.root_uuid = Some(generated);
        }

        self.screen.file_format_version_at_load = self.version;

        let check_future_version = |version: i32| {
            if version > SEXPR_SCHEMATIC_FILE_VERSION {
                Err(self.validation(
                    Some(self.current_span()),
                    format!(
                        "future schematic version `{version}` is newer than supported `{SEXPR_SCHEMATIC_FILE_VERSION}`"
                    ),
                ))
            } else {
                Ok(())
            }
        };

        if self.version.unwrap_or(SEXPR_SCHEMATIC_FILE_VERSION) < VERSION_GENERATOR_VERSION {
            check_future_version(self.version.unwrap_or(SEXPR_SCHEMATIC_FILE_VERSION))?;
        }

        Ok(())
    }

    // upstream: SCH_IO_KICAD_SEXPR::loadHierarchy catches IO_ERROR
    //   per subsheet and keeps the partially parsed screen (items
    //   appended before the exception remain, recursion continues
    //   over parsed sheet items); the root sheet rethrows
    // parity_status: partial
    // local_kind: upstream-native
    // divergence: ki2 lexes the whole file up front, so a lex-phase
    //   error yields no partial screen here (loader falls back to
    //   an empty screen); parser-end fixups still run best-effort
    fn parse_schematic_partial(mut self) -> (Schematic, Option<Error>) {
        let mut error = self.parse_schematic_head().err();
        if error.is_none() {
            error = self.parse_schematic_body().err();
        }
        let version = self.version.unwrap_or(SEXPR_SCHEMATIC_FILE_VERSION);
        self.fixup_legacy_lib_symbol_alternate_body_styles();
        self.update_local_lib_symbol_links();
        self.fixup_embedded_data();
        self.resolve_groups();
        if self.root_uuid.is_none() {
            let generated = Uuid::new_v4().to_string();
            self.screen.uuid = Some(generated.clone());
            self.root_uuid = Some(generated);
        }
        (
            Schematic {
                path: self.path,
                version,
                generator: self.generator.unwrap_or_default(),
                generator_version: self.generator_version,
                root_sheet: RootSheet {
                    uuid: self.root_uuid.clone(),
                },
                screen: self.screen,
            },
            error,
        )
    }

    // upstream: SCH_IO_KICAD_SEXPR_PARSER::ParseLib
    // parity_status: partial
    // local_kind: upstream-native
    // divergence: this currently covers the exercised root-library branches needed by ERC symbol
    // compare, not the broader symbol-library table / editor state KiCad threads around ParseLib
    // local_only_reason: none
    // replaced_by: none
    // remove_when: none
    fn parse_symbol_library(mut self) -> Result<Vec<LibSymbol>, Error> {
        self.need_left()?;
        if self.need_unquoted_symbol_atom("kicad_symbol_lib")? != "kicad_symbol_lib" {
            return Err(self.expecting("kicad_symbol_lib"));
        }

        while !self.at_right() {
            self.need_left()?;
            let head = match &self.current().kind {
                TokKind::Atom(value)
                    if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                {
                    value.clone()
                }
                _ => return Err(self.expecting("version, generator, generator_version, or symbol")),
            };

            match head.as_str() {
                "version" => {
                    let _ = self.need_unquoted_symbol_atom("version")?;
                    self.version = Some(self.parse_i32_atom("version")?);
                    self.need_right()?;
                }
                "generator" => {
                    let _ = self.need_unquoted_symbol_atom("generator")?;
                    self.generator = Some(
                        self.need_symbol_atom("generator")
                            .map_err(|_| self.error_here("Invalid generator"))?,
                    );
                    self.need_right()?;
                }
                "generator_version" => {
                    let _ = self.need_unquoted_symbol_atom("generator_version")?;
                    self.generator_version = Some(
                        self.need_symbol_atom("generator version")
                            .map_err(|_| self.error_here("Invalid generator version"))?,
                    );
                    self.need_right()?;
                }
                "symbol" => {
                    let symbol = self.parse_lib_symbol()?;
                    self.screen.lib_symbols.push(symbol);
                }
                _ => {
                    return Err(self.expecting("version, generator, generator_version, or symbol"));
                }
            }
        }

        self.need_right()?;
        if !matches!(self.current().kind, TokKind::Eof) {
            return Err(self.expecting("end of file"));
        }

        Ok(self.screen.lib_symbols)
    }

    // Upstream parity: local dispatcher analogue for the main body loop inside
    // `SCH_IO_KICAD_SEXPR_PARSER::ParseSchematic()`. This is not a 1:1 KiCad token switch because
    // the Rust tree normalizes some section ownership through local helpers and does not carry the
    // same parser object/screen mutation API, but it preserves the owning section-dispatch
    // boundary where top-level schematic items are constructed during parse rather than in a later
    // semantic pass. Remaining divergence is narrower branch-level exactness in specific child
    // routines, not the broad dispatch ownership.
    fn parse_schematic_body(&mut self) -> Result<(), Error> {
        while !self.at_right() {
            self.need_left()?;
            let head = match &self.current().kind {
                TokKind::Atom(value) if matches!(self.current().atom_class, Some(AtomClass::Symbol)) => {
                    value.clone()
                }
                _ => {
                    return Err(self.expecting(
                        "bitmap, bus, bus_alias, bus_entry, class_label, embedded_files, global_label, hierarchical_label, junction, label, line, no_connect, page, paper, rule_area, sheet, symbol, symbol_instances, text, title_block",
                    ))
                }
            };
            let mut effective_head = head.as_str();

            if effective_head == "page"
                && self
                    .require_known_version()
                    .unwrap_or(SEXPR_SCHEMATIC_FILE_VERSION)
                    <= VERSION_PAGE_RENAMED_TO_PAPER
            {
                effective_head = "paper";
            }
            #[allow(unused_assignments)]
            let mut section_consumed_right = false;

            match effective_head {
                "generator" => {
                    let _ = self.need_unquoted_symbol_atom("generator")?;
                    self.generator = Some(self.need_symbol_atom("symbol")?);
                    self.need_right()?;
                    section_consumed_right = true;
                }
                "host" => {
                    let _ = self.need_unquoted_symbol_atom("host")?;
                    let _ = self.need_symbol_atom("symbol")?;
                    if self.require_known_version()? < 20200827 {
                        let _ = self.need_symbol_atom("symbol")?;
                    }
                    self.need_right()?;
                    section_consumed_right = true;
                }
                "generator_version" => {
                    let _ = self.need_unquoted_symbol_atom("generator_version")?;
                    match &self.current().kind {
                        TokKind::Right => {
                            self.generator_version = Some(String::new());
                        }
                        TokKind::Atom(value) => {
                            self.generator_version = Some(value.clone());
                            self.idx += 1;
                        }
                        _ => {
                            self.generator_version = Some(String::new());
                            self.idx += 1;
                        }
                    }
                    self.need_right()?;
                    if self.version.unwrap_or(SEXPR_SCHEMATIC_FILE_VERSION)
                        > SEXPR_SCHEMATIC_FILE_VERSION
                    {
                        return Err(self.validation(
                            Some(self.current_span()),
                            format!(
                                "future schematic version `{}` is newer than supported `{SEXPR_SCHEMATIC_FILE_VERSION}`",
                                self.version.unwrap_or(SEXPR_SCHEMATIC_FILE_VERSION)
                            ),
                        ));
                    }
                    section_consumed_right = true;
                }
                "uuid" => {
                    let _ = self.need_unquoted_symbol_atom("uuid")?;
                    let uuid = self.parse_kiid()?;
                    self.screen.uuid = Some(uuid.clone());
                    self.root_uuid = Some(uuid);
                    self.need_right()?;
                    section_consumed_right = true;
                }
                "paper" => {
                    let _ = self.need_unquoted_symbol_atom("paper")?;
                    self.screen.paper = Some(self.parse_page_info()?);
                    section_consumed_right = true;
                }
                "page" => {
                    let _ = self.need_unquoted_symbol_atom("page")?;
                    let page = self.need_symbol_or_number_atom("page number")?;
                    let sheet = self.need_symbol_or_number_atom("page sheet")?;
                    self.screen.page = Some(Page { page, sheet });
                    self.need_right()?;
                    section_consumed_right = true;
                }
                "title_block" => {
                    self.parse_title_block()?;
                    section_consumed_right = true;
                }
                "embedded_fonts" => {
                    let _ = self.need_unquoted_symbol_atom("embedded_fonts")?;
                    self.screen.embedded_fonts = Some(self.parse_bool_atom("embedded_fonts")?);
                    self.need_right()?;
                    section_consumed_right = true;
                }
                "embedded_files" => {
                    let block_depth = self.current_nesting_depth();
                    match self.parse_embedded_files() {
                        Ok(files) => {
                            self.screen.embedded_files.extend(files);
                        }
                        Err(err) => {
                            self.screen.parse_warnings.push(err.to_string());
                            self.skip_to_block_right(block_depth);
                            self.need_right()?;
                        }
                    }
                    section_consumed_right = true;
                }
                "lib_symbols" => {
                    self.parse_sch_lib_symbols()?;
                    section_consumed_right = true;
                }
                "bus_alias" => {
                    self.parse_bus_alias()?;
                    section_consumed_right = true;
                }
                "symbol" => {
                    let symbol = self.parse_schematic_symbol()?;
                    self.screen.items.push(SchItem::Symbol(symbol));
                    section_consumed_right = true;
                }
                "sheet" => {
                    let sheet = self.parse_sch_sheet()?;
                    self.screen.items.push(SchItem::Sheet(sheet));
                    section_consumed_right = true;
                }
                "junction" => {
                    let junction = self.parse_junction()?;
                    self.screen.items.push(SchItem::Junction(junction));
                    section_consumed_right = true;
                }
                "no_connect" => {
                    let no_connect = self.parse_no_connect()?;
                    self.screen.items.push(SchItem::NoConnect(no_connect));
                    section_consumed_right = true;
                }
                "bus_entry" => {
                    let bus_entry = self.parse_bus_entry()?;
                    self.screen.items.push(SchItem::BusEntry(bus_entry));
                    section_consumed_right = true;
                }
                "wire" => {
                    let wire = self.parse_sch_line()?;
                    self.screen.items.push(SchItem::Wire(wire));
                    section_consumed_right = true;
                }
                "bus" => {
                    let bus = self.parse_sch_line()?;
                    self.screen.items.push(SchItem::Bus(bus));
                    section_consumed_right = true;
                }
                "polyline" => {
                    let shape = self.parse_sch_polyline()?;
                    if shape.points.len() < 2 {
                        return Err(self.error_here("Schematic polyline has too few points"));
                    }
                    if shape.points.len() == 2 {
                        let mut line = Line::new(LineKind::Polyline);
                        line.points = shape.points;
                        line.has_stroke = shape.has_stroke;
                        line.stroke = shape.stroke;
                        line.uuid = shape.uuid;
                        self.screen.items.push(SchItem::Polyline(line));
                    } else {
                        self.screen.items.push(SchItem::Shape(shape));
                    }
                    section_consumed_right = true;
                }
                "label" | "global_label" | "hierarchical_label" | "directive_label"
                | "netclass_flag" | "text" => {
                    let item = self.parse_sch_text()?;
                    self.screen.items.push(item);
                    section_consumed_right = true;
                }
                "text_box" => {
                    let text_box = self.parse_sch_text_box()?;
                    self.screen.items.push(SchItem::TextBox(text_box));
                    section_consumed_right = true;
                }
                "table" => {
                    let table = self.parse_sch_table()?;
                    self.screen.items.push(SchItem::Table(table));
                    section_consumed_right = true;
                }
                "image" => {
                    let image = self.parse_sch_image()?;
                    self.screen.items.push(SchItem::Image(image));
                    section_consumed_right = true;
                }
                "arc" => {
                    let shape = self.parse_sch_arc()?;
                    self.screen.items.push(SchItem::Shape(shape));
                    section_consumed_right = true;
                }
                "circle" => {
                    let shape = self.parse_sch_circle()?;
                    self.screen.items.push(SchItem::Shape(shape));
                    section_consumed_right = true;
                }
                "rectangle" => {
                    let shape = self.parse_sch_rectangle()?;
                    self.screen.items.push(SchItem::Shape(shape));
                    section_consumed_right = true;
                }
                "bezier" => {
                    let shape = self.parse_sch_bezier()?;
                    self.screen.items.push(SchItem::Shape(shape));
                    section_consumed_right = true;
                }
                "rule_area" => {
                    let shape = self.parse_sch_rule_area()?;
                    self.screen.items.push(SchItem::Shape(shape));
                    section_consumed_right = true;
                }
                "sheet_instances" => {
                    self.parse_sch_sheet_instances()?;
                    section_consumed_right = true;
                }
                "symbol_instances" => {
                    self.parse_sch_symbol_instances()?;
                    section_consumed_right = true;
                }
                "group" => {
                    self.parse_group()?;
                    section_consumed_right = true;
                }
                _ => {
                    return Err(self.expecting(
                        "bitmap, bus, bus_alias, bus_entry, class_label, embedded_files, global_label, hierarchical_label, junction, label, line, no_connect, page, paper, rule_area, sheet, symbol, symbol_instances, text, title_block",
                    ));
                }
            }
            if !section_consumed_right {
                self.need_right()?;
            }
        }

        Ok(())
    }

    fn parse_title_block(&mut self) -> Result<(), Error> {
        let _ = self.need_unquoted_symbol_atom("title_block")?;
        let mut title_block = TitleBlock::default();
        while !self.at_right() {
            self.need_left()?;
            let head = match &self.current().kind {
                TokKind::Atom(value)
                    if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                {
                    value.clone()
                }
                _ => return Err(self.expecting("title, date, rev, company, or comment")),
            };
            match head.as_str() {
                "title" => {
                    let _ = self.need_unquoted_symbol_atom("title")?;
                    title_block.title = Some(match &self.current().kind {
                        TokKind::Atom(value) => {
                            let out = value.clone();
                            self.idx += 1;
                            out
                        }
                        _ => return Err(self.error_here("missing title")),
                    })
                }
                "date" => {
                    let _ = self.need_unquoted_symbol_atom("date")?;
                    title_block.date = Some(match &self.current().kind {
                        TokKind::Atom(value) => {
                            let out = value.clone();
                            self.idx += 1;
                            out
                        }
                        _ => return Err(self.error_here("missing date")),
                    })
                }
                "rev" => {
                    let _ = self.need_unquoted_symbol_atom("rev")?;
                    title_block.revision = Some(match &self.current().kind {
                        TokKind::Atom(value) => {
                            let out = value.clone();
                            self.idx += 1;
                            out
                        }
                        _ => return Err(self.error_here("missing rev")),
                    })
                }
                "company" => {
                    let _ = self.need_unquoted_symbol_atom("company")?;
                    title_block.company = Some(match &self.current().kind {
                        TokKind::Atom(value) => {
                            let out = value.clone();
                            self.idx += 1;
                            out
                        }
                        _ => return Err(self.error_here("missing company")),
                    })
                }
                "comment" => {
                    let _ = self.need_unquoted_symbol_atom("comment")?;
                    let index_span = self.current_span();
                    let idx = self.parse_i32_atom("comment index")?;
                    let value = match &self.current().kind {
                        TokKind::Atom(value) => {
                            let out = value.clone();
                            self.idx += 1;
                            out
                        }
                        _ => return Err(self.error_here("missing comment value")),
                    };

                    let comment_number = match idx {
                        1 => 1,
                        2 => 2,
                        3 => 3,
                        4 => 4,
                        5 => 5,
                        6 => 6,
                        7 => 7,
                        8 => 8,
                        9 => 9,
                        _ => {
                            return Err(self.validation(
                                Some(index_span),
                                "Invalid title block comment number",
                            ));
                        }
                    };
                    title_block.comments[comment_number as usize - 1] = Some(value);
                }
                _ => return Err(self.expecting("title, date, rev, company, or comment")),
            }
            self.need_right()?;
        }
        self.screen.title_block = Some(title_block);
        self.need_right()?;
        Ok(())
    }

    fn parse_sch_lib_symbols(&mut self) -> Result<(), Error> {
        let _ = self.need_unquoted_symbol_atom("lib_symbols")?;
        while !self.at_right() {
            self.need_left()?;
            let head = match &self.current().kind {
                TokKind::Atom(value)
                    if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                {
                    value.clone()
                }
                _ => return Err(self.expecting("symbol")),
            };
            if head != "symbol" {
                return Err(self.expecting("symbol"));
            }
            let symbol = self.parse_lib_symbol()?;
            self.screen.lib_symbols.push(symbol);
        }
        self.need_right()?;
        Ok(())
    }

    fn parse_body_styles(&mut self, symbol: &mut LibSymbol) -> Result<(), Error> {
        let _ = self.need_unquoted_symbol_atom("body_styles")?;
        symbol.body_styles_specified = true;
        while !self.at_right() {
            if self.at_unquoted_symbol_with("demorgan") {
                let _ = self.need_unquoted_symbol_atom("demorgan")?;
                symbol.has_demorgan = true;
            } else {
                symbol.body_style_names.push(
                    self.need_symbol_atom("property value")
                        .map_err(|_| self.error_here("Invalid property value"))?,
                );
            }
        }

        self.need_right()?;
        Ok(())
    }

    fn parse_pin_names(&mut self, symbol: &mut LibSymbol) -> Result<(), Error> {
        let _ = self.need_unquoted_symbol_atom("pin_names")?;
        while !self.at_right() {
            if self.at_unquoted_symbol_with("hide") {
                let _ = self.need_unquoted_symbol_atom("hide")?;
                symbol.show_pin_names = false;
                continue;
            }

            self.need_left()?;
            let head = match &self.current().kind {
                TokKind::Atom(value)
                    if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                {
                    value.clone()
                }
                _ => return Err(self.expecting("offset or hide")),
            };
            match head.as_str() {
                "offset" => {
                    let _ = self.need_unquoted_symbol_atom("offset")?;
                    symbol.pin_name_offset =
                        Some(self.parse_internal_units_atom("pin name offset")?);
                    self.need_right()?;
                }
                "hide" => {
                    let _ = self.need_unquoted_symbol_atom("hide")?;
                    symbol.show_pin_names = !self.parse_bool_atom("hide")?;
                    self.need_right()?;
                }
                _ => return Err(self.expecting("offset or hide")),
            }
        }

        self.need_right()?;
        Ok(())
    }

    fn parse_pin_numbers(&mut self, symbol: &mut LibSymbol) -> Result<(), Error> {
        let _ = self.need_unquoted_symbol_atom("pin_numbers")?;
        while !self.at_right() {
            if self.at_unquoted_symbol_with("hide") {
                let _ = self.need_unquoted_symbol_atom("hide")?;
                symbol.show_pin_numbers = false;
                continue;
            }

            self.need_left()?;
            let head = match &self.current().kind {
                TokKind::Atom(value)
                    if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                {
                    value.clone()
                }
                _ => return Err(self.expecting("hide")),
            };
            match head.as_str() {
                "hide" => {
                    let _ = self.need_unquoted_symbol_atom("hide")?;
                    symbol.show_pin_numbers = !self.parse_bool_atom("hide")?;
                    self.need_right()?;
                }
                _ => return Err(self.expecting("hide")),
            }
        }

        self.need_right()?;
        Ok(())
    }

    fn parse_symbol_draw_item(&mut self) -> Result<LibDrawItem, Error> {
        let head = match &self.current().kind {
            TokKind::Atom(value)
                if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
            {
                value.clone()
            }
            _ => {
                return Err(
                    self.expecting("arc, bezier, circle, pin, polyline, rectangle, or text")
                );
            }
        };
        match head.as_str() {
            "arc" => self.parse_symbol_arc(),
            "bezier" => self.parse_symbol_bezier(),
            "circle" => self.parse_symbol_circle(),
            "pin" => self.parse_symbol_pin(),
            "polyline" => self.parse_symbol_polyline(),
            "rectangle" => self.parse_symbol_rectangle(),
            "text" => self.parse_symbol_text(),
            "text_box" => self.parse_symbol_text_box(),
            _ => Err(self.expecting("arc, bezier, circle, pin, polyline, rectangle, or text")),
        }
    }

    // upstream: SCH_IO_KICAD_SEXPR_PARSER::parseLibSymbol
    // parity_status: partial
    // local_kind: upstream-native
    // divergence: still lacks some final legacy/version acceptance polish outside the exercised
    // local-lib symbol branches; common-unit child symbols like `*_0_1` now normalize onto the
    // materialized unit slot instead of panicking
    // local_only_reason: none
    // replaced_by: none
    // remove_when: none
    fn parse_lib_symbol(&mut self) -> Result<LibSymbol, Error> {
        let _ = self.need_unquoted_symbol_atom("symbol")?;
        let raw_name = self
            .need_symbol_atom("lib symbol name")
            .map_err(|_| self.error_here("Invalid symbol name"))?;
        let lib_id = raw_name.replace("{slash}", "/");

        if let Some(ch) = Self::find_invalid_lib_id_char(&lib_id) {
            return Err(
                self.error_here(format!("Symbol {lib_id} contains invalid character '{ch}'"))
            );
        }

        if !Self::is_valid_lib_id_shape(&lib_id) {
            return Err(self.error_here("Invalid library identifier"));
        }

        let mut symbol = LibSymbol::new(lib_id.clone());
        self.lib_next_field_ordinal = symbol.next_field_ordinal();
        let ensure_unit_index = |symbol: &mut LibSymbol,
                                 name: String,
                                 unit_number: i32,
                                 body_style: i32| {
            let materialized_unit_number = unit_number.max(1);
            let materialized_body_style = body_style.max(1);
            let unit_count = unit_number.max(1);
            let body_style_count = body_style.max(1);

            for current_unit in 1..=unit_count {
                for current_body_style in 1..=body_style_count {
                    if symbol.units.iter().any(|existing| {
                        existing.unit_number == current_unit
                            && existing.body_style == current_body_style
                    }) {
                        continue;
                    }

                    let unit_name = symbol
                        .units
                        .iter()
                        .find(|existing| existing.unit_number == current_unit)
                        .and_then(|existing| existing.unit_name.clone());

                    symbol.units.push(LibSymbolUnit {
                        name: format!("{}_{}_{}", symbol.name, current_unit, current_body_style),
                        unit_number: current_unit,
                        body_style: current_body_style,
                        unit_name,
                        draw_item_kinds: Vec::new(),
                        draw_items: Vec::new(),
                    });
                }
            }

            symbol
                .units
                .sort_by_key(|unit| (unit.unit_number, unit.body_style));

            let index = symbol
                .units
                .iter()
                .position(|existing| {
                    existing.unit_number == materialized_unit_number
                        && existing.body_style == materialized_body_style
                })
                .expect("materialized lib symbol unit must exist");
            symbol.units[index].name = name;
            index
        };

        while !self.at_right() {
            self.need_left()?;
            let branch = match &self.current().kind {
                TokKind::Atom(value)
                    if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                {
                    value.clone()
                }
                _ => {
                    return Err(self.expecting(
                        "pin_names, pin_numbers, arc, bezier, circle, pin, polyline, rectangle, or text",
                    ))
                }
            };
            match branch.as_str() {
                "power" => {
                    let _ = self.need_unquoted_symbol_atom("power")?;
                    symbol.power = true;
                    if !self.at_right() {
                        match self.need_unquoted_symbol_atom("global or local")?.as_str() {
                            "local" => symbol.local_power = true,
                            "global" => symbol.local_power = false,
                            _ => return Err(self.expecting("global or local")),
                        }
                    }
                    self.need_right()?;
                }
                "body_styles" => {
                    self.parse_body_styles(&mut symbol)?;
                }
                "pin_names" => {
                    self.parse_pin_names(&mut symbol)?;
                }
                "pin_numbers" => {
                    self.parse_pin_numbers(&mut symbol)?;
                }
                "exclude_from_sim" => {
                    let _ = self.need_unquoted_symbol_atom("exclude_from_sim")?;
                    symbol.excluded_from_sim = self.parse_bool_atom("exclude_from_sim")?;
                    self.need_right()?;
                }
                "in_bom" => {
                    let _ = self.need_unquoted_symbol_atom("in_bom")?;
                    symbol.in_bom = self.parse_bool_atom("in_bom")?;
                    self.need_right()?;
                }
                "on_board" => {
                    let _ = self.need_unquoted_symbol_atom("on_board")?;
                    symbol.on_board = self.parse_bool_atom("on_board")?;
                    self.need_right()?;
                }
                "in_pos_files" => {
                    let _ = self.need_unquoted_symbol_atom("in_pos_files")?;
                    symbol.in_pos_files = self.parse_bool_atom("in_pos_files")?;
                    self.need_right()?;
                }
                "duplicate_pin_numbers_are_jumpers" => {
                    let _ = self.need_unquoted_symbol_atom("duplicate_pin_numbers_are_jumpers")?;
                    symbol.duplicate_pin_numbers_are_jumpers =
                        self.parse_bool_atom("duplicate_pin_numbers_are_jumpers")?;
                    self.need_right()?;
                }
                "jumper_pin_groups" => {
                    let _ = self.need_unquoted_symbol_atom("jumper_pin_groups")?;
                    let mut current_group: Option<BTreeSet<String>> = None;

                    while current_group.is_some() || !self.at_right() {
                        match &self.current().kind {
                            TokKind::Left => {
                                self.need_left()?;
                                current_group = Some(BTreeSet::new());
                            }
                            TokKind::Atom(_)
                                if matches!(
                                    self.current().atom_class,
                                    Some(AtomClass::Symbol | AtomClass::Quoted | AtomClass::Number)
                                ) =>
                            {
                                let group = current_group
                                    .as_mut()
                                    .ok_or_else(|| self.expecting("list of pin names"))?;
                                group.insert(self.need_dsn_string_atom("list of pin names")?);
                            }
                            TokKind::Right => {
                                self.need_right()?;
                                if let Some(group) = current_group.take() {
                                    symbol.jumper_pin_groups.push(group);
                                }
                            }
                            _ => return Err(self.expecting("list of pin names")),
                        }
                    }
                    self.need_right()?;
                }
                "property" => {
                    self.parse_lib_property(&mut symbol)?;
                }
                "extends" => {
                    let _ = self.need_unquoted_symbol_atom("extends")?;
                    symbol.extends = Some(
                        self.need_symbol_atom("parent symbol name")
                            .map_err(|_| self.error_here("Invalid parent symbol name"))?
                            .replace("{slash}", "/"),
                    );
                    self.need_right()?;
                }
                "symbol" => {
                    let _ = self.need_unquoted_symbol_atom("symbol")?;
                    let unit_name_raw = self
                        .need_symbol_atom("symbol unit name")
                        .map_err(|_| self.error_here("Invalid symbol unit name"))?;
                    let unit_full_name = unit_name_raw.replace("{slash}", "/");

                    if !unit_full_name.starts_with(&symbol.name) {
                        return Err(self.error_here(format!(
                            "Invalid symbol unit name prefix {unit_full_name}"
                        )));
                    }

                    let suffix = unit_full_name
                        .strip_prefix(&symbol.name)
                        .map(|rest| rest.chars().skip(1).collect::<String>())
                        .ok_or_else(|| {
                            self.error_here(format!(
                                "Invalid symbol unit name prefix {unit_full_name}"
                            ))
                        })?;
                    let parts: Vec<_> = suffix.split('_').filter(|part| !part.is_empty()).collect();

                    if parts.len() != 2 {
                        return Err(
                            self.error_here(format!("Invalid symbol unit name suffix {suffix}"))
                        );
                    }

                    let unit_number = parts[0]
                        .parse::<i32>()
                        .map_err(|_| {
                            self.error_here(format!("Invalid symbol unit number {suffix}"))
                        })?;
                    let body_style = parts[1]
                        .parse::<i32>()
                        .map_err(|_| {
                            self.error_here(format!("Invalid symbol body style number {suffix}"))
                        })?;

                    let unit_name = unit_full_name;
                    ensure_unit_index(&mut symbol, unit_name.clone(), unit_number, body_style);
                    self.lib_unit = unit_number;
                    self.lib_body_style = body_style;

                    while !self.at_right() {
                        self.need_left()?;
                        if self.at_unquoted_symbol_with("unit_name") {
                            let _ = self.need_unquoted_symbol_atom("unit_name")?;
                            let token = self.current().clone();

                            if let TokKind::Atom(value) = token.kind {
                                if matches!(
                                    token.atom_class,
                                    Some(AtomClass::Symbol | AtomClass::Quoted)
                                ) {
                                    self.idx += 1;

                                    for unit in &mut symbol.units {
                                        if unit.unit_number == unit_number {
                                            unit.unit_name = Some(value.clone());
                                        }
                                    }
                                }
                            }
                            self.need_right()?;
                        } else {
                            let item = self.parse_symbol_draw_item()?;
                            let unit_name = format!(
                                "{}_{}_{}",
                                symbol.name, item.unit_number, item.body_style
                            );
                            let unit_index = ensure_unit_index(
                                &mut symbol,
                                unit_name,
                                item.unit_number,
                                item.body_style,
                            );
                            symbol.units[unit_index]
                                .draw_item_kinds
                                .push(item.kind.clone());
                            symbol.units[unit_index].draw_items.push(item);
                        }
                    }
                    self.need_right()?;
                    self.lib_unit = 1;
                    self.lib_body_style = 1;
                }
                "arc" | "bezier" | "circle" | "pin" | "polyline" | "rectangle" | "text"
                | "text_box" => {
                    let item = self.parse_symbol_draw_item()?;
                    let unit_name =
                        format!("{}_{}_{}", symbol.name, item.unit_number, item.body_style);
                    let unit_index =
                        ensure_unit_index(&mut symbol, unit_name, item.unit_number, item.body_style);
                    symbol.units[unit_index]
                        .draw_item_kinds
                        .push(item.kind.clone());
                    symbol.units[unit_index].draw_items.push(item);
                }
                "embedded_fonts" => {
                    let _ = self.need_unquoted_symbol_atom("embedded_fonts")?;
                    symbol.embedded_fonts = Some(self.parse_bool_atom("embedded_fonts")?);
                    self.need_right()?;
                }
                "embedded_files" => {
                    let block_depth = self.current_nesting_depth();
                    match self.parse_embedded_files() {
                        Ok(files) => {
                            symbol.embedded_files.extend(files);
                        }
                        Err(err) => {
                            self.screen.parse_warnings.push(err.to_string());
                            self.skip_to_block_right(block_depth);
                            self.need_right()?;
                        }
                    }
                }
                _ => {
                    return Err(self.expecting(
                        "pin_names, pin_numbers, arc, bezier, circle, pin, polyline, rectangle, or text",
                    ))
                }
            }
        }

        if self.version.unwrap_or(SEXPR_SCHEMATIC_FILE_VERSION) < VERSION_CUSTOM_BODY_STYLES {
            symbol.has_demorgan = symbol.has_legacy_alternate_body_style();
        }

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
        self.need_right()?;
        Ok(symbol)
    }

    fn parse_embedded_files(&mut self) -> Result<Vec<EmbeddedFile>, Error> {
        let _ = self.need_unquoted_symbol_atom("embedded_files")?;
        let mut files = Vec::new();

        while !self.at_right() {
            self.need_left()?;
            let head = match &self.current().kind {
                TokKind::Atom(value)
                    if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                {
                    value.clone()
                }
                _ => return Err(self.expecting("file")),
            };
            if head != "file" {
                return Err(self.expecting("file"));
            }
            let _ = self.need_unquoted_symbol_atom("file")?;
            let mut file: Option<EmbeddedFile> = None;

            while !self.at_right() {
                self.need_left()?;
                let head = match &self.current().kind {
                    TokKind::Atom(value)
                        if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                    {
                        value.clone()
                    }
                    _ => return Err(self.expecting("checksum, data or name")),
                };
                match head.as_str() {
                    "name" => {
                        let _ = self.need_unquoted_symbol_atom("name")?;
                        let name = self.need_symbol_or_number_atom("name")?;
                        file = Some(EmbeddedFile {
                            name: Some(name),
                            checksum: None,
                            file_type: None,
                            data: None,
                        });
                    }
                    "checksum" => {
                        let _ = self.need_unquoted_symbol_atom("checksum")?;
                        let file = file.as_mut().ok_or_else(|| self.expecting("name"))?;
                        file.checksum = Some(self.need_symbol_or_number_atom("checksum data")?);
                    }
                    "type" => {
                        let _ = self.need_unquoted_symbol_atom("type")?;
                        let file = file.as_mut().ok_or_else(|| self.expecting("name"))?;
                        file.file_type = Some(
                            match self
                                .need_unquoted_symbol_atom(
                                    "datasheet, font, model, worksheet or other",
                                )?
                                .as_str()
                            {
                                "datasheet" => EmbeddedFileType::Datasheet,
                                "font" => EmbeddedFileType::Font,
                                "model" => EmbeddedFileType::Model,
                                "worksheet" => EmbeddedFileType::Worksheet,
                                "other" => EmbeddedFileType::Other,
                                _ => {
                                    return Err(self
                                        .expecting("datasheet, font, model, worksheet or other"));
                                }
                            },
                        );
                    }
                    "data" => {
                        let _ = self.need_unquoted_symbol_atom("data")?;
                        let file = file.as_mut().ok_or_else(|| self.expecting("name"))?;
                        if self.at_right() {
                            self.need_right()?;
                            continue;
                        }
                        let bar = self.need_unquoted_symbol_atom("|")?;
                        if bar != "|" {
                            return Err(self.expecting("|"));
                        }
                        let data_start = self.current().span.start;

                        while !self.at_unquoted_symbol_with("|") {
                            if matches!(self.current().kind, TokKind::Eof) {
                                return Err(self.expecting("|"));
                            }

                            self.idx += 1;
                        }

                        let encoded =
                            self.source[data_start..self.current().span.start].to_string();
                        let bar = self.need_unquoted_symbol_atom("|")?;
                        if bar != "|" {
                            return Err(self.expecting("|"));
                        }
                        file.data = Some(encoded);
                    }
                    _ => return Err(self.expecting("checksum, data or name")),
                }
                self.need_right()?;
            }

            self.need_right()?;
            if let Some(file) = file.take() {
                files.push(file);
            }
        }

        self.need_right()?;
        Ok(files)
    }

    fn parse_symbol_arc(&mut self) -> Result<LibDrawItem, Error> {
        let _ = self.need_unquoted_symbol_atom("arc")?;
        let mut is_private = false;
        if self.at_unquoted_symbol_with("private") {
            let _ = self.need_unquoted_symbol_atom("private")?;
            is_private = true;
        }
        let mut item = LibDrawItem::new("arc", self.lib_unit, self.lib_body_style);
        item.is_private = is_private;
        let mut start_point = item.points[0];
        let mut mid_point = item.points[1];
        let mut end_point = item.points[2];
        let mut arc_center = item.arc_center;
        let mut radius = item.radius;
        let mut arc_start_angle = item.arc_start_angle;
        let mut arc_end_angle = item.arc_end_angle;
        let mut saw_start = false;
        let mut saw_mid = false;
        let mut saw_angles = false;

        while !self.at_right() {
            self.need_left()?;
            let head = match &self.current().kind {
                TokKind::Atom(value)
                    if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                {
                    value.clone()
                }
                _ => return Err(self.expecting("start, mid, end, radius, stroke, or fill")),
            };
            match head.as_str() {
                "start" => {
                    let _ = self.need_unquoted_symbol_atom("start")?;
                    start_point = self.parse_xy2_lib("arc start")?;
                    saw_start = true;
                    self.need_right()?;
                }
                "mid" => {
                    let _ = self.need_unquoted_symbol_atom("mid")?;
                    mid_point = self.parse_xy2_lib("arc mid")?;
                    saw_mid = true;
                    self.need_right()?;
                }
                "end" => {
                    let _ = self.need_unquoted_symbol_atom("end")?;
                    end_point = self.parse_xy2_lib("arc end")?;
                    self.need_right()?;
                }
                "radius" => {
                    let _ = self.need_unquoted_symbol_atom("radius")?;
                    while !self.at_right() {
                        self.need_left()?;
                        match self
                            .need_unquoted_symbol_atom("at, length, or angles")?
                            .as_str()
                        {
                            "at" => {
                                arc_center = Some(self.parse_xy2_lib("arc center")?);
                                self.need_right()?;
                            }
                            "length" => {
                                radius = Some(self.parse_internal_units_atom("radius length")?);
                                self.need_right()?;
                            }
                            "angles" => {
                                arc_start_angle = Some(self.parse_f64_atom("start radius angle")?);
                                arc_end_angle = Some(self.parse_f64_atom("end radius angle")?);
                                saw_angles = true;
                                self.need_right()?;
                            }
                            _ => return Err(self.expecting("at, length, or angles")),
                        }
                    }
                    self.need_right()?;
                }
                "stroke" => {
                    let _ = self.need_unquoted_symbol_atom("stroke")?;
                    item.stroke = Some(self.parse_stroke()?);
                }
                "fill" => {
                    let _ = self.need_unquoted_symbol_atom("fill")?;
                    item.fill = Some(self.parse_fill()?);
                }
                _ => return Err(self.expecting("start, mid, end, radius, stroke, or fill")),
            }
        }

        if saw_mid {
            let mut arc_points = [start_point, mid_point, end_point];
            crate::model::normalize_arc_winding(&mut arc_points);
            [start_point, mid_point, end_point] = arc_points;
            item.points = vec![start_point, mid_point, end_point];
            item.arc_center = None;
            item.radius = None;
            item.arc_start_angle = None;
            item.arc_end_angle = None;
            // upstream: parseSymbolArc() — for m_requiredVersion <= 20230121,
            //   arcs sweeping >180deg are swapped to their complement and
            //   exactly-180deg arcs get a 179.5deg-recomputed center
            if self.version.unwrap_or(0) <= 20230121 {
                if let Some((new_start, new_end, new_center)) =
                    crate::screen_rtree::legacy_library_arc_adjustment_mm(
                        start_point,
                        mid_point,
                        end_point,
                    )
                {
                    item.points = vec![new_start, new_end];
                    item.arc_center = Some(new_center);
                }
            }
        } else if saw_angles {
            item.points = vec![end_point, start_point];
            item.arc_center = arc_center;
            item.radius = radius;
            item.arc_start_angle = arc_start_angle;
            item.arc_end_angle = arc_end_angle;
        } else {
            item.points = vec![start_point, end_point];
            item.arc_center = arc_center;
            item.radius = radius;
            item.arc_start_angle = arc_start_angle;
            item.arc_end_angle = arc_end_angle;
        }

        if saw_mid && (!saw_start || item.points.len() < 3) {
            // keep defaults when an explicit midpoint path only partially specifies endpoints
        } else if !saw_mid && !saw_angles {
            // keep upstream-shaped two-point fallback when neither midpoint nor legacy angles were given
        }

        self.need_right()?;
        Ok(item)
    }

    fn parse_symbol_bezier(&mut self) -> Result<LibDrawItem, Error> {
        let _ = self.need_unquoted_symbol_atom("bezier")?;
        let mut is_private = false;
        if self.at_unquoted_symbol_with("private") {
            let _ = self.need_unquoted_symbol_atom("private")?;
            is_private = true;
        }
        let mut item = LibDrawItem::new("bezier", self.lib_unit, self.lib_body_style);
        item.is_private = is_private;
        let mut points = item.points.clone();

        while !self.at_right() {
            self.need_left()?;
            let head = match &self.current().kind {
                TokKind::Atom(value)
                    if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                {
                    value.clone()
                }
                _ => return Err(self.expecting("pts, stroke, or fill")),
            };
            match head.as_str() {
                "pts" => {
                    let _ = self.need_unquoted_symbol_atom("pts")?;
                    points.clear();
                    while !self.at_right() {
                        self.need_left()?;
                        let head = match &self.current().kind {
                            TokKind::Atom(value)
                                if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                            {
                                value.clone()
                            }
                            _ => return Err(self.expecting("xy")),
                        };
                        if head != "xy" {
                            return Err(self.expecting("xy"));
                        }
                        let _ = self.need_unquoted_symbol_atom("xy")?;
                        if points.len() >= 4 {
                            return Err(self.error_here("unexpected control point"));
                        }
                        points.push(self.parse_xy2_lib("bezier point")?);
                        self.need_right()?;
                    }
                    self.need_right()?;
                }
                "stroke" => {
                    let _ = self.need_unquoted_symbol_atom("stroke")?;
                    item.stroke = Some(self.parse_stroke()?);
                }
                "fill" => {
                    let _ = self.need_unquoted_symbol_atom("fill")?;
                    item.fill = Some(self.parse_fill()?);
                }
                _ => return Err(self.expecting("pts, stroke, or fill")),
            }
        }

        item.points = points;
        self.need_right()?;
        Ok(item)
    }

    fn parse_symbol_circle(&mut self) -> Result<LibDrawItem, Error> {
        let _ = self.need_unquoted_symbol_atom("circle")?;
        let mut is_private = false;
        if self.at_unquoted_symbol_with("private") {
            let _ = self.need_unquoted_symbol_atom("private")?;
            is_private = true;
        }
        let mut item = LibDrawItem::new("circle", self.lib_unit, self.lib_body_style);
        item.is_private = is_private;
        let mut center = item.points[0];
        let mut radius = item.radius.unwrap_or(1.0);

        while !self.at_right() {
            self.need_left()?;
            let head = match &self.current().kind {
                TokKind::Atom(value)
                    if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                {
                    value.clone()
                }
                _ => return Err(self.expecting("center, radius, stroke, or fill")),
            };
            match head.as_str() {
                "center" => {
                    let _ = self.need_unquoted_symbol_atom("center")?;
                    center = self.parse_xy2_lib("circle center")?;
                    self.need_right()?;
                }
                "radius" => {
                    let _ = self.need_unquoted_symbol_atom("radius")?;
                    radius = self.parse_internal_units_atom("radius length")?;
                    self.need_right()?;
                }
                "stroke" => {
                    let _ = self.need_unquoted_symbol_atom("stroke")?;
                    item.stroke = Some(self.parse_stroke()?);
                }
                "fill" => {
                    let _ = self.need_unquoted_symbol_atom("fill")?;
                    item.fill = Some(self.parse_fill()?);
                }
                _ => return Err(self.expecting("center, radius, stroke, or fill")),
            }
        }

        item.points[0] = center;
        item.radius = Some(radius);
        self.need_right()?;
        Ok(item)
    }

    fn parse_symbol_polyline(&mut self) -> Result<LibDrawItem, Error> {
        let _ = self.need_unquoted_symbol_atom("polyline")?;
        let mut is_private = false;
        if self.at_unquoted_symbol_with("private") {
            let _ = self.need_unquoted_symbol_atom("private")?;
            is_private = true;
        }
        let mut item = LibDrawItem::new("polyline", self.lib_unit, self.lib_body_style);
        item.is_private = is_private;
        let mut points = item.points.clone();

        while !self.at_right() {
            self.need_left()?;
            let head = match &self.current().kind {
                TokKind::Atom(value)
                    if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                {
                    value.clone()
                }
                _ => return Err(self.expecting("pts, stroke, or fill")),
            };
            match head.as_str() {
                "pts" => {
                    let _ = self.need_unquoted_symbol_atom("pts")?;
                    points.clear();
                    while !self.at_right() {
                        self.need_left()?;
                        let head = match &self.current().kind {
                            TokKind::Atom(value)
                                if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                            {
                                value.clone()
                            }
                            _ => return Err(self.expecting("xy")),
                        };
                        if head != "xy" {
                            return Err(self.expecting("xy"));
                        }
                        let _ = self.need_unquoted_symbol_atom("xy")?;
                        points.push(self.parse_xy2_lib("xy")?);
                        self.need_right()?;
                    }
                    self.need_right()?;
                }
                "stroke" => {
                    let _ = self.need_unquoted_symbol_atom("stroke")?;
                    item.stroke = Some(self.parse_stroke()?);
                }
                "fill" => {
                    let _ = self.need_unquoted_symbol_atom("fill")?;
                    item.fill = Some(self.parse_fill()?);
                }
                _ => return Err(self.expecting("pts, stroke, or fill")),
            }
        }

        item.points = points;
        self.need_right()?;
        Ok(item)
    }

    fn parse_symbol_rectangle(&mut self) -> Result<LibDrawItem, Error> {
        let _ = self.need_unquoted_symbol_atom("rectangle")?;
        let mut is_private = false;
        if self.at_unquoted_symbol_with("private") {
            let _ = self.need_unquoted_symbol_atom("private")?;
            is_private = true;
        }
        let mut item = LibDrawItem::new("rectangle", self.lib_unit, self.lib_body_style);
        item.is_private = is_private;
        let mut start = item.points.first().copied().unwrap_or([0.0, 0.0]);
        let mut end = item.end;
        let mut radius = item.radius;

        while !self.at_right() {
            self.need_left()?;
            let head = match &self.current().kind {
                TokKind::Atom(value)
                    if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                {
                    value.clone()
                }
                _ => return Err(self.expecting("start, end, stroke, or fill")),
            };
            match head.as_str() {
                "start" => {
                    let _ = self.need_unquoted_symbol_atom("start")?;
                    start = self.parse_xy2_lib("rectangle start")?;
                    self.need_right()?;
                }
                "end" => {
                    let _ = self.need_unquoted_symbol_atom("end")?;
                    end = Some(self.parse_xy2_lib("rectangle end")?);
                    self.need_right()?;
                }
                "radius" => {
                    let _ = self.need_unquoted_symbol_atom("radius")?;
                    radius = Some(self.parse_internal_units_atom("corner radius")?);
                    self.need_right()?;
                }
                "stroke" => {
                    let _ = self.need_unquoted_symbol_atom("stroke")?;
                    item.stroke = Some(self.parse_stroke()?);
                }
                "fill" => {
                    let _ = self.need_unquoted_symbol_atom("fill")?;
                    item.fill = Some(self.parse_fill()?);
                }
                _ => return Err(self.expecting("start, end, stroke, or fill")),
            }
        }

        item.points = vec![start];
        item.end = end;
        item.radius = radius;
        self.need_right()?;
        Ok(item)
    }

    fn parse_symbol_text(&mut self) -> Result<LibDrawItem, Error> {
        let _ = self.need_unquoted_symbol_atom("text")?;
        let mut is_private = false;
        if self.at_unquoted_symbol_with("private") {
            let _ = self.need_unquoted_symbol_atom("private")?;
            is_private = true;
        }

        let mut item = LibDrawItem::new("text", self.lib_unit, self.lib_body_style);
        item.is_private = is_private;
        item.text = Some(
            self.need_symbol_atom("text string")
                .map_err(|_| self.error_here("Invalid text string"))?,
        );

        while !self.at_right() {
            self.need_left()?;
            let head = match &self.current().kind {
                TokKind::Atom(value)
                    if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                {
                    value.clone()
                }
                _ => return Err(self.expecting("at or effects")),
            };
            match head.as_str() {
                "at" => {
                    let _ = self.need_unquoted_symbol_atom("at")?;
                    let pos = self.parse_xy2_lib("text at")?;
                    item.at = Some(pos);
                    item.angle = Some(self.parse_f64_atom("text angle")? / 10.0);
                    self.need_right()?;
                }
                "effects" => {
                    self.parse_eda_text(ParsedEdaTextOwner::lib_item_text(&mut item), true, true)?;
                }
                _ => return Err(self.expecting("at or effects")),
            }
        }

        if !item.visible {
            let field_ordinal = self.lib_next_field_ordinal;
            item.kind = "field".to_string();
            item.field_id = PropertyKind::User.default_field_id();
            item.field_ordinal = Some(field_ordinal);
            item.name = Some("Field".to_string());
            self.lib_next_field_ordinal += 1;
        }

        self.need_right()?;
        Ok(item)
    }

    fn parse_symbol_text_box(&mut self) -> Result<LibDrawItem, Error> {
        let _ = self.need_unquoted_symbol_atom("text_box")?;
        let mut is_private = false;
        if self.at_unquoted_symbol_with("private") {
            let _ = self.need_unquoted_symbol_atom("private")?;
            is_private = true;
        }
        let mut item = LibDrawItem::new("text_box", self.lib_unit, self.lib_body_style);
        item.is_private = is_private;
        item.text = Some(
            self.need_symbol_atom("text box text")
                .map_err(|_| self.error_here("Invalid text string"))?,
        );
        let mut pos = None;
        let mut end = None;
        let mut size = None;
        let mut stroke_width = None;
        let mut text_size_y = None;
        let mut found_end = false;
        let mut found_size = false;
        let mut found_margins = false;

        while !self.at_right() {
            self.need_left()?;
            let head = match &self.current().kind {
                TokKind::Atom(value)
                    if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                {
                    value.clone()
                }
                _ => return Err(self.expecting("at, size, stroke, fill or effects")),
            };
            match head.as_str() {
                "start" => {
                    let _ = self.need_unquoted_symbol_atom("start")?;
                    pos = Some(self.parse_xy2_lib("text_box start")?);
                    self.need_right()?;
                }
                "end" => {
                    let _ = self.need_unquoted_symbol_atom("end")?;
                    end = Some(self.parse_xy2_lib("text_box end")?);
                    found_end = true;
                    self.need_right()?;
                }
                "at" => {
                    let _ = self.need_unquoted_symbol_atom("at")?;
                    pos = Some(self.parse_xy2_lib("text_box at")?);
                    item.angle = Some(self.parse_f64_atom("textbox angle")?);
                    self.need_right()?;
                }
                "size" => {
                    let _ = self.need_unquoted_symbol_atom("size")?;
                    size = Some(self.parse_xy2_lib("text_box size")?);
                    found_size = true;
                    self.need_right()?;
                }
                "stroke" => {
                    let _ = self.need_unquoted_symbol_atom("stroke")?;
                    let parsed_stroke = self.parse_stroke()?;
                    stroke_width = parsed_stroke.width;
                    item.stroke = Some(parsed_stroke);
                }
                "fill" => {
                    let _ = self.need_unquoted_symbol_atom("fill")?;
                    item.fill = Some(self.parse_fill()?);
                }
                "effects" => {
                    self.parse_eda_text(ParsedEdaTextOwner::lib_item_text(&mut item), false, true)?;
                    text_size_y = item
                        .effects
                        .as_ref()
                        .and_then(|effects| effects.font_size.map(|size| size[1]));
                }
                "margins" => {
                    let _ = self.need_unquoted_symbol_atom("margins")?;
                    item.margins = Some([
                        self.parse_internal_units_atom("margin left")?,
                        self.parse_internal_units_atom("margin top")?,
                        self.parse_internal_units_atom("margin right")?,
                        self.parse_internal_units_atom("margin bottom")?,
                    ]);
                    found_margins = true;
                    self.need_right()?;
                }
                _ => {
                    return Err(self.expecting("at, size, stroke, fill or effects"));
                }
            }
        }

        let pos = pos.unwrap_or([0.0, 0.0]);
        item.at = Some(pos);
        item.end = Some(if found_end {
            end.unwrap_or([0.0, 0.0])
        } else if found_size {
            let size = size.unwrap_or([0.0, 0.0]);
            [pos[0] + size[0], pos[1] + size[1]]
        } else {
            return Err(self.expecting("size"));
        });
        if !found_margins {
            let margin = Self::get_legacy_text_margin(
                stroke_width.unwrap_or(DEFAULT_LINE_WIDTH_MM),
                text_size_y.unwrap_or(DEFAULT_TEXT_SIZE_MM),
            );
            item.margins = Some([margin, margin, margin, margin]);
        }

        self.need_right()?;
        Ok(item)
    }

    fn parse_symbol_pin(&mut self) -> Result<LibDrawItem, Error> {
        let _ = self.need_unquoted_symbol_atom("pin")?;
        let electrical_type_token = match &self.current().kind {
            TokKind::Atom(value) if matches!(self.current().atom_class, Some(AtomClass::Symbol)) => {
                let out = value.clone();
                self.idx += 1;
                out
            }
            _ => {
                return Err(self.expecting(
                    "input, output, bidirectional, tri_state, passive, unspecified, power_in, power_out, open_collector, open_emitter, free or no_connect",
                ))
            }
        };
        let electrical_type = if electrical_type_token == "unconnected" {
            "no_connect".to_string()
        } else if matches!(
            electrical_type_token.as_str(),
            "input"
                | "output"
                | "bidirectional"
                | "tri_state"
                | "passive"
                | "unspecified"
                | "power_in"
                | "power_out"
                | "open_collector"
                | "open_emitter"
                | "free"
                | "no_connect"
        ) {
            electrical_type_token
        } else {
            return Err(self.expecting(
                "input, output, bidirectional, tri_state, passive, unspecified, power_in, power_out, open_collector, open_emitter, free or no_connect",
            ));
        };
        let graphic_shape_token = match &self.current().kind {
            TokKind::Atom(value) if matches!(self.current().atom_class, Some(AtomClass::Symbol)) => {
                let out = value.clone();
                self.idx += 1;
                out
            }
            _ => {
                return Err(self.expecting(
                    "line, inverted, clock, inverted_clock, input_low, clock_low, output_low, edge_clock_high, non_logic",
                ))
            }
        };
        let graphic_shape = if matches!(
            graphic_shape_token.as_str(),
            "line"
                | "inverted"
                | "clock"
                | "inverted_clock"
                | "input_low"
                | "clock_low"
                | "output_low"
                | "edge_clock_high"
                | "non_logic"
        ) {
            graphic_shape_token
        } else {
            return Err(self.expecting(
                "line, inverted, clock, inverted_clock, input_low, clock_low, output_low, edge_clock_high, non_logic",
            ));
        };
        let mut item = LibDrawItem::new("pin", self.lib_unit, self.lib_body_style);
        item.electrical_type = Some(electrical_type);
        item.graphic_shape = Some(graphic_shape);

        while !self.at_right() {
            if self.at_unquoted_symbol_with("hide") {
                let _ = self.need_unquoted_symbol_atom("hide")?;
                item.visible = false;
                continue;
            }

            self.need_left()?;
            let head = match &self.current().kind {
                TokKind::Atom(value)
                    if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                {
                    value.clone()
                }
                _ => return Err(self.expecting("at, name, number, hide, length, or alternate")),
            };
            match head.as_str() {
                "at" => {
                    let _ = self.need_unquoted_symbol_atom("at")?;
                    let at = self.parse_xy2_lib("pin at")?;
                    let angle = self.parse_i32_atom("pin orientation")?;
                    match angle {
                        0 | 90 | 180 | 270 => {}
                        _ => return Err(self.expecting("0, 90, 180, or 270")),
                    }
                    item.at = Some(at);
                    item.angle = Some(f64::from(angle));
                    self.need_right()?;
                }
                "length" => {
                    let _ = self.need_unquoted_symbol_atom("length")?;
                    item.length = Some(self.parse_internal_units_atom("pin length")?);
                    self.need_right()?;
                }
                "hide" => {
                    let _ = self.need_unquoted_symbol_atom("hide")?;
                    item.visible = !self.parse_bool_atom("hide")?;
                    self.need_right()?;
                }
                "name" => {
                    let _ = self.need_unquoted_symbol_atom("name")?;
                    let mut parsed = self
                        .need_symbol_atom("pin name")
                        .map_err(|_| self.error_here("Invalid pin name"))?;
                    if self.version.unwrap_or(SEXPR_SCHEMATIC_FILE_VERSION)
                        < VERSION_EMPTY_TILDE_IS_EMPTY
                        && parsed == "~"
                    {
                        parsed.clear();
                    } else if self.version.unwrap_or(SEXPR_SCHEMATIC_FILE_VERSION)
                        < VERSION_TEXT_OVERBAR_NOTATION
                    {
                        parsed = self.convert_old_overbar_notation(parsed);
                    }
                    item.name = Some(parsed);
                    if self.at_right() {
                        self.need_right()?;
                        continue;
                    }
                    if !matches!(self.current().kind, TokKind::Left) {
                        self.idx += 1;
                        return Err(self.expecting("effects"));
                    }
                    self.need_left()?;
                    if !self.at_unquoted_symbol_with("effects") {
                        return Err(self.expecting("effects"));
                    }
                    let mut visible = true;
                    let mut name_effects = Some(TextEffects::default());
                    self.parse_eda_text(
                        ParsedEdaTextOwner::detached(
                            item.name.as_mut(),
                            &mut name_effects,
                            &mut visible,
                        ),
                        true,
                        false,
                    )?;
                    item.name_effects =
                        name_effects
                            .and_then(|effects| effects.font_size)
                            .map(|size| TextEffects {
                                font_size: Some([size[1], size[1]]),
                                ..TextEffects::default()
                            });
                    self.need_right()?;
                }
                "number" => {
                    let _ = self.need_unquoted_symbol_atom("number")?;
                    let mut parsed = self
                        .need_symbol_atom("pin number")
                        .map_err(|_| self.error_here("Invalid pin number"))?;
                    if self.version.unwrap_or(SEXPR_SCHEMATIC_FILE_VERSION)
                        < VERSION_EMPTY_TILDE_IS_EMPTY
                        && parsed == "~"
                    {
                        parsed.clear();
                    } else if self.version.unwrap_or(SEXPR_SCHEMATIC_FILE_VERSION)
                        < VERSION_TEXT_OVERBAR_NOTATION
                    {
                        parsed = self.convert_old_overbar_notation(parsed);
                    }
                    item.number = Some(parsed);
                    if self.at_right() {
                        self.need_right()?;
                        continue;
                    }
                    if !matches!(self.current().kind, TokKind::Left) {
                        self.idx += 1;
                        return Err(self.expecting("effects"));
                    }
                    self.need_left()?;
                    if !self.at_unquoted_symbol_with("effects") {
                        return Err(self.expecting("effects"));
                    }
                    let mut visible = true;
                    let mut number_effects = Some(TextEffects::default());
                    self.parse_eda_text(
                        ParsedEdaTextOwner::detached(
                            item.number.as_mut(),
                            &mut number_effects,
                            &mut visible,
                        ),
                        false,
                        false,
                    )?;
                    item.number_effects =
                        number_effects
                            .and_then(|effects| effects.font_size)
                            .map(|size| TextEffects {
                                font_size: Some([size[1], size[1]]),
                                ..TextEffects::default()
                            });
                    self.need_right()?;
                }
                "alternate" => {
                    let _ = self.need_unquoted_symbol_atom("alternate")?;
                    let alt_name = self
                        .need_symbol_atom("alternate pin name")
                        .map_err(|_| self.error_here("Invalid alternate pin name"))?;

                    let alt_type_token = match &self.current().kind {
                        TokKind::Atom(value)
                            if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                        {
                            let out = value.clone();
                            self.idx += 1;
                            out
                        }
                        _ => {
                            return Err(self.expecting(
                                "input, output, bidirectional, tri_state, passive, unspecified, power_in, power_out, open_collector, open_emitter, free or no_connect",
                            ))
                        }
                    };
                    let alt_type = if alt_type_token == "unconnected" {
                        "no_connect".to_string()
                    } else if matches!(
                        alt_type_token.as_str(),
                        "input"
                            | "output"
                            | "bidirectional"
                            | "tri_state"
                            | "passive"
                            | "unspecified"
                            | "power_in"
                            | "power_out"
                            | "open_collector"
                            | "open_emitter"
                            | "free"
                            | "no_connect"
                    ) {
                        alt_type_token
                    } else {
                        return Err(self.expecting(
                            "input, output, bidirectional, tri_state, passive, unspecified, power_in, power_out, open_collector, open_emitter, free or no_connect",
                        ));
                    };
                    let alt_shape_token = match &self.current().kind {
                        TokKind::Atom(value)
                            if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                        {
                            let out = value.clone();
                            self.idx += 1;
                            out
                        }
                        _ => {
                            return Err(self.expecting(
                                "line, inverted, clock, inverted_clock, input_low, clock_low, output_low, edge_clock_high, non_logic",
                            ))
                        }
                    };
                    let alt_shape = if matches!(
                        alt_shape_token.as_str(),
                        "line"
                            | "inverted"
                            | "clock"
                            | "inverted_clock"
                            | "input_low"
                            | "clock_low"
                            | "output_low"
                            | "edge_clock_high"
                            | "non_logic"
                    ) {
                        alt_shape_token
                    } else {
                        return Err(self.expecting(
                            "line, inverted, clock, inverted_clock, input_low, clock_low, output_low, edge_clock_high, non_logic",
                        ));
                    };
                    item.alternates.insert(
                        alt_name.clone(),
                        LibPinAlternate {
                            name: alt_name,
                            electrical_type: alt_type,
                            graphic_shape: alt_shape,
                        },
                    );
                    self.need_right()?;
                }
                _ => return Err(self.expecting("at, name, number, hide, length, or alternate")),
            }
        }

        self.need_right()?;
        Ok(item)
    }

    fn parse_lib_property(&mut self, symbol: &mut LibSymbol) -> Result<(), Error> {
        let _ = self.need_unquoted_symbol_atom("property")?;
        let mut is_private = false;

        if self.at_unquoted_symbol_with("private") {
            let _ = self.need_unquoted_symbol_atom("private")?;
            is_private = true;
        }

        let name = self
            .need_symbol_atom("property name")
            .map_err(|_| self.error_here("Invalid property name"))?;

        if name.is_empty() {
            return Err(self.error_here("Empty property name"));
        }

        let mut field_id = PropertyKind::User;

        for kind in PropertyKind::SYMBOL_MANDATORY_FIELDS {
            if name.eq_ignore_ascii_case(kind.canonical_key()) {
                field_id = kind;
                break;
            }
        }

        let mut property = Property::new_named(field_id, &name, String::new(), is_private);

        if matches!(property.kind, PropertyKind::User) {
            property.ordinal = self.lib_next_field_ordinal;
        }

        property.value = self
            .need_symbol_atom("property value")
            .map_err(|_| self.error_here("Invalid property value"))
            .map(|raw| {
                if self.version.unwrap_or(SEXPR_SCHEMATIC_FILE_VERSION)
                    < VERSION_EMPTY_TILDE_IS_EMPTY
                    && raw == "~"
                {
                    String::new()
                } else {
                    raw
                }
            })?;

        while !self.at_right() {
            self.need_left()?;
            let head = match &self.current().kind {
                TokKind::Atom(value)
                    if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                {
                    value.clone()
                }
                _ => {
                    return Err(
                        self.expecting("id, at, hide, show_name, do_not_autoplace, or effects")
                    );
                }
            };
            match head.as_str() {
                "id" => {
                    let _ = self.need_unquoted_symbol_atom("id")?;
                    let _ = self.parse_i32_atom("field ID")?;
                    self.need_right()?;
                }
                "at" => {
                    let _ = self.need_unquoted_symbol_atom("at")?;
                    property.at = Some(self.parse_xy2_lib("property at")?);
                    property.angle = Some(self.parse_f64_atom("text angle")?);
                    self.need_right()?;
                }
                "hide" => {
                    let _ = self.need_unquoted_symbol_atom("hide")?;
                    property.visible = !self.parse_bool_atom("hide")?;
                    self.need_right()?;
                }
                "show_name" => {
                    let _ = self.need_unquoted_symbol_atom("show_name")?;
                    property.show_name = self.parse_maybe_absent_bool(true)?;
                }
                "do_not_autoplace" => {
                    let _ = self.need_unquoted_symbol_atom("do_not_autoplace")?;
                    property.can_autoplace = !self.parse_maybe_absent_bool(true)?;
                }
                "effects" => {
                    let convert_overbar = property.kind == PropertyKind::SymbolValue;
                    self.parse_eda_text(
                        ParsedEdaTextOwner::property(&mut property),
                        convert_overbar,
                        true,
                    )?;
                }
                _ => {
                    return Err(
                        self.expecting("id, at, hide, show_name, do_not_autoplace, or effects")
                    );
                }
            }
        }

        if matches!(
            property.kind,
            PropertyKind::SymbolReference
                | PropertyKind::SymbolValue
                | PropertyKind::SymbolFootprint
                | PropertyKind::SymbolDatasheet
                | PropertyKind::SymbolDescription
        ) {
            let existing = symbol
                .properties
                .iter_mut()
                .find(|existing| existing.kind == property.kind)
                .expect("lib symbols start with mandatory fields");
            *existing = property;
            symbol.description = symbol
                .properties
                .iter()
                .find(|property| property.kind == PropertyKind::SymbolDescription)
                .map(|property| property.value.clone())
                .filter(|value| !value.is_empty());
        } else if name == "ki_keywords" {
            symbol.keywords = Some(property.value);
        } else if name == "ki_description" {
            let existing = symbol
                .properties
                .iter_mut()
                .find(|existing| existing.kind == PropertyKind::SymbolDescription)
                .expect("lib symbols start with mandatory fields");
            existing.id = PropertyKind::SymbolDescription
                .default_field_id()
                .or(existing.id);
            existing.key = PropertyKind::SymbolDescription.canonical_key().to_string();
            existing.value = property.value;
            symbol.description = symbol
                .properties
                .iter()
                .find(|property| property.kind == PropertyKind::SymbolDescription)
                .map(|property| property.value.clone())
                .filter(|value| !value.is_empty());
        } else if name == "ki_fp_filters" {
            symbol.fp_filters_specified = true;
            symbol.fp_filters = property
                .value
                .split_whitespace()
                .map(Self::unescape_string_markers)
                .collect();
        } else if name == "ki_locked" {
            symbol.locked_units = true;
        } else {
            let mut property = property;
            let field_name_in_use = |name: &str, symbol: &LibSymbol| {
                symbol
                    .properties
                    .iter()
                    .any(|existing| existing.key == name)
                    || symbol.units.iter().any(|unit| {
                        unit.draw_items.iter().any(|existing| {
                            existing.kind == "field" && existing.name.as_deref() == Some(name)
                        })
                    })
            };
            let mut existing = field_name_in_use(&property.key, symbol);

            if existing {
                let base = property.key.clone();

                for suffix in 1..10 {
                    let candidate = format!("{base}_{suffix}");

                    if !field_name_in_use(&candidate, symbol) {
                        property.key = candidate;
                        existing = false;
                        break;
                    }
                }
            }

            if !existing {
                let mut field = LibDrawItem::new("field", 1, 1);
                field.field_ordinal = Some(property.ordinal);
                field.field_id = property.id;
                field.is_private = property.is_private;
                field.visible = property.visible;
                field.show_name = property.show_name;
                field.can_autoplace = property.can_autoplace;
                field.at = property.at;
                field.angle = property.angle;
                field.name = Some(property.key);
                field.text = Some(property.value);
                field.effects = property.effects;
                let unit_index = symbol
                    .units
                    .iter()
                    .position(|unit| unit.unit_number == 1 && unit.body_style == 1)
                    .expect("lib symbols start with root 1_1 unit");
                symbol.units[unit_index]
                    .draw_item_kinds
                    .push(field.kind.clone());
                symbol.units[unit_index].draw_items.push(field);
                self.lib_next_field_ordinal += 1;
            }
        }

        self.need_right()?;
        Ok(())
    }

    // upstream: SCH_IO_KICAD_SEXPR_PARSER::parseBusAlias — overbar
    //   conversion, then BUS_ALIAS::SetName/AddMember (both strip
    //   leading/trailing whitespace; empty members are rejected)
    // parity_status: same
    // local_kind: upstream-native
    // divergence: none
    // local_only_reason: none
    // replaced_by: none
    // remove_when: none
    fn parse_bus_alias(&mut self) -> Result<(), Error> {
        let _ = self.need_unquoted_symbol_atom("bus_alias")?;
        let mut alias = BusAlias {
            name: self.need_symbol_atom("symbol")?,
            members: Vec::new(),
        };
        let version = self.require_known_version()?;
        if version < VERSION_NEW_OVERBAR_NOTATION {
            alias.name = self.convert_old_overbar_notation(alias.name);
        }
        alias.name = alias.name.trim().to_string();

        self.need_left()?;
        let members_head = match &self.current().kind {
            TokKind::Atom(value)
                if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
            {
                value.clone()
            }
            _ => return Err(self.expecting("members")),
        };
        if members_head != "members" {
            return Err(self.expecting("members"));
        }
        let _ = self.need_unquoted_symbol_atom("members")?;

        while !self.at_right() {
            let mut member = self.need_symbol_atom("quoted string")?;
            if version < VERSION_NEW_OVERBAR_NOTATION {
                member = self.convert_old_overbar_notation(member);
            }
            let member = member.trim().to_string();
            if !member.is_empty() {
                alias.members.push(member);
            }
        }
        self.need_right()?;
        self.screen.bus_aliases.push(alias);
        self.need_right()?;
        Ok(())
    }

    fn parse_junction(&mut self) -> Result<Junction, Error> {
        let _ = self.need_unquoted_symbol_atom("junction")?;
        let mut junction = Junction::new();
        while !self.at_right() {
            self.need_left()?;
            let head = match &self.current().kind {
                TokKind::Atom(value)
                    if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                {
                    value.clone()
                }
                _ => return Err(self.expecting("at, diameter, color or uuid")),
            };
            match head.as_str() {
                "at" => {
                    let _ = self.need_unquoted_symbol_atom("at")?;
                    junction.at = self.parse_xy2("junction at")?;
                    self.need_right()?;
                }
                "diameter" => {
                    let _ = self.need_unquoted_symbol_atom("diameter")?;
                    junction.diameter = Some(self.parse_internal_units_atom("junction diameter")?);
                    self.need_right()?;
                }
                "color" => {
                    let _ = self.need_unquoted_symbol_atom("color")?;
                    junction.color = Some([
                        f64::from(self.parse_i32_atom("red")?) / 255.0,
                        f64::from(self.parse_i32_atom("green")?) / 255.0,
                        f64::from(self.parse_i32_atom("blue")?) / 255.0,
                        self.parse_f64_atom("alpha")?.clamp(0.0, 1.0),
                    ]);
                    self.need_right()?;
                }
                "uuid" => {
                    let _ = self.need_unquoted_symbol_atom("uuid")?;
                    junction.uuid = Some(self.parse_kiid()?);
                    self.need_right()?;
                }
                _ => return Err(self.expecting("at, diameter, color or uuid")),
            }
        }
        self.need_right()?;
        Ok(junction)
    }

    fn parse_no_connect(&mut self) -> Result<NoConnect, Error> {
        let _ = self.need_unquoted_symbol_atom("no_connect")?;
        let mut no_connect = NoConnect::new();
        while !self.at_right() {
            self.need_left()?;
            let head = match &self.current().kind {
                TokKind::Atom(value)
                    if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                {
                    value.clone()
                }
                _ => return Err(self.expecting("at or uuid")),
            };
            match head.as_str() {
                "at" => {
                    let _ = self.need_unquoted_symbol_atom("at")?;
                    no_connect.at = self.parse_xy2("no_connect at")?;
                    self.need_right()?;
                }
                "uuid" => {
                    let _ = self.need_unquoted_symbol_atom("uuid")?;
                    no_connect.uuid = Some(self.parse_kiid()?);
                    self.need_right()?;
                }
                _ => return Err(self.expecting("at or uuid")),
            }
        }
        self.need_right()?;
        Ok(no_connect)
    }

    fn parse_bus_entry(&mut self) -> Result<BusEntry, Error> {
        let _ = self.need_unquoted_symbol_atom("bus_entry")?;
        let mut bus_entry = BusEntry::new();
        while !self.at_right() {
            self.need_left()?;
            let head = match &self.current().kind {
                TokKind::Atom(value)
                    if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                {
                    value.clone()
                }
                _ => return Err(self.expecting("at, size, uuid or stroke")),
            };
            match head.as_str() {
                "at" => {
                    let _ = self.need_unquoted_symbol_atom("at")?;
                    bus_entry.at = self.parse_xy2("bus_entry at")?;
                    self.need_right()?;
                }
                "size" => {
                    let _ = self.need_unquoted_symbol_atom("size")?;
                    bus_entry.size = [
                        self.parse_internal_units_atom("bus entry height")?,
                        self.parse_internal_units_atom("bus entry width")?,
                    ];
                    self.need_right()?;
                }
                "stroke" => {
                    let _ = self.need_unquoted_symbol_atom("stroke")?;
                    bus_entry.has_stroke = true;
                    bus_entry.stroke = Some(self.parse_stroke()?);
                }
                "uuid" => {
                    let _ = self.need_unquoted_symbol_atom("uuid")?;
                    bus_entry.uuid = Some(self.parse_kiid()?);
                    self.need_right()?;
                }
                _ => return Err(self.expecting("at, size, uuid or stroke")),
            }
        }
        self.need_right()?;
        Ok(bus_entry)
    }

    fn parse_sch_line(&mut self) -> Result<Line, Error> {
        let head = match &self.current().kind {
            TokKind::Atom(value)
                if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
            {
                value.clone()
            }
            _ => return Err(self.expecting("wire or bus")),
        };
        let kind = match head.as_str() {
            "wire" => {
                let _ = self.need_unquoted_symbol_atom("wire")?;
                LineKind::Wire
            }
            "bus" => {
                let _ = self.need_unquoted_symbol_atom("bus")?;
                LineKind::Bus
            }
            _ => return Err(self.error_here("invalid schematic line kind")),
        };
        let mut line = Line::new(kind);
        while !self.at_right() {
            self.need_left()?;
            let head = match &self.current().kind {
                TokKind::Atom(value)
                    if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                {
                    value.clone()
                }
                _ => return Err(self.expecting("at, uuid or stroke")),
            };
            match head.as_str() {
                "pts" => {
                    let _ = self.need_unquoted_symbol_atom("pts")?;
                    self.need_left()?;
                    let start_head = match &self.current().kind {
                        TokKind::Atom(value)
                            if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                        {
                            value.clone()
                        }
                        _ => return Err(self.expecting("xy")),
                    };
                    if start_head != "xy" {
                        return Err(self.expecting("xy"));
                    }
                    let _ = self.need_unquoted_symbol_atom("xy")?;
                    let start = self.parse_xy2("xy")?;
                    self.need_right()?;
                    self.need_left()?;
                    let end_head = match &self.current().kind {
                        TokKind::Atom(value)
                            if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                        {
                            value.clone()
                        }
                        _ => return Err(self.expecting("xy")),
                    };
                    if end_head != "xy" {
                        return Err(self.expecting("xy"));
                    }
                    let _ = self.need_unquoted_symbol_atom("xy")?;
                    let end = self.parse_xy2("xy")?;
                    self.need_right()?;
                    self.need_right()?;
                    line.points = vec![start, end];
                }
                "uuid" => {
                    let _ = self.need_unquoted_symbol_atom("uuid")?;
                    line.uuid = Some(self.parse_kiid()?);
                    self.need_right()?;
                }
                "stroke" => {
                    let _ = self.need_unquoted_symbol_atom("stroke")?;
                    line.has_stroke = true;
                    line.stroke = Some(self.parse_stroke()?);
                }
                _ => return Err(self.expecting("at, uuid or stroke")),
            }
        }
        self.need_right()?;
        Ok(line)
    }

    // Upstream parity: local `parseSchText()` analogue. This routine now keeps the shared text
    // family on one owning loop and preserves explicit global-label intersheet-ref field payloads
    // on the mandatory field itself instead of losing them during property replacement. Remaining
    // divergence is down to narrower shared-effects/current-sheet exactness rather than the main
    // text/label/property control flow.
    fn parse_sch_text(&mut self) -> Result<SchItem, Error> {
        let target = match self
            .need_unquoted_symbol_atom(
                "text, label, global_label, hierarchical_label, directive_label, or netclass_flag",
            )?
            .as_str()
        {
            "text" => SchTextTarget::Text,
            "label" => SchTextTarget::Label(LabelKind::Local),
            "global_label" => SchTextTarget::Label(LabelKind::Global),
            "hierarchical_label" => SchTextTarget::Label(LabelKind::Hierarchical),
            "directive_label" | "netclass_flag" => SchTextTarget::Label(LabelKind::Directive),
            _ => return Err(self.error_here("invalid schematic text kind")),
        };

        let text = self.need_symbol_atom("symbol")?;
        let mut item = match target {
            SchTextTarget::Text => ParsedSchText::Text(Text::new(TextKind::Text, text)),
            SchTextTarget::Label(kind) => ParsedSchText::Label(Label::new(kind, text)),
        };

        while !self.at_right() {
            self.need_left()?;
            let head = match &self.current().kind {
                TokKind::Atom(value)
                    if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                {
                    value.clone()
                }
                _ => return Err(self.expecting("at, shape, iref, uuid or effects")),
            };
            match head.as_str() {
                "exclude_from_sim" => {
                    let _ = self.need_unquoted_symbol_atom("exclude_from_sim")?;
                    let excluded_from_sim = self.parse_bool_atom("exclude_from_sim")?;
                    match &mut item {
                        ParsedSchText::Text(text) => text.excluded_from_sim = excluded_from_sim,
                        ParsedSchText::Label(label) => label.excluded_from_sim = excluded_from_sim,
                    }
                    self.need_right()?;
                }
                "at" => {
                    let _ = self.need_unquoted_symbol_atom("at")?;
                    match &mut item {
                        ParsedSchText::Text(text) => {
                            let pos = self.parse_xy2("text at")?;
                            let angle =
                                Self::normalize_text_angle(self.parse_f64_atom("text angle")?);
                            text.set_position(pos);
                            text.set_angle(angle);
                        }
                        ParsedSchText::Label(label) => {
                            let pos = self.parse_xy2("text at")?;
                            let angle =
                                Self::normalize_text_angle(self.parse_f64_atom("text angle")?);
                            label.set_position(pos);
                            label.set_angle(angle);
                            label.set_spin(Self::get_label_spin_style(angle));
                        }
                    }
                    self.need_right()?;
                }
                "shape" => {
                    let _ = self.need_unquoted_symbol_atom("shape")?;
                    let ParsedSchText::Label(label) = &mut item else {
                        return Err(self.unexpected("shape"));
                    };
                    if matches!(label.kind, LabelKind::Local) {
                        return Err(self.unexpected("shape"));
                    }
                    let shape = match &self.current().kind {
                        TokKind::Atom(value)
                            if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                        {
                            value.clone()
                        }
                        _ => {
                            return Err(self.expecting(
                                "input, output, bidirectional, tri_state, passive, dot, round, diamondor rectangle",
                            ))
                        }
                    };
                    self.idx += 1;
                    label.shape = match shape.as_str() {
                        "input" => LabelShape::Input,
                        "output" => LabelShape::Output,
                        "bidirectional" => LabelShape::Bidirectional,
                        "tri_state" => LabelShape::TriState,
                        "passive" => LabelShape::Unspecified,
                        "dot" => LabelShape::Dot,
                        "round" => LabelShape::Round,
                        "diamond" => LabelShape::Diamond,
                        "rectangle" => LabelShape::Rectangle,
                        _ => {
                            return Err(self.expecting(
                                "input, output, bidirectional, tri_state, passive, dot, round, diamondor rectangle",
                            ))
                        }
                    };
                    self.need_right()?;
                }
                "length" => {
                    let _ = self.need_unquoted_symbol_atom("length")?;
                    let ParsedSchText::Label(label) = &mut item else {
                        return Err(self.unexpected("length"));
                    };
                    if !matches!(label.kind, LabelKind::Directive) {
                        return Err(self.unexpected("length"));
                    }
                    label.pin_length = Some(self.parse_internal_units_atom("pin length")?);
                    self.need_right()?;
                }
                "fields_autoplaced" => {
                    let _ = self.need_unquoted_symbol_atom("fields_autoplaced")?;
                    if self.parse_maybe_absent_bool(true)? {
                        match &mut item {
                            ParsedSchText::Text(text) => {
                                text.fields_autoplaced = FieldAutoplacement::Auto;
                            }
                            ParsedSchText::Label(label) => {
                                label.fields_autoplaced = FieldAutoplacement::Auto;
                            }
                        }
                    }
                }
                "effects" => match &mut item {
                    ParsedSchText::Text(text) => {
                        self.parse_eda_text(ParsedEdaTextOwner::text(text), true, true)?;
                        text.visible = true;
                    }
                    ParsedSchText::Label(label) => {
                        self.parse_eda_text(ParsedEdaTextOwner::label(label), true, true)?;
                        label.visible = true;
                    }
                },
                "iref" => {
                    let _ = self.need_unquoted_symbol_atom("iref")?;
                    let ParsedSchText::Label(label) = &mut item else {
                        continue;
                    };
                    if !matches!(label.kind, LabelKind::Global) {
                        continue;
                    }
                    let iref_at = self.parse_xy2("iref")?;
                    self.need_right()?;
                    let intersheet_refs = label
                        .properties
                        .iter_mut()
                        .find(|property| property.kind == PropertyKind::GlobalLabelIntersheetRefs)
                        .expect("global labels start with intersheet refs property");
                    intersheet_refs.at = Some(iref_at);
                    intersheet_refs.visible = true;
                }
                "uuid" => {
                    let _ = self.need_unquoted_symbol_atom("uuid")?;
                    let uuid = self.parse_kiid()?;
                    match &mut item {
                        ParsedSchText::Text(text) => text.uuid = Some(uuid),
                        ParsedSchText::Label(label) => label.uuid = Some(uuid),
                    }
                    self.need_right()?;
                }
                "property" => {
                    let ParsedSchText::Label(label) = &mut item else {
                        return Err(self.unexpected("property"));
                    };
                    let mut property = self.parse_sch_field(FieldParent::Label(label))?;

                    if property.kind == PropertyKind::GlobalLabelIntersheetRefs {
                        if property.base_value.is_none() {
                            property.base_value = Some(property.value.clone());
                        }
                        let existing = label
                            .properties
                            .iter_mut()
                            .find(|existing| {
                                existing.kind == PropertyKind::GlobalLabelIntersheetRefs
                            })
                            .expect("global labels start with intersheet refs property");
                        *existing = property;
                    } else {
                        label.properties.push(property);
                    }
                }
                _ => return Err(self.expecting("at, shape, iref, uuid or effects")),
            }
        }

        self.need_right()?;
        Ok(match item {
            ParsedSchText::Text(text) => SchItem::Text(text),
            ParsedSchText::Label(mut label) => {
                if label.properties.is_empty() {
                    label.fields_autoplaced = FieldAutoplacement::Auto;
                }
                SchItem::Label(label)
            }
        })
    }

    fn parse_sch_text_box(&mut self) -> Result<TextBox, Error> {
        let _ = self.need_unquoted_symbol_atom("text_box")?;
        let mut text_box = TextBox::new();
        self.parse_sch_text_box_content(ParsedTextBoxOwner::TextBox(&mut text_box))?;
        Ok(text_box)
    }

    fn parse_sch_table_cell(&mut self) -> Result<TableCell, Error> {
        let _ = self.need_unquoted_symbol_atom("table_cell")?;
        let mut text_box = TableCell::new();
        self.parse_sch_text_box_content(ParsedTextBoxOwner::TableCell(&mut text_box))?;
        Ok(text_box)
    }

    fn parse_sch_text_box_content(
        &mut self,
        mut owner: ParsedTextBoxOwner<'_>,
    ) -> Result<(), Error> {
        let is_table_cell = owner.is_table_cell();
        match &mut owner {
            ParsedTextBoxOwner::TextBox(text_box) => {
                text_box.text = self.need_symbol_atom("symbol")?;
            }
            ParsedTextBoxOwner::TableCell(text_box) => {
                text_box.text = self.need_symbol_atom("symbol")?;
            }
        }
        let mut pos = None;
        let mut end = None;
        let mut size = None;
        let mut stroke_width = None;
        let mut text_size_y = None;
        let mut found_end = false;
        let mut found_size = false;
        let mut found_margins = false;

        while !self.at_right() {
            self.need_left()?;
            let head = match &self.current().kind {
                TokKind::Atom(value)
                    if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                {
                    value.clone()
                }
                _ => {
                    return Err(self.expecting(if is_table_cell {
                        "at, size, stroke, fill, effects, span or uuid"
                    } else {
                        "at, size, stroke, fill, effects or uuid"
                    }));
                }
            };
            match head.as_str() {
                "exclude_from_sim" => {
                    let _ = self.need_unquoted_symbol_atom("exclude_from_sim")?;
                    let excluded_from_sim = self.parse_bool_atom("exclude_from_sim")?;
                    match &mut owner {
                        ParsedTextBoxOwner::TextBox(text_box) => {
                            text_box.excluded_from_sim = excluded_from_sim;
                        }
                        ParsedTextBoxOwner::TableCell(text_box) => {
                            text_box.excluded_from_sim = excluded_from_sim;
                        }
                    }
                    self.need_right()?;
                }
                "start" => {
                    let _ = self.need_unquoted_symbol_atom("start")?;
                    pos = Some(self.parse_xy2("text_box start")?);
                    self.need_right()?;
                }
                "end" => {
                    let _ = self.need_unquoted_symbol_atom("end")?;
                    end = Some(self.parse_xy2("text_box end")?);
                    found_end = true;
                    self.need_right()?;
                }
                "at" => {
                    let _ = self.need_unquoted_symbol_atom("at")?;
                    pos = Some(self.parse_xy2("text_box at")?);
                    let angle = self.parse_f64_atom("textbox angle")?;
                    match &mut owner {
                        ParsedTextBoxOwner::TextBox(text_box) => text_box.angle = angle,
                        ParsedTextBoxOwner::TableCell(text_box) => text_box.angle = angle,
                    }
                    self.need_right()?;
                }
                "size" => {
                    let _ = self.need_unquoted_symbol_atom("size")?;
                    size = Some(self.parse_xy2("text_box size")?);
                    found_size = true;
                    self.need_right()?;
                }
                "span" if is_table_cell => {
                    let _ = self.need_unquoted_symbol_atom("span")?;
                    let col_span = self.parse_i32_atom("column span")?;
                    let row_span = self.parse_i32_atom("row span")?;
                    match &mut owner {
                        ParsedTextBoxOwner::TableCell(text_box) => {
                            text_box.col_span = col_span;
                            text_box.row_span = row_span;
                        }
                        ParsedTextBoxOwner::TextBox(_) => {
                            return Err(self.expecting("at, size, stroke, fill, effects or uuid"));
                        }
                    }
                    self.need_right()?;
                }
                "stroke" => {
                    let _ = self.need_unquoted_symbol_atom("stroke")?;
                    let parsed_stroke = self.parse_stroke()?;
                    stroke_width = parsed_stroke.width;
                    match &mut owner {
                        ParsedTextBoxOwner::TextBox(text_box) => {
                            text_box.stroke = Some(parsed_stroke)
                        }
                        ParsedTextBoxOwner::TableCell(text_box) => {
                            text_box.stroke = Some(parsed_stroke)
                        }
                    }
                }
                "fill" => {
                    let _ = self.need_unquoted_symbol_atom("fill")?;
                    let parsed_fill = Some(self.parse_fill()?);
                    match &mut owner {
                        ParsedTextBoxOwner::TextBox(text_box) => {
                            text_box.fill = parsed_fill;
                            Self::fixup_sch_fill_mode(&mut text_box.fill, &text_box.stroke);
                        }
                        ParsedTextBoxOwner::TableCell(text_box) => {
                            text_box.fill = parsed_fill;
                            Self::fixup_sch_fill_mode(&mut text_box.fill, &text_box.stroke);
                        }
                    }
                }
                "effects" => {
                    let parsed_font_size;
                    match &mut owner {
                        ParsedTextBoxOwner::TextBox(text_box) => {
                            self.parse_eda_text(
                                ParsedEdaTextOwner::text_box(text_box),
                                false,
                                true,
                            )?;
                            parsed_font_size = text_box
                                .effects
                                .as_ref()
                                .and_then(|effects| effects.font_size);
                        }
                        ParsedTextBoxOwner::TableCell(text_box) => {
                            self.parse_eda_text(
                                ParsedEdaTextOwner::table_cell(text_box),
                                false,
                                true,
                            )?;
                            parsed_font_size = text_box
                                .effects
                                .as_ref()
                                .and_then(|effects| effects.font_size);
                        }
                    }
                    text_size_y = parsed_font_size.map(|size| size[1]);
                }
                "margins" => {
                    let _ = self.need_unquoted_symbol_atom("margins")?;
                    let margins = Some([
                        self.parse_internal_units_atom("margin left")?,
                        self.parse_internal_units_atom("margin top")?,
                        self.parse_internal_units_atom("margin right")?,
                        self.parse_internal_units_atom("margin bottom")?,
                    ]);
                    match &mut owner {
                        ParsedTextBoxOwner::TextBox(text_box) => text_box.margins = margins,
                        ParsedTextBoxOwner::TableCell(text_box) => text_box.margins = margins,
                    }
                    found_margins = true;
                    self.need_right()?;
                }
                "uuid" => {
                    let _ = self.need_unquoted_symbol_atom("uuid")?;
                    let uuid = Some(self.parse_raw_kiid()?);
                    match &mut owner {
                        ParsedTextBoxOwner::TextBox(text_box) => text_box.uuid = uuid,
                        ParsedTextBoxOwner::TableCell(text_box) => text_box.uuid = uuid,
                    }
                    self.need_right()?;
                }
                _ => {
                    return Err(self.expecting(if is_table_cell {
                        "at, size, stroke, fill, effects, span or uuid"
                    } else {
                        "at, size, stroke, fill, effects or uuid"
                    }));
                }
            }
        }

        let at = pos.unwrap_or([0.0, 0.0]);
        let end = if found_end {
            end.unwrap_or([0.0, 0.0])
        } else if found_size {
            let size = size.unwrap_or([0.0, 0.0]);
            [at[0] + size[0], at[1] + size[1]]
        } else {
            return Err(self.expecting("size"));
        };
        match &mut owner {
            ParsedTextBoxOwner::TextBox(text_box) => {
                text_box.at = at;
                text_box.end = end;
            }
            ParsedTextBoxOwner::TableCell(text_box) => {
                text_box.at = at;
                text_box.end = end;
            }
        }
        if !found_margins {
            let margins = Some({
                let margin = Self::get_legacy_text_margin(
                    stroke_width.unwrap_or(DEFAULT_LINE_WIDTH_MM),
                    text_size_y.unwrap_or(DEFAULT_TEXT_SIZE_MM),
                );
                [margin, margin, margin, margin]
            });
            match &mut owner {
                ParsedTextBoxOwner::TextBox(text_box) => text_box.margins = margins,
                ParsedTextBoxOwner::TableCell(text_box) => text_box.margins = margins,
            }
        }

        self.need_right()?;
        Ok(())
    }

    fn parse_sch_table(&mut self) -> Result<Table, Error> {
        let _ = self.need_unquoted_symbol_atom("table")?;
        let mut table = Table::new(DEFAULT_LINE_WIDTH_MM);
        while !self.at_right() {
            self.need_left()?;
            let head = match &self.current().kind {
                TokKind::Atom(value)
                    if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                {
                    value.clone()
                }
                _ => {
                    return Err(self.expecting(
                        "columns, col_widths, row_heights, border, separators, uuid, header or cells",
                    ));
                }
            };
            match head.as_str() {
                "column_count" => {
                    let _ = self.need_unquoted_symbol_atom("column_count")?;
                    table.column_count = Some(self.parse_i32_atom("column count")?);
                    self.need_right()?;
                }
                "column_widths" => {
                    let _ = self.need_unquoted_symbol_atom("column_widths")?;
                    let mut col = 0usize;
                    while !self.at_right() {
                        let width = self.parse_internal_units_atom("column width")?;

                        if table.column_widths.len() <= col {
                            table.column_widths.resize(col + 1, 0.0);
                        }

                        table.column_widths[col] = width;
                        col += 1;
                    }
                    self.need_right()?;
                }
                "row_heights" => {
                    let _ = self.need_unquoted_symbol_atom("row_heights")?;
                    let mut row = 0usize;
                    while !self.at_right() {
                        let height = self.parse_internal_units_atom("row height")?;

                        if table.row_heights.len() <= row {
                            table.row_heights.resize(row + 1, 0.0);
                        }

                        table.row_heights[row] = height;
                        row += 1;
                    }
                    self.need_right()?;
                }
                "cells" => {
                    let _ = self.need_unquoted_symbol_atom("cells")?;
                    while !self.at_right() {
                        self.need_left()?;
                        let cell = self.parse_sch_table_cell()?;
                        table.add_cell(cell);
                    }
                    self.need_right()?;
                }
                "border" => {
                    let _ = self.need_unquoted_symbol_atom("border")?;
                    while !self.at_right() {
                        self.need_left()?;
                        let border_head = match &self.current().kind {
                            TokKind::Atom(value)
                                if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                            {
                                value.clone()
                            }
                            _ => return Err(self.expecting("external, header or stroke")),
                        };
                        match border_head.as_str() {
                            "external" => {
                                let _ = self.need_unquoted_symbol_atom("external")?;
                                table.border_external = self.parse_bool_atom("external")?;
                                self.need_right()?;
                            }
                            "header" => {
                                let _ = self.need_unquoted_symbol_atom("header")?;
                                table.border_header = self.parse_bool_atom("header")?;
                                self.need_right()?;
                            }
                            "stroke" => {
                                let _ = self.need_unquoted_symbol_atom("stroke")?;
                                table.border_stroke = self.parse_stroke()?;
                            }
                            _ => return Err(self.expecting("external, header or stroke")),
                        }
                    }
                    self.need_right()?;
                }
                "separators" => {
                    let _ = self.need_unquoted_symbol_atom("separators")?;
                    while !self.at_right() {
                        self.need_left()?;
                        let separators_head = match &self.current().kind {
                            TokKind::Atom(value)
                                if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                            {
                                value.clone()
                            }
                            _ => return Err(self.expecting("rows, cols, or stroke")),
                        };
                        match separators_head.as_str() {
                            "rows" => {
                                let _ = self.need_unquoted_symbol_atom("rows")?;
                                table.separators_rows = self.parse_bool_atom("rows")?;
                                self.need_right()?;
                            }
                            "cols" => {
                                let _ = self.need_unquoted_symbol_atom("cols")?;
                                table.separators_cols = self.parse_bool_atom("cols")?;
                                self.need_right()?;
                            }
                            "stroke" => {
                                let _ = self.need_unquoted_symbol_atom("stroke")?;
                                table.separators_stroke = self.parse_stroke()?;
                            }
                            _ => return Err(self.expecting("rows, cols, or stroke")),
                        }
                    }
                    self.need_right()?;
                }
                "uuid" => {
                    let _ = self.need_unquoted_symbol_atom("uuid")?;
                    table.uuid = Some(self.parse_kiid()?);
                    self.need_right()?;
                }
                _ => {
                    return Err(self.expecting(
                        "columns, col_widths, row_heights, border, separators, uuid, header or cells",
                    ));
                }
            }
        }
        if table.get_cell(0, 0).is_none() {
            return Err(self.error_here("Invalid table: no cells defined"));
        }
        self.need_right()?;
        Ok(table)
    }

    fn parse_sch_image(&mut self) -> Result<Image, Error> {
        let _ = self.need_unquoted_symbol_atom("image")?;
        let mut image = Image::new();
        while !self.at_right() {
            self.need_left()?;
            let head = match &self.current().kind {
                TokKind::Atom(value)
                    if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                {
                    value.clone()
                }
                _ => return Err(self.expecting("at, scale, uuid or data")),
            };
            match head.as_str() {
                "at" => {
                    let _ = self.need_unquoted_symbol_atom("at")?;
                    image.at = self.parse_xy2("image at")?;
                    self.need_right()?;
                }
                "scale" => {
                    let _ = self.need_unquoted_symbol_atom("scale")?;
                    let parsed_scale = self.parse_f64_atom("image scale factor")?;
                    image.scale = if parsed_scale.is_normal() {
                        parsed_scale
                    } else {
                        1.0
                    };
                    self.need_right()?;
                }
                "uuid" => {
                    let _ = self.need_unquoted_symbol_atom("uuid")?;
                    image.uuid = Some(self.parse_kiid()?);
                    self.need_right()?;
                }
                "data" => {
                    let _ = self.need_unquoted_symbol_atom("data")?;
                    let mut encoded = String::new();
                    while !self.at_right() {
                        encoded.push_str(
                            &self
                                .need_symbol_atom("base64 image data")
                                .map_err(|_| self.expecting("base64 image data"))?,
                        );
                    }
                    let decoded = base64::engine::general_purpose::STANDARD
                        .decode(&encoded)
                        .map_err(|_| self.error_here("Failed to read image data."))?;
                    if !Self::validate_image_data(&decoded) {
                        return Err(self.error_here("Failed to read image data."));
                    }
                    if self.require_known_version()? <= VERSION_IMAGE_PPI_SCALE_ADJUSTMENT {
                        if let Some(ppi) = Self::read_image_ppi(&decoded) {
                            image.scale *= ppi / 300.0;
                        }
                    }
                    image.data = Some(encoded);
                    self.need_right()?;
                }
                _ => return Err(self.expecting("at, scale, uuid or data")),
            }
        }
        self.need_right()?;
        Ok(image)
    }

    fn parse_sch_polyline(&mut self) -> Result<Shape, Error> {
        let _ = self.need_unquoted_symbol_atom("polyline")?;
        let mut shape = Shape::new(ShapeKind::Polyline);
        while !self.at_right() {
            self.need_left()?;
            let head = match &self.current().kind {
                TokKind::Atom(value)
                    if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                {
                    value.clone()
                }
                _ => return Err(self.expecting("pts, uuid, stroke, or fill")),
            };
            match head.as_str() {
                "pts" => {
                    let _ = self.need_unquoted_symbol_atom("pts")?;
                    let mut parsed_points = Vec::new();
                    while !self.at_right() {
                        self.need_left()?;
                        let head = match &self.current().kind {
                            TokKind::Atom(value)
                                if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                            {
                                value.clone()
                            }
                            _ => return Err(self.expecting("xy")),
                        };
                        if head != "xy" {
                            return Err(self.expecting("xy"));
                        }
                        let _ = self.need_unquoted_symbol_atom("xy")?;
                        parsed_points.push(self.parse_xy2("xy")?);
                        self.need_right()?;
                    }
                    shape.points = parsed_points;
                    self.need_right()?;
                }
                "stroke" => {
                    let _ = self.need_unquoted_symbol_atom("stroke")?;
                    shape.has_stroke = true;
                    let mut parsed_stroke = self.parse_stroke()?;
                    if self.require_known_version()? <= 20211123
                        && parsed_stroke.style == StrokeStyle::Default
                    {
                        parsed_stroke.style = StrokeStyle::Dash;
                    }
                    shape.stroke = Some(parsed_stroke);
                }
                "fill" => {
                    let _ = self.need_unquoted_symbol_atom("fill")?;
                    shape.has_fill = true;
                    shape.fill = Some(self.parse_fill()?);
                    Self::fixup_sch_fill_mode(&mut shape.fill, &shape.stroke);
                }
                "uuid" => {
                    let _ = self.need_unquoted_symbol_atom("uuid")?;
                    shape.uuid = Some(self.parse_kiid()?);
                    self.need_right()?;
                }
                _ => {
                    return Err(self.expecting("pts, uuid, stroke, or fill"));
                }
            }
        }
        self.need_right()?;
        Ok(shape)
    }

    fn parse_sch_arc(&mut self) -> Result<Shape, Error> {
        let _ = self.need_unquoted_symbol_atom("arc")?;
        let mut shape = Shape::new(ShapeKind::Arc);
        let mut start_point = [0.0, 0.0];
        let mut mid_point = [0.0, 0.0];
        let mut end_point = [0.0, 0.0];
        while !self.at_right() {
            self.need_left()?;
            let head = match &self.current().kind {
                TokKind::Atom(value)
                    if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                {
                    value.clone()
                }
                _ => return Err(self.expecting("start, mid, end, stroke, fill or uuid")),
            };
            match head.as_str() {
                "start" => {
                    let _ = self.need_unquoted_symbol_atom("start")?;
                    start_point = self.parse_xy2("shape start")?;
                    self.need_right()?;
                }
                "mid" => {
                    let _ = self.need_unquoted_symbol_atom("mid")?;
                    mid_point = self.parse_xy2("shape mid")?;
                    self.need_right()?;
                }
                "end" => {
                    let _ = self.need_unquoted_symbol_atom("end")?;
                    end_point = self.parse_xy2("shape end")?;
                    self.need_right()?;
                }
                "stroke" => {
                    let _ = self.need_unquoted_symbol_atom("stroke")?;
                    shape.has_stroke = true;
                    shape.stroke = Some(self.parse_stroke()?);
                }
                "fill" => {
                    let _ = self.need_unquoted_symbol_atom("fill")?;
                    shape.has_fill = true;
                    shape.fill = Some(self.parse_fill()?);
                    Self::fixup_sch_fill_mode(&mut shape.fill, &shape.stroke);
                }
                "uuid" => {
                    let _ = self.need_unquoted_symbol_atom("uuid")?;
                    shape.uuid = Some(self.parse_raw_kiid()?);
                    self.need_right()?;
                }
                _ => return Err(self.expecting("start, mid, end, stroke, fill or uuid")),
            }
        }
        shape.points[0] = start_point;
        shape.points[1] = mid_point;
        shape.points[2] = end_point;
        crate::model::normalize_arc_winding(&mut shape.points);
        self.need_right()?;
        Ok(shape)
    }

    fn parse_sch_circle(&mut self) -> Result<Shape, Error> {
        let _ = self.need_unquoted_symbol_atom("circle")?;
        let mut shape = Shape::new(ShapeKind::Circle);
        let mut center = [0.0, 0.0];
        let mut radius = 0.0;
        while !self.at_right() {
            self.need_left()?;
            let head = match &self.current().kind {
                TokKind::Atom(value)
                    if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                {
                    value.clone()
                }
                _ => return Err(self.expecting("center, radius, stroke, fill or uuid")),
            };
            match head.as_str() {
                "center" => {
                    let _ = self.need_unquoted_symbol_atom("center")?;
                    center = self.parse_xy2("center")?;
                    self.need_right()?;
                }
                "radius" => {
                    let _ = self.need_unquoted_symbol_atom("radius")?;
                    radius = self.parse_internal_units_atom("radius length")?;
                    self.need_right()?;
                }
                "stroke" => {
                    let _ = self.need_unquoted_symbol_atom("stroke")?;
                    shape.has_stroke = true;
                    shape.stroke = Some(self.parse_stroke()?);
                }
                "fill" => {
                    let _ = self.need_unquoted_symbol_atom("fill")?;
                    shape.has_fill = true;
                    shape.fill = Some(self.parse_fill()?);
                    Self::fixup_sch_fill_mode(&mut shape.fill, &shape.stroke);
                }
                "uuid" => {
                    let _ = self.need_unquoted_symbol_atom("uuid")?;
                    shape.uuid = Some(self.parse_raw_kiid()?);
                    self.need_right()?;
                }
                _ => return Err(self.expecting("center, radius, stroke, fill or uuid")),
            }
        }
        shape.points[0] = center;
        shape.radius = Some(radius);
        self.need_right()?;
        Ok(shape)
    }

    fn parse_sch_rectangle(&mut self) -> Result<Shape, Error> {
        let _ = self.need_unquoted_symbol_atom("rectangle")?;
        let mut shape = Shape::new(ShapeKind::Rectangle);
        while !self.at_right() {
            self.need_left()?;
            let head = match &self.current().kind {
                TokKind::Atom(value)
                    if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                {
                    value.clone()
                }
                _ => return Err(self.expecting("start, end, stroke, fill or uuid")),
            };
            match head.as_str() {
                "start" => {
                    let _ = self.need_unquoted_symbol_atom("start")?;
                    shape.points[0] = self.parse_xy2("start")?;
                    self.need_right()?;
                }
                "end" => {
                    let _ = self.need_unquoted_symbol_atom("end")?;
                    shape.points[1] = self.parse_xy2("end")?;
                    self.need_right()?;
                }
                "radius" => {
                    let _ = self.need_unquoted_symbol_atom("radius")?;
                    shape.corner_radius = Some(self.parse_internal_units_atom("corner radius")?);
                    self.need_right()?;
                }
                "stroke" => {
                    let _ = self.need_unquoted_symbol_atom("stroke")?;
                    shape.has_stroke = true;
                    shape.stroke = Some(self.parse_stroke()?);
                }
                "fill" => {
                    let _ = self.need_unquoted_symbol_atom("fill")?;
                    shape.has_fill = true;
                    shape.fill = Some(self.parse_fill()?);
                    Self::fixup_sch_fill_mode(&mut shape.fill, &shape.stroke);
                }
                "uuid" => {
                    let _ = self.need_unquoted_symbol_atom("uuid")?;
                    shape.uuid = Some(self.parse_raw_kiid()?);
                    self.need_right()?;
                }
                _ => return Err(self.expecting("start, end, stroke, fill or uuid")),
            }
        }
        self.need_right()?;
        Ok(shape)
    }

    fn parse_sch_bezier(&mut self) -> Result<Shape, Error> {
        let _ = self.need_unquoted_symbol_atom("bezier")?;
        let mut shape = Shape::new(ShapeKind::Bezier);
        let mut points = [[0.0, 0.0]; 4];
        while !self.at_right() {
            self.need_left()?;
            let head = match &self.current().kind {
                TokKind::Atom(value)
                    if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                {
                    value.clone()
                }
                _ => return Err(self.expecting("pts, stroke, fill or uuid")),
            };
            match head.as_str() {
                "pts" => {
                    let _ = self.need_unquoted_symbol_atom("pts")?;
                    let mut ii = 0;
                    while !self.at_right() {
                        self.need_left()?;
                        let head = match &self.current().kind {
                            TokKind::Atom(value)
                                if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                            {
                                value.clone()
                            }
                            _ => return Err(self.expecting("xy")),
                        };
                        if head != "xy" {
                            return Err(self.expecting("xy"));
                        }
                        let _ = self.need_unquoted_symbol_atom("xy")?;
                        match ii {
                            0..=3 => points[ii] = self.parse_xy2("xy")?,
                            _ => return Err(self.unexpected("control point")),
                        }
                        ii += 1;
                        self.need_right()?;
                    }
                    self.need_right()?;
                }
                "stroke" => {
                    let _ = self.need_unquoted_symbol_atom("stroke")?;
                    shape.has_stroke = true;
                    shape.stroke = Some(self.parse_stroke()?);
                }
                "fill" => {
                    let _ = self.need_unquoted_symbol_atom("fill")?;
                    shape.has_fill = true;
                    shape.fill = Some(self.parse_fill()?);
                    Self::fixup_sch_fill_mode(&mut shape.fill, &shape.stroke);
                }
                "uuid" => {
                    let _ = self.need_unquoted_symbol_atom("uuid")?;
                    shape.uuid = Some(self.parse_raw_kiid()?);
                    self.need_right()?;
                }
                _ => return Err(self.expecting("pts, stroke, fill or uuid")),
            }
        }
        shape.points = points.into();
        self.need_right()?;
        Ok(shape)
    }

    fn parse_sch_rule_area(&mut self) -> Result<Shape, Error> {
        let _ = self.need_unquoted_symbol_atom("rule_area")?;
        let mut shape = Shape::new(ShapeKind::RuleArea);
        while !self.at_right() {
            self.need_left()?;
            let head = match &self.current().kind {
                TokKind::Atom(value)
                    if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                {
                    value.clone()
                }
                _ => {
                    return Err(
                        self.expecting("exclude_from_sim, on_board, in_bom, dnp, or polyline")
                    );
                }
            };
            match head.as_str() {
                "polyline" => {
                    let polyline = self.parse_sch_polyline()?;
                    shape.points = polyline.points;
                    shape.has_stroke = polyline.has_stroke;
                    shape.has_fill = polyline.has_fill;
                    shape.stroke = polyline.stroke;
                    shape.fill = polyline.fill;
                    shape.uuid = polyline.uuid;
                }
                "exclude_from_sim" => {
                    let _ = self.need_unquoted_symbol_atom("exclude_from_sim")?;
                    shape.excluded_from_sim = self.parse_bool_atom("exclude_from_sim")?;
                    self.need_right()?;
                }
                "in_bom" => {
                    let _ = self.need_unquoted_symbol_atom("in_bom")?;
                    shape.in_bom = self.parse_bool_atom("in_bom")?;
                    self.need_right()?;
                }
                "on_board" => {
                    let _ = self.need_unquoted_symbol_atom("on_board")?;
                    shape.on_board = self.parse_bool_atom("on_board")?;
                    self.need_right()?;
                }
                "dnp" => {
                    let _ = self.need_unquoted_symbol_atom("dnp")?;
                    shape.dnp = self.parse_bool_atom("dnp")?;
                    self.need_right()?;
                }
                _ => {
                    return Err(
                        self.expecting("exclude_from_sim, on_board, in_bom, dnp, or polyline")
                    );
                }
            }
        }
        self.need_right()?;
        Ok(shape)
    }

    // Upstream parity: local owner for KiCad's `parseSchematicSymbol()`. This routine is close to
    // upstream on broad child ownership and branch shape, but it is not 1:1 yet: upstream still
    // mutates the live value/footprint fields while walking nested `instances`, whereas the Rust
    // tree preserves that payload on local instances and relies on later loader-side selected
    // occurrence refresh to apply live field state. Remaining divergence is therefore still partly
    // parser-time instance mutation timing, not only later loader-side occurrence refresh.
    fn parse_schematic_symbol(&mut self) -> Result<Symbol, Error> {
        let _ = self.need_unquoted_symbol_atom("symbol")?;
        let mut symbol = Symbol::new();
        let mut lib_name = None;
        symbol.fields_autoplaced = FieldAutoplacement::None;

        while !self.at_right() {
            self.need_left()?;
            let head = match &self.current().kind {
                TokKind::Atom(value)
                    if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                {
                    value.clone()
                }
                _ => {
                    return Err(self.expecting(
                        "lib_id, lib_name, at, mirror, uuid, exclude_from_sim, on_board, in_bom, dnp, default_instance, property, pin, or instances",
                    ))
                }
            };
            match head.as_str() {
                "lib_name" => {
                    let _ = self.need_unquoted_symbol_atom("lib_name")?;
                    lib_name = Some(
                        self.need_symbol_atom("lib_name")
                            .map_err(|_| self.error_here("Invalid symbol library name"))?
                            .replace("{slash}", "/"),
                    );
                    self.need_right()?;
                }
                "lib_id" => {
                    let _ = self.need_unquoted_symbol_atom("lib_id")?;
                    let raw = self.need_symbol_or_number_atom("symbol|number")?;
                    let normalized = raw.replace("{slash}", "/");

                    if let Some(ch) = Self::find_invalid_lib_id_char(&normalized) {
                        return Err(self.error_here(format!(
                            "Symbol {normalized} contains invalid character '{ch}'"
                        )));
                    }

                    if !Self::is_valid_lib_id_shape(&normalized) {
                        return Err(self.error_here("Invalid symbol library ID"));
                    }

                    symbol.lib_id = normalized;
                    self.need_right()?;
                }
                "at" => {
                    let _ = self.need_unquoted_symbol_atom("at")?;
                    let pos = self.parse_xy2("symbol at")?;
                    let angle = self.parse_f64_atom("symbol orientation")?;
                    match angle as i32 {
                        0 | 90 | 180 | 270 => {
                            symbol.set_position(pos);
                            symbol.set_angle(angle);
                        }
                        _ => return Err(self.expecting("0, 90, 180, or 270")),
                    }
                    self.need_right()?;
                }
                "mirror" => {
                    let _ = self.need_unquoted_symbol_atom("mirror")?;
                    let axis = self.need_unquoted_symbol_atom("x or y")?;
                    symbol.mirror = Some(match axis.as_str() {
                        "x" => MirrorAxis::X,
                        "y" => MirrorAxis::Y,
                        _ => return Err(self.expecting("x or y")),
                    });
                    self.need_right()?;
                }
                "convert" | "body_style" => {
                    let _ = self.need_unquoted_symbol_atom(&head)?;
                    symbol.body_style = Some(self.parse_i32_atom("symbol body style")?);
                    self.need_right()?;
                }
                "unit" => {
                    let _ = self.need_unquoted_symbol_atom("unit")?;
                    symbol.unit = Some(self.parse_i32_atom("symbol unit")?);
                    self.need_right()?;
                }
                "exclude_from_sim" => {
                    let _ = self.need_unquoted_symbol_atom("exclude_from_sim")?;
                    symbol.excluded_from_sim = self.parse_bool_atom("exclude_from_sim")?;
                    self.need_right()?;
                }
                "in_bom" => {
                    let _ = self.need_unquoted_symbol_atom("in_bom")?;
                    symbol.in_bom = self.parse_bool_atom("in_bom")?;
                    self.need_right()?;
                }
                "on_board" => {
                    let _ = self.need_unquoted_symbol_atom("on_board")?;
                    symbol.on_board = self.parse_bool_atom("on_board")?;
                    self.need_right()?;
                }
                "in_pos_files" => {
                    let _ = self.need_unquoted_symbol_atom("in_pos_files")?;
                    symbol.in_pos_files = self.parse_bool_atom("in_pos_files")?;
                    self.need_right()?;
                }
                "dnp" => {
                    let _ = self.need_unquoted_symbol_atom("dnp")?;
                    symbol.dnp = self.parse_bool_atom("dnp")?;
                    self.need_right()?;
                }
                "fields_autoplaced" => {
                    let _ = self.need_unquoted_symbol_atom("fields_autoplaced")?;
                    if self.parse_maybe_absent_bool(true)? {
                        symbol.fields_autoplaced = FieldAutoplacement::Auto;
                    }
                }
                "uuid" => {
                    let _ = self.need_unquoted_symbol_atom("uuid")?;
                    symbol.uuid = Some(self.parse_kiid()?);
                    self.need_right()?;
                }
                "default_instance" => {
                    let _ = self.need_unquoted_symbol_atom("default_instance")?;
                    while !self.at_right() {
                        self.need_left()?;
                        match self
                            .need_unquoted_symbol_atom("reference, unit, value or footprint")?
                            .as_str()
                        {
                            "reference" => {
                                let _ = self.need_symbol_atom("symbol")?;
                                self.need_right()?;
                            }
                            "unit" => {
                                let _ = self.parse_i32_atom("symbol unit")?;
                                self.need_right()?;
                            }
                            "value" => {
                                let parsed = {
                                    let value = self.need_symbol_atom("symbol")?;
                                    if self
                                        .require_known_version()
                                        .unwrap_or(SEXPR_SCHEMATIC_FILE_VERSION)
                                        < VERSION_EMPTY_TILDE_IS_EMPTY
                                        && value == "~"
                                    {
                                        String::new()
                                    } else {
                                        value
                                    }
                                };
                                let existing = symbol
                                    .properties
                                    .iter_mut()
                                    .find(|property| property.kind == PropertyKind::SymbolValue)
                                    .expect("placed symbols start with mandatory fields");
                                existing.id =
                                    PropertyKind::SymbolValue.default_field_id().or(existing.id);
                                existing.key =
                                    PropertyKind::SymbolValue.canonical_key().to_string();
                                existing.value = parsed;
                                self.need_right()?;
                            }
                            "footprint" => {
                                let parsed = {
                                    let value = self.need_symbol_atom("symbol")?;
                                    if self
                                        .require_known_version()
                                        .unwrap_or(SEXPR_SCHEMATIC_FILE_VERSION)
                                        < VERSION_EMPTY_TILDE_IS_EMPTY
                                        && value == "~"
                                    {
                                        String::new()
                                    } else {
                                        value
                                    }
                                };
                                let existing = symbol
                                    .properties
                                    .iter_mut()
                                    .find(|property| property.kind == PropertyKind::SymbolFootprint)
                                    .expect("placed symbols start with mandatory fields");
                                existing.id = PropertyKind::SymbolFootprint
                                    .default_field_id()
                                    .or(existing.id);
                                existing.key =
                                    PropertyKind::SymbolFootprint.canonical_key().to_string();
                                existing.value = parsed;
                                self.need_right()?;
                            }
                            _ => {
                                return Err(self.expecting("reference, unit, value or footprint"));
                            }
                        }
                    }
                    self.need_right()?;
                }
                "instances" => {
                    let _ = self.need_unquoted_symbol_atom("instances")?;
                    while !self.at_right() {
                        self.need_left()?;
                        let head = match &self.current().kind {
                            TokKind::Atom(value)
                                if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                            {
                                value.clone()
                            }
                            _ => return Err(self.expecting("project")),
                        };
                        if head != "project" {
                            return Err(self.expecting("project"));
                        }
                        let _ = self.need_unquoted_symbol_atom("project")?;
                        let project = self.need_symbol_atom("symbol")?;
                        while !self.at_right() {
                            self.need_left()?;
                            let head = match &self.current().kind {
                                TokKind::Atom(value)
                                    if matches!(
                                        self.current().atom_class,
                                        Some(AtomClass::Symbol)
                                    ) =>
                                {
                                    value.clone()
                                }
                                _ => return Err(self.expecting("path")),
                            };
                            if head != "path" {
                                return Err(self.expecting("path"));
                            }
                            let _ = self.need_unquoted_symbol_atom("path")?;
                            let path = self.need_symbol_atom("symbol")?;
                            let mut instance = SymbolLocalInstance {
                                project: project.clone(),
                                path,
                                reference: None,
                                unit: Some(1),
                                value: None,
                                footprint: None,
                                variants: BTreeMap::new(),
                            };
                            while !self.at_right() {
                                self.need_left()?;
                                let child = match &self.current().kind {
                                    TokKind::Atom(value)
                                        if matches!(
                                            self.current().atom_class,
                                            Some(AtomClass::Symbol)
                                        ) =>
                                    {
                                        value.clone()
                                    }
                                    _ => {
                                        return Err(self.expecting(
                                            "reference, unit, value, footprint, or variant",
                                        ));
                                    }
                                };
                                match child.as_str() {
                                    "reference" => {
                                        let _ = self.need_unquoted_symbol_atom("reference")?;
                                        instance.reference = Some(self.need_symbol_atom("symbol")?);
                                        self.need_right()?;
                                    }
                                    "unit" => {
                                        let _ = self.need_unquoted_symbol_atom("unit")?;
                                        instance.unit = Some(self.parse_i32_atom("symbol unit")?);
                                        self.need_right()?;
                                    }
                                    "value" => {
                                        let _ = self.need_unquoted_symbol_atom("value")?;
                                        let parsed = {
                                            let value = self.need_symbol_atom("symbol")?;
                                            if self
                                                .require_known_version()
                                                .unwrap_or(SEXPR_SCHEMATIC_FILE_VERSION)
                                                < VERSION_EMPTY_TILDE_IS_EMPTY
                                                && value == "~"
                                            {
                                                String::new()
                                            } else {
                                                value
                                            }
                                        };
                                        // upstream: per-symbol instance value
                                        //   applies directly at parse time
                                        //   (SetValueFieldText), last entry wins
                                        symbol.set_field_text(
                                            crate::model::PropertyKind::SymbolValue,
                                            parsed.clone(),
                                        );
                                        instance.value = Some(parsed);
                                        self.need_right()?;
                                    }
                                    "footprint" => {
                                        let _ = self.need_unquoted_symbol_atom("footprint")?;
                                        let parsed = {
                                            let value = self.need_symbol_atom("symbol")?;
                                            if self
                                                .require_known_version()
                                                .unwrap_or(SEXPR_SCHEMATIC_FILE_VERSION)
                                                < VERSION_EMPTY_TILDE_IS_EMPTY
                                                && value == "~"
                                            {
                                                String::new()
                                            } else {
                                                value
                                            }
                                        };
                                        // upstream: per-symbol instance footprint
                                        //   applies directly at parse time
                                        //   (SetFootprintFieldText), last wins
                                        symbol.set_field_text(
                                            crate::model::PropertyKind::SymbolFootprint,
                                            parsed.clone(),
                                        );
                                        instance.footprint = Some(parsed);
                                        self.need_right()?;
                                    }
                                    "variant" => {
                                        let _ = self.need_unquoted_symbol_atom("variant")?;
                                        let mut variant = ItemVariant {
                                            name: String::new(),
                                            dnp: symbol.dnp,
                                            excluded_from_sim: symbol.excluded_from_sim,
                                            in_bom: symbol.in_bom,
                                            on_board: symbol.on_board,
                                            in_pos_files: symbol.in_pos_files,
                                            fields: BTreeMap::new(),
                                        };

                                        while !self.at_right() {
                                            self.need_left()?;
                                            let variant_head = match &self.current().kind {
                                                TokKind::Atom(value)
                                                    if matches!(
                                                        self.current().atom_class,
                                                        Some(AtomClass::Symbol)
                                                    ) =>
                                                {
                                                    value.clone()
                                                }
                                                _ => {
                                                    return Err(self.expecting(
                                                        "dnp, exclude_from_sim, field, in_bom, in_pos_files, name, or on_board",
                                                    ))
                                                }
                                            };
                                            match variant_head.as_str() {
                                                "name" => {
                                                    let _ =
                                                        self.need_unquoted_symbol_atom("name")?;
                                                    variant.name = self
                                                        .need_symbol_atom("symbol")
                                                        .map_err(|_| {
                                                            self.error_here("Invalid variant name")
                                                        })?;
                                                    self.need_right()?;
                                                }
                                                "dnp" => {
                                                    let _ =
                                                        self.need_unquoted_symbol_atom("dnp")?;
                                                    variant.dnp = self.parse_bool_atom("dnp")?;
                                                    self.need_right()?;
                                                }
                                                "exclude_from_sim" => {
                                                    let _ = self.need_unquoted_symbol_atom(
                                                        "exclude_from_sim",
                                                    )?;
                                                    variant.excluded_from_sim =
                                                        self.parse_bool_atom("exclude_from_sim")?;
                                                    self.need_right()?;
                                                }
                                                "in_bom" => {
                                                    let _ =
                                                        self.need_unquoted_symbol_atom("in_bom")?;
                                                    variant.in_bom =
                                                        self.parse_bool_atom("in_bom")?;
                                                    if self.require_known_version()?
                                                        < VERSION_VARIANT_IN_BOM_FIX
                                                    {
                                                        variant.in_bom = !variant.in_bom;
                                                    }
                                                    self.need_right()?;
                                                }
                                                "on_board" => {
                                                    let _ =
                                                        self.need_unquoted_symbol_atom("on_board")?;
                                                    variant.on_board =
                                                        self.parse_bool_atom("on_board")?;
                                                    self.need_right()?;
                                                }
                                                "in_pos_files" => {
                                                    let _ = self.need_unquoted_symbol_atom(
                                                        "in_pos_files",
                                                    )?;
                                                    variant.in_pos_files =
                                                        self.parse_bool_atom("in_pos_files")?;
                                                    self.need_right()?;
                                                }
                                                "field" => {
                                                    let _ =
                                                        self.need_unquoted_symbol_atom("field")?;
                                                    let mut field_name = String::new();
                                                    let mut field_value = String::new();

                                                    while !self.at_right() {
                                                        self.need_left()?;
                                                        let field_head = match &self.current().kind
                                                        {
                                                            TokKind::Atom(value)
                                                                if matches!(
                                                                    self.current().atom_class,
                                                                    Some(AtomClass::Symbol)
                                                                ) =>
                                                            {
                                                                value.clone()
                                                            }
                                                            _ => {
                                                                return Err(
                                                                    self.expecting("name or value")
                                                                );
                                                            }
                                                        };
                                                        match field_head.as_str() {
                                                            "name" => {
                                                                let _ = self
                                                                    .need_unquoted_symbol_atom(
                                                                        "name",
                                                                    )?;
                                                                field_name = self
                                                                    .need_symbol_atom("symbol")
                                                                    .map_err(|_| {
                                                                        self.error_here(
                                                                            "Invalid variant field name",
                                                                        )
                                                                    })?;
                                                                self.need_right()?;
                                                            }
                                                            "value" => {
                                                                let _ = self
                                                                    .need_unquoted_symbol_atom(
                                                                        "value",
                                                                    )?;
                                                                field_value = self
                                                                    .need_symbol_atom("symbol")
                                                                    .map_err(|_| {
                                                                        self.error_here(
                                                                            "Invalid variant field value",
                                                                        )
                                                                    })?;
                                                                self.need_right()?;
                                                            }
                                                            _ => {
                                                                return Err(
                                                                    self.expecting("name or value")
                                                                );
                                                            }
                                                        }
                                                    }

                                                    variant.fields.insert(field_name, field_value);
                                                    self.need_right()?;
                                                }
                                                _ => {
                                                    return Err(self.expecting(
                                                        "dnp, exclude_from_sim, field, in_bom, in_pos_files, name, or on_board",
                                                    ));
                                                }
                                            }
                                            instance
                                                .variants
                                                .insert(variant.name.clone(), variant.clone());
                                        }
                                        self.need_right()?;
                                    }
                                    _ => {
                                        return Err(self.expecting(
                                            "reference, unit, value, footprint, or variant",
                                        ));
                                    }
                                }
                            }
                            self.need_right()?;

                            symbol
                                .instances
                                .retain(|existing| existing.path != instance.path);

                            symbol.instances.push(instance.clone());

                            if symbol.instances.len() == 1 {
                                if let Some(reference) = instance.reference.clone() {
                                    let existing = symbol
                                        .properties
                                        .iter_mut()
                                        .find(|property| {
                                            property.kind == PropertyKind::SymbolReference
                                        })
                                        .expect("placed symbols start with mandatory fields");
                                    existing.id = PropertyKind::SymbolReference
                                        .default_field_id()
                                        .or(existing.id);
                                    existing.key =
                                        PropertyKind::SymbolReference.canonical_key().to_string();
                                    existing.value = reference;
                                    symbol.update_prefix_from_reference();
                                }

                                symbol.unit = instance.unit;
                            }
                        }
                        self.need_right()?;
                    }
                    self.need_right()?;
                }
                "property" => {
                    let property = self.parse_sch_field(FieldParent::Symbol(&symbol))?;
                    if property.key == SIM_LEGACY_ENABLE_FIELD_V7 {
                        symbol.excluded_from_sim = legacy_sim_enable_disables(&property.value);
                        continue;
                    }
                    if property.key == SIM_LEGACY_ENABLE_FIELD {
                        symbol.excluded_from_sim = property.value == "N";
                        continue;
                    }

                    if matches!(
                        property.kind,
                        PropertyKind::SymbolReference
                            | PropertyKind::SymbolValue
                            | PropertyKind::SymbolFootprint
                            | PropertyKind::SymbolDatasheet
                            | PropertyKind::SymbolDescription
                    ) {
                        let existing = symbol
                            .properties
                            .iter_mut()
                            .find(|existing| existing.kind == property.kind)
                            .expect("placed symbols start with mandatory fields");
                        let kind = property.kind;
                        *existing = property;
                        if kind == PropertyKind::SymbolReference {
                            symbol.update_prefix_from_reference();
                        }
                    } else if let Some(existing) = symbol
                        .properties
                        .iter_mut()
                        .find(|existing| existing.key == property.key)
                    {
                        *existing = property;
                    } else {
                        symbol.properties.push(property);
                    }
                }
                "pin" => {
                    let _ = self.need_unquoted_symbol_atom("pin")?;
                    let mut pin = SymbolPin::new(self.need_symbol_atom("symbol")?);
                    while !self.at_right() {
                        self.need_left()?;
                        match self
                            .need_unquoted_symbol_atom("alternate or uuid")?
                            .as_str()
                        {
                            "alternate" => {
                                pin.alternate = Some(self.need_symbol_atom("symbol")?);
                                self.need_right()?;
                            }
                            "uuid" => {
                                if self.require_known_version()? >= VERSION_SYMBOL_PIN_UUID {
                                    pin.uuid = Some(self.parse_kiid_atom("symbol", true)?);
                                } else {
                                    let _ = self.need_symbol_atom("symbol")?;
                                }
                                self.need_right()?;
                            }
                            _ => return Err(self.expecting("alternate or uuid")),
                        }
                    }
                    self.need_right()?;
                    symbol.pins.push(pin);
                }
                _ => {
                    return Err(self.expecting(
                        "lib_id, lib_name, at, mirror, uuid, exclude_from_sim, on_board, in_bom, dnp, default_instance, property, pin, or instances",
                    ));
                }
            }
        }

        symbol.lib_name = lib_name.filter(|name| name != &symbol.lib_id);
        self.need_right()?;
        // upstream: EE_RTREE insert-time field boxes are measured
        //   from this parse-time state during Append()
        symbol.capture_parse_time_state();
        Ok(symbol)
    }

    // Upstream parity: local owner for KiCad's `parseSheet()`. This routine is not a 1:1 C++
    // boundary because the Rust tree keeps sheet-field accumulation and later loaded-sheet-path
    // propagation on local carriers, but it preserves the same broad parse-time ownership for
    // sheet geometry, mandatory-field parsing, pin construction, and nested `instances` payload
    // collection. Remaining divergence is mainly in later loader-side page/occurrence handling and
    // the reduced local representation behind that path, not the basic parse-time sheet
    // construction flow.
    fn parse_sch_sheet(&mut self) -> Result<Sheet, Error> {
        let _ = self.need_unquoted_symbol_atom("sheet")?;
        let mut sheet = Sheet::new();
        sheet.fields_autoplaced = FieldAutoplacement::None;
        let mut properties: Vec<Property> = Vec::new();
        while !self.at_right() {
            self.need_left()?;
            let head = match &self.current().kind {
                TokKind::Atom(value)
                    if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                {
                    value.clone()
                }
                _ => {
                    return Err(self.expecting(
                        "at, size, stroke, background, instances, uuid, property, or pin",
                    ));
                }
            };
            match head.as_str() {
                "at" => {
                    let _ = self.need_unquoted_symbol_atom("at")?;
                    sheet.set_position(self.parse_xy2("sheet at")?);
                    self.need_right()?;
                }
                "size" => {
                    let _ = self.need_unquoted_symbol_atom("size")?;
                    sheet.set_size([
                        self.parse_internal_units_atom("sheet width")?,
                        self.parse_internal_units_atom("sheet height")?,
                    ]);
                    self.need_right()?;
                }
                "exclude_from_sim" => {
                    let _ = self.need_unquoted_symbol_atom("exclude_from_sim")?;
                    sheet.excluded_from_sim = self.parse_bool_atom("exclude_from_sim")?;
                    self.need_right()?;
                }
                "in_bom" => {
                    let _ = self.need_unquoted_symbol_atom("in_bom")?;
                    sheet.in_bom = self.parse_bool_atom("in_bom")?;
                    self.need_right()?;
                }
                "on_board" => {
                    let _ = self.need_unquoted_symbol_atom("on_board")?;
                    sheet.on_board = self.parse_bool_atom("on_board")?;
                    self.need_right()?;
                }
                "dnp" => {
                    let _ = self.need_unquoted_symbol_atom("dnp")?;
                    sheet.dnp = self.parse_bool_atom("dnp")?;
                    self.need_right()?;
                }
                "fields_autoplaced" => {
                    let _ = self.need_unquoted_symbol_atom("fields_autoplaced")?;
                    if self.parse_maybe_absent_bool(true)? {
                        sheet.fields_autoplaced = FieldAutoplacement::Auto;
                    }
                }
                "stroke" => {
                    let _ = self.need_unquoted_symbol_atom("stroke")?;
                    let stroke = self.parse_stroke()?;
                    sheet.border_width = stroke.width.unwrap_or(0.0);
                    sheet.border_color = stroke.color;
                }
                "fill" => {
                    let _ = self.need_unquoted_symbol_atom("fill")?;
                    let fill = self.parse_fill()?;
                    sheet.background_color = fill.color;
                }
                "uuid" => {
                    let _ = self.need_unquoted_symbol_atom("uuid")?;
                    sheet.uuid = Some(self.parse_kiid()?);
                    self.need_right()?;
                }
                "property" => {
                    let mut property = self.parse_sch_field(FieldParent::Sheet(&sheet))?;
                    if self
                        .require_known_version()
                        .unwrap_or(SEXPR_SCHEMATIC_FILE_VERSION)
                        <= VERSION_WRONG_SHEET_FIELD_IDS
                    {
                        if properties.is_empty() {
                            property.key = "Sheetname".to_string();
                            property.kind = PropertyKind::SheetName;
                            property.id = PropertyKind::SheetName.default_field_id();
                        } else {
                            property.key = "Sheetfile".to_string();
                            property.kind = PropertyKind::SheetFile;
                            property.id = PropertyKind::SheetFile.default_field_id();
                        }
                    }
                    properties.push(property);
                }
                "pin" => {
                    sheet.pins.push(self.parse_sch_sheet_pin(&sheet)?);
                }
                "instances" => {
                    let _ = self.need_unquoted_symbol_atom("instances")?;
                    let mut instances: Vec<SheetLocalInstance> = Vec::new();
                    while !self.at_right() {
                        self.need_left()?;
                        let head = match &self.current().kind {
                            TokKind::Atom(value)
                                if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                            {
                                value.clone()
                            }
                            _ => return Err(self.expecting("project")),
                        };
                        if head != "project" {
                            return Err(self.expecting("project"));
                        }
                        let _ = self.need_unquoted_symbol_atom("project")?;
                        let project = self.need_symbol_atom("symbol")?;
                        while !self.at_right() {
                            self.need_left()?;
                            let head = match &self.current().kind {
                                TokKind::Atom(value)
                                    if matches!(
                                        self.current().atom_class,
                                        Some(AtomClass::Symbol)
                                    ) =>
                                {
                                    value.clone()
                                }
                                _ => return Err(self.expecting("path")),
                            };
                            if head != "path" {
                                return Err(self.expecting("path"));
                            }
                            let _ = self.need_unquoted_symbol_atom("path")?;
                            let path = self.need_symbol_atom("symbol")?;
                            let mut instance = SheetLocalInstance {
                                project: project.clone(),
                                path,
                                page: None,
                                variants: BTreeMap::new(),
                            };
                            while !self.at_right() {
                                self.need_left()?;
                                let child = match &self.current().kind {
                                    TokKind::Atom(value)
                                        if matches!(
                                            self.current().atom_class,
                                            Some(AtomClass::Symbol)
                                        ) =>
                                    {
                                        value.clone()
                                    }
                                    _ => return Err(self.expecting("page or variant")),
                                };
                                match child.as_str() {
                                    "page" => {
                                        let _ = self.need_unquoted_symbol_atom("page")?;
                                        let mut parsed_page = self.need_symbol_atom("symbol")?;

                                        if parsed_page.is_empty() {
                                            parsed_page = "#".to_string();
                                        } else {
                                            parsed_page.retain(|ch| {
                                                !matches!(ch, '\r' | '\n' | '\t' | ' ')
                                            });
                                        }

                                        instance.page = Some(parsed_page);
                                        self.need_right()?;
                                    }
                                    "variant" => {
                                        let _ = self.need_unquoted_symbol_atom("variant")?;
                                        let mut variant = ItemVariant {
                                            name: String::new(),
                                            dnp: sheet.dnp,
                                            excluded_from_sim: sheet.excluded_from_sim,
                                            in_bom: sheet.in_bom,
                                            on_board: sheet.on_board,
                                            in_pos_files: false,
                                            fields: BTreeMap::new(),
                                        };

                                        while !self.at_right() {
                                            self.need_left()?;
                                            let variant_head = match &self.current().kind {
                                                TokKind::Atom(value)
                                                    if matches!(
                                                        self.current().atom_class,
                                                        Some(AtomClass::Symbol)
                                                    ) =>
                                                {
                                                    value.clone()
                                                }
                                                _ => {
                                                    return Err(self.expecting(
                                                        "dnp, exclude_from_sim, field, in_bom, in_pos_files, name, or on_board",
                                                    ))
                                                }
                                            };
                                            match variant_head.as_str() {
                                                "name" => {
                                                    let _ =
                                                        self.need_unquoted_symbol_atom("name")?;
                                                    variant.name = self
                                                        .need_symbol_atom("symbol")
                                                        .map_err(|_| {
                                                            self.error_here("Invalid variant name")
                                                        })?;
                                                    self.need_right()?;
                                                }
                                                "dnp" => {
                                                    let _ =
                                                        self.need_unquoted_symbol_atom("dnp")?;
                                                    variant.dnp = self.parse_bool_atom("dnp")?;
                                                    self.need_right()?;
                                                }
                                                "exclude_from_sim" => {
                                                    let _ = self.need_unquoted_symbol_atom(
                                                        "exclude_from_sim",
                                                    )?;
                                                    variant.excluded_from_sim =
                                                        self.parse_bool_atom("exclude_from_sim")?;
                                                    self.need_right()?;
                                                }
                                                "in_bom" => {
                                                    let _ =
                                                        self.need_unquoted_symbol_atom("in_bom")?;
                                                    variant.in_bom =
                                                        self.parse_bool_atom("in_bom")?;
                                                    if self.require_known_version()?
                                                        < VERSION_VARIANT_IN_BOM_FIX
                                                    {
                                                        variant.in_bom = !variant.in_bom;
                                                    }
                                                    self.need_right()?;
                                                }
                                                "on_board" => {
                                                    let _ =
                                                        self.need_unquoted_symbol_atom("on_board")?;
                                                    variant.on_board =
                                                        self.parse_bool_atom("on_board")?;
                                                    self.need_right()?;
                                                }
                                                "in_pos_files" => {
                                                    let _ = self.need_unquoted_symbol_atom(
                                                        "in_pos_files",
                                                    )?;
                                                    variant.in_pos_files =
                                                        self.parse_bool_atom("in_pos_files")?;
                                                    self.need_right()?;
                                                }
                                                "field" => {
                                                    let _ =
                                                        self.need_unquoted_symbol_atom("field")?;
                                                    let mut field_name = String::new();
                                                    let mut field_value = String::new();

                                                    while !self.at_right() {
                                                        self.need_left()?;
                                                        let field_head = match &self.current().kind
                                                        {
                                                            TokKind::Atom(value)
                                                                if matches!(
                                                                    self.current().atom_class,
                                                                    Some(AtomClass::Symbol)
                                                                ) =>
                                                            {
                                                                value.clone()
                                                            }
                                                            _ => {
                                                                return Err(
                                                                    self.expecting("name or value")
                                                                );
                                                            }
                                                        };
                                                        match field_head.as_str() {
                                                            "name" => {
                                                                let _ = self
                                                                    .need_unquoted_symbol_atom(
                                                                        "name",
                                                                    )?;
                                                                field_name = self
                                                                    .need_symbol_atom("symbol")
                                                                    .map_err(|_| {
                                                                        self.error_here(
                                                                            "Invalid variant field name",
                                                                        )
                                                                    })?;
                                                                self.need_right()?;
                                                            }
                                                            "value" => {
                                                                let _ = self
                                                                    .need_unquoted_symbol_atom(
                                                                        "value",
                                                                    )?;
                                                                field_value = self
                                                                    .need_symbol_atom("symbol")
                                                                    .map_err(|_| {
                                                                        self.error_here(
                                                                            "Invalid variant field value",
                                                                        )
                                                                    })?;
                                                                self.need_right()?;
                                                            }
                                                            _ => {
                                                                return Err(
                                                                    self.expecting("name or value")
                                                                );
                                                            }
                                                        }
                                                    }

                                                    variant.fields.insert(field_name, field_value);
                                                    self.need_right()?;
                                                }
                                                _ => {
                                                    return Err(self.expecting(
                                                        "dnp, exclude_from_sim, field, in_bom, in_pos_files, name, or on_board",
                                                    ));
                                                }
                                            }
                                            instance
                                                .variants
                                                .insert(variant.name.clone(), variant.clone());
                                        }
                                        self.need_right()?;
                                    }
                                    _ => return Err(self.expecting("page or variant")),
                                }
                            }
                            self.need_right()?;
                            instances.push(instance);
                        }
                        self.need_right()?;
                    }
                    sheet.instances = instances;
                    self.need_right()?;
                }
                _ => {
                    return Err(self.expecting(
                        "at, size, stroke, background, instances, uuid, property, or pin",
                    ));
                }
            }
        }

        sheet.properties = properties;

        if sheet.name().is_none() {
            return Err(self.error_here("Missing sheet name property"));
        }
        if sheet.filename().is_none() {
            return Err(self.error_here("Missing sheet file property"));
        }

        self.need_right()?;
        Ok(sheet)
    }

    fn parse_sch_sheet_pin(&mut self, sheet: &Sheet) -> Result<SheetPin, Error> {
        let _ = self.need_unquoted_symbol_atom("pin")?;
        let name = self
            .need_symbol_atom("sheet pin name")
            .map_err(|_| self.error_here("Invalid sheet pin name"))?;
        if name.is_empty() {
            return Err(self.error_here("Empty sheet pin name"));
        }
        let mut sheet_pin = SheetPin::new(name, sheet);

        let shape = match &self.current().kind {
            TokKind::Atom(value)
                if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
            {
                let out = value.clone();
                self.idx += 1;
                out
            }
            _ => return Err(self.expecting("input, output, bidirectional, tri_state, or passive")),
        };

        match shape.as_str() {
            "input" => sheet_pin.shape = SheetPinShape::Input,
            "output" => sheet_pin.shape = SheetPinShape::Output,
            "bidirectional" => sheet_pin.shape = SheetPinShape::Bidirectional,
            "tri_state" => sheet_pin.shape = SheetPinShape::TriState,
            "passive" => sheet_pin.shape = SheetPinShape::Unspecified,
            _ => {
                return Err(self.expecting("input, output, bidirectional, tri_state, or passive"));
            }
        }

        while !self.at_right() {
            self.need_left()?;
            let head = match &self.current().kind {
                TokKind::Atom(value)
                    if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                {
                    value.clone()
                }
                _ => return Err(self.expecting("at, uuid or effects")),
            };
            match head.as_str() {
                "at" => {
                    let _ = self.need_unquoted_symbol_atom("at")?;
                    let at = self.parse_xy2("sheet pin at")?;
                    let parsed_side = match self.parse_f64_atom("sheet pin angle (side)")? {
                        0.0 => SheetSide::Right,
                        90.0 => SheetSide::Top,
                        180.0 => SheetSide::Left,
                        270.0 => SheetSide::Bottom,
                        _ => return Err(self.expecting("0, 90, 180, or 270")),
                    };
                    sheet_pin.at = at;
                    sheet_pin.constrain_on_sheet_edge(sheet.at, sheet.size, true);
                    sheet_pin.set_side_with_sheet_geometry(sheet.at, sheet.size, parsed_side);
                    self.need_right()?;
                }
                "uuid" => {
                    let _ = self.need_unquoted_symbol_atom("uuid")?;
                    sheet_pin.uuid = Some(self.parse_kiid()?);
                    self.need_right()?;
                }
                "effects" => {
                    self.parse_eda_text(ParsedEdaTextOwner::sheet_pin(&mut sheet_pin), true, true)?;
                }
                _ => return Err(self.expecting("at, uuid or effects")),
            }
        }

        self.need_right()?;
        Ok(sheet_pin)
    }

    fn parse_sch_sheet_instances(&mut self) -> Result<(), Error> {
        let _ = self.need_unquoted_symbol_atom("sheet_instances")?;
        while !self.at_right() {
            self.need_left()?;
            let head = match &self.current().kind {
                TokKind::Atom(value)
                    if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                {
                    value.clone()
                }
                _ => return Err(self.expecting("path")),
            };
            if head != "path" {
                return Err(self.expecting("path"));
            }
            let _ = self.need_unquoted_symbol_atom("path")?;
            let raw_path = self.need_symbol_atom("symbol")?;
            let mut instance = SheetInstance {
                // KIID_PATH( FromUTF8() ) drops empty segments, so "/" is the empty root path.
                path: kiid_path_as_string(&raw_path),
                page: None,
            };

            if self.require_known_version()? < VERSION_SHEET_INSTANCE_ROOT_PATH {
                if let Some(root_uuid) = self.root_uuid.as_ref() {
                    let prefix = format!("/{root_uuid}");

                    instance.path = if instance.path.is_empty() {
                        prefix
                    } else if crate::loader::path_is_self_or_descendant(&instance.path, &prefix)
                    {
                        instance.path
                    } else if instance.path.starts_with('/') {
                        format!("{prefix}{}", instance.path)
                    } else {
                        format!("{prefix}/{}", instance.path)
                    };
                }
            }

            while !self.at_right() {
                self.need_left()?;
                let child = match &self.current().kind {
                    TokKind::Atom(value)
                        if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                    {
                        value.clone()
                    }
                    _ => return Err(self.expecting("path or page")),
                };
                match child.as_str() {
                    "page" => {
                        let _ = self.need_unquoted_symbol_atom("page")?;
                        let raw_page = self.need_symbol_atom("symbol")?;
                        let mut parsed_page = raw_page.clone();
                        let mut replacements = 0usize;

                        if parsed_page.is_empty() {
                            parsed_page = "#".to_string();
                            replacements += 1;
                        } else {
                            let original_len = parsed_page.chars().count();
                            parsed_page.retain(|ch| !matches!(ch, '\r' | '\n' | '\t' | ' '));
                            replacements +=
                                original_len.saturating_sub(parsed_page.chars().count());
                        }

                        if replacements > 0 {
                            self.screen.content_modified = true;
                        }

                        instance.page = Some(parsed_page);
                    }
                    _ => return Err(self.expecting("path or page")),
                }
                self.need_right()?;
            }
            self.need_right()?;
            if self.require_known_version()? >= VERSION_SKIP_EMPTY_ROOT_SHEET_INSTANCE_PATH
                && instance.path.is_empty()
            {
                self.screen.root_sheet_page = instance.page;
            } else {
                self.screen.sheet_instances.push(instance);
            }
        }
        self.need_right()?;
        Ok(())
    }

    fn parse_sch_symbol_instances(&mut self) -> Result<(), Error> {
        let _ = self.need_unquoted_symbol_atom("symbol_instances")?;
        while !self.at_right() {
            self.need_left()?;
            let head = match &self.current().kind {
                TokKind::Atom(value)
                    if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                {
                    value.clone()
                }
                _ => return Err(self.expecting("path")),
            };
            if head != "path" {
                return Err(self.expecting("path"));
            }
            let _ = self.need_unquoted_symbol_atom("path")?;
            let raw_path = self.need_symbol_atom("symbol")?;
            let normalized_path = kiid_path_as_string(&raw_path);
            // divergence: upstream stores KIID_PATH( FromUTF8() ) verbatim; the
            //   local root-prefix normalization below makes legacy short-form
            //   instance paths match the loader's full sheet-path+UUID search
            //   where upstream's search misses them on files without a root
            //   UUID token (e.g. QA `noconnects`). Restoring verbatim storage
            //   regresses legacy unit/reference application on
            //   `complex_hierarchy` (missing-unit and different-unit-net
            //   false positives), so the normalization is kept for now.
            let path = if let Some(root_uuid) = self.root_uuid.as_ref() {
                let prefix = format!("/{root_uuid}");

                if normalized_path.is_empty() {
                    prefix
                } else if crate::loader::path_is_self_or_descendant(&normalized_path, &prefix)
                {
                    normalized_path
                } else if normalized_path.starts_with('/') {
                    format!("{prefix}{normalized_path}")
                } else {
                    format!("{prefix}/{normalized_path}")
                }
            } else {
                normalized_path
            };
            let mut instance = SymbolInstance {
                path,
                reference: None,
                unit: None,
                value: None,
                footprint: None,
            };
            while !self.at_right() {
                self.need_left()?;
                let child = match &self.current().kind {
                    TokKind::Atom(value)
                        if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                    {
                        value.clone()
                    }
                    _ => return Err(self.expecting("path, unit, value or footprint")),
                };
                match child.as_str() {
                    "reference" => {
                        let _ = self.need_unquoted_symbol_atom("reference")?;
                        instance.reference = Some(self.need_symbol_atom("symbol")?)
                    }
                    "unit" => {
                        let _ = self.need_unquoted_symbol_atom("unit")?;
                        instance.unit = Some(self.parse_i32_atom("symbol unit")?)
                    }
                    "value" => {
                        let _ = self.need_unquoted_symbol_atom("value")?;
                        instance.value = Some({
                            let value = self.need_symbol_atom("symbol")?;
                            if self
                                .require_known_version()
                                .unwrap_or(SEXPR_SCHEMATIC_FILE_VERSION)
                                < VERSION_EMPTY_TILDE_IS_EMPTY
                                && value == "~"
                            {
                                String::new()
                            } else {
                                value
                            }
                        })
                    }
                    "footprint" => {
                        let _ = self.need_unquoted_symbol_atom("footprint")?;
                        instance.footprint = Some({
                            let value = self.need_symbol_atom("symbol")?;
                            if self
                                .require_known_version()
                                .unwrap_or(SEXPR_SCHEMATIC_FILE_VERSION)
                                < VERSION_EMPTY_TILDE_IS_EMPTY
                                && value == "~"
                            {
                                String::new()
                            } else {
                                value
                            }
                        })
                    }
                    _ => return Err(self.expecting("path, unit, value or footprint")),
                }
                self.need_right()?;
            }
            self.need_right()?;
            self.screen.symbol_instances.push(instance);
        }
        self.need_right()?;
        Ok(())
    }

    fn parse_group(&mut self) -> Result<(), Error> {
        let _ = self.need_unquoted_symbol_atom("group")?;
        let mut group = PendingGroupInfo {
            name: None,
            uuid: None,
            lib_id: None,
            member_uuids: Vec::new(),
        };

        while !matches!(self.current().kind, TokKind::Left) {
            group.name = Some(self.need_quoted_atom("group name or locked")?);
        }

        while !self.at_right() {
            self.need_left()?;
            match self
                .need_unquoted_symbol_atom("uuid, lib_id, members")?
                .as_str()
            {
                "uuid" => {
                    group.uuid = Some(self.parse_kiid()?);
                    self.need_right()?;
                }
                "lib_id" => {
                    let raw = self.need_symbol_or_number_atom("symbol|number")?;
                    let normalized = raw.replace("{slash}", "/");

                    if let Some(ch) = Self::find_invalid_lib_id_char(&normalized) {
                        return Err(self.error_here(format!(
                            "Group library link {normalized} contains invalid character '{ch}'"
                        )));
                    }

                    if !Self::is_valid_lib_id_shape(&normalized) {
                        return Err(self.error_here("Invalid library ID"));
                    }

                    group.lib_id = Some(normalized);
                    self.need_right()?;
                }
                "members" => {
                    self.parse_group_members(&mut group)?;
                }
                _ => return Err(self.expecting("uuid, lib_id, members")),
            }
        }

        self.need_right()?;
        self.pending_groups.push(group);
        Ok(())
    }

    fn parse_group_members(&mut self, group: &mut PendingGroupInfo) -> Result<(), Error> {
        while !self.at_right() {
            let raw = match &self.current().kind {
                TokKind::Atom(value) => value.clone(),
                _ => return Err(self.expecting("group member uuid")),
            };
            self.idx += 1;
            group.member_uuids.push(self.normalize_kiid(raw, false));
        }

        self.need_right()?;
        Ok(())
    }

    fn parse_sch_field(&mut self, parent: FieldParent<'_>) -> Result<Property, Error> {
        let _ = self.need_unquoted_symbol_atom("property")?;
        let mut is_private = false;

        if self.at_unquoted_symbol_with("private") {
            let _ = self.need_unquoted_symbol_atom("private")?;
            is_private = true;
        }

        let name = self
            .need_symbol_atom("property name")
            .map_err(|_| self.error_here("Invalid property name"))?;

        if name.is_empty() {
            return Err(self.error_here("Empty property name"));
        }

        let value = self
            .need_symbol_atom("property value")
            .map_err(|_| self.error_here("Invalid property value"))?;

        let value = if self.version.unwrap_or(SEXPR_SCHEMATIC_FILE_VERSION)
            < VERSION_EMPTY_TILDE_IS_EMPTY
            && value == "~"
        {
            String::new()
        } else {
            value
        };

        let field_id = match parent {
            FieldParent::Symbol(_) => {
                let mut field_id = PropertyKind::User;

                for kind in PropertyKind::SYMBOL_MANDATORY_FIELDS {
                    if name.eq_ignore_ascii_case(kind.canonical_key()) {
                        field_id = kind;
                        break;
                    }
                }

                field_id
            }
            FieldParent::Sheet(_) => {
                let mut field_id = PropertyKind::SheetUser;

                for kind in PropertyKind::SHEET_MANDATORY_FIELDS {
                    if name.eq_ignore_ascii_case(kind.canonical_key()) {
                        field_id = kind;
                        break;
                    }
                }

                if name.eq_ignore_ascii_case("Sheet name") {
                    field_id = PropertyKind::SheetName;
                } else if name.eq_ignore_ascii_case("Sheet file") {
                    field_id = PropertyKind::SheetFile;
                }

                field_id
            }
            FieldParent::Label(label) => {
                let mut field_id = PropertyKind::User;

                if matches!(label.kind, LabelKind::Global) {
                    for kind in PropertyKind::GLOBAL_LABEL_MANDATORY_FIELDS {
                        if name.eq_ignore_ascii_case(kind.canonical_key()) {
                            field_id = kind;
                            break;
                        }
                    }
                }

                field_id
            }
        };

        let mut property = Property::new_named(
            field_id,
            &name,
            String::new(),
            matches!(field_id, PropertyKind::User) && is_private,
        );

        property.ordinal = match parent {
            FieldParent::Symbol(symbol) if matches!(field_id, PropertyKind::User) => {
                symbol.next_field_ordinal()
            }
            FieldParent::Sheet(sheet) if matches!(field_id, PropertyKind::SheetUser) => {
                sheet.next_field_ordinal()
            }
            FieldParent::Label(label) if matches!(field_id, PropertyKind::User) => {
                label.next_field_ordinal()
            }
            _ => property.ordinal,
        };

        property.value = value;

        while !self.at_right() {
            self.need_left()?;
            let head = match &self.current().kind {
                TokKind::Atom(value)
                    if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                {
                    value.clone()
                }
                _ => {
                    return Err(
                        self.expecting("id, at, hide, show_name, do_not_autoplace or effects")
                    );
                }
            };
            match head.as_str() {
                "id" => {
                    let _ = self.need_unquoted_symbol_atom("id")?;
                    let _ = self.parse_i32_atom("field ID")?;
                    self.need_right()?;
                }
                "at" => {
                    let _ = self.need_unquoted_symbol_atom("at")?;
                    property.at = Some(self.parse_xy2("property at")?);
                    property.angle = Some(self.parse_f64_atom("text angle")?);
                    self.need_right()?;
                }
                "hide" => {
                    let _ = self.need_unquoted_symbol_atom("hide")?;
                    property.visible = !self.parse_bool_atom("hide")?;
                    self.need_right()?;
                }
                "show_name" => {
                    let _ = self.need_unquoted_symbol_atom("show_name")?;
                    property.show_name = self.parse_maybe_absent_bool(true)?;
                }
                "do_not_autoplace" => {
                    let _ = self.need_unquoted_symbol_atom("do_not_autoplace")?;
                    property.can_autoplace = !self.parse_maybe_absent_bool(true)?;
                }
                "effects" => {
                    let convert_overbar = property.kind == PropertyKind::SymbolValue;
                    self.parse_eda_text(
                        ParsedEdaTextOwner::property(&mut property),
                        convert_overbar,
                        true,
                    )?;
                }
                _ => {
                    return Err(
                        self.expecting("id, at, hide, show_name, do_not_autoplace or effects")
                    );
                }
            }
        }
        self.need_right()?;
        Ok(property)
    }

    fn parse_stroke(&mut self) -> Result<Stroke, Error> {
        let mut stroke = Stroke::new();

        while !self.at_right() {
            self.need_left()?;
            let head = match &self.current().kind {
                TokKind::Atom(value)
                    if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                {
                    value.clone()
                }
                _ => return Err(self.expecting("width, type or color")),
            };
            match head.as_str() {
                "width" => {
                    let _ = self.need_unquoted_symbol_atom("width")?;
                    stroke.width = Some(self.parse_internal_units_atom("stroke width")?);
                    self.need_right()?;
                }
                "type" => {
                    let _ = self.need_unquoted_symbol_atom("type")?;
                    stroke.style = match self
                        .need_unquoted_symbol_atom(
                            "default, dash, dot, dash_dot, dash_dot_dot, or solid",
                        )?
                        .as_str()
                    {
                        "default" => StrokeStyle::Default,
                        "dash" => StrokeStyle::Dash,
                        "dot" => StrokeStyle::Dot,
                        "dash_dot" => StrokeStyle::DashDot,
                        "dash_dot_dot" => StrokeStyle::DashDotDot,
                        "solid" => StrokeStyle::Solid,
                        _ => {
                            return Err(self.expecting(
                                "default, dash, dot, dash_dot, dash_dot_dot, or solid",
                            ));
                        }
                    };
                    self.need_right()?;
                }
                "color" => {
                    let _ = self.need_unquoted_symbol_atom("color")?;
                    stroke.color = Some([
                        f64::from(self.parse_i32_atom("red")?) / 255.0,
                        f64::from(self.parse_i32_atom("green")?) / 255.0,
                        f64::from(self.parse_i32_atom("blue")?) / 255.0,
                        self.parse_f64_atom("alpha")?.clamp(0.0, 1.0),
                    ]);
                    self.need_right()?;
                }
                _ => return Err(self.expecting("width, type or color")),
            }
        }

        self.need_right()?;
        Ok(stroke)
    }

    fn parse_fill(&mut self) -> Result<Fill, Error> {
        let mut fill = Fill::new();

        while !self.at_right() {
            self.need_left()?;
            let head = match &self.current().kind {
                TokKind::Atom(value)
                    if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
                {
                    value.clone()
                }
                _ => return Err(self.expecting("type or color")),
            };
            match head.as_str() {
                "type" => {
                    let _ = self.need_unquoted_symbol_atom("type")?;
                    fill.fill_type = match self
                        .need_unquoted_symbol_atom(
                            "none, outline, hatch, reverse_hatch, cross_hatch, color or background",
                        )?
                        .as_str()
                    {
                        "none" => FillType::None,
                        "outline" => FillType::Outline,
                        "background" => FillType::Background,
                        "color" => FillType::Color,
                        "hatch" => FillType::Hatch,
                        "reverse_hatch" => FillType::ReverseHatch,
                        "cross_hatch" => FillType::CrossHatch,
                        _ => return Err(self.expecting(
                            "none, outline, hatch, reverse_hatch, cross_hatch, color or background",
                        )),
                    };
                    self.need_right()?;
                }
                "color" => {
                    let _ = self.need_unquoted_symbol_atom("color")?;
                    fill.color = Some([
                        f64::from(self.parse_i32_atom("red")?) / 255.0,
                        f64::from(self.parse_i32_atom("green")?) / 255.0,
                        f64::from(self.parse_i32_atom("blue")?) / 255.0,
                        self.parse_f64_atom("alpha")?.clamp(0.0, 1.0),
                    ]);
                    self.need_right()?;
                }
                _ => return Err(self.expecting("type or color")),
            }
        }

        self.need_right()?;
        Ok(fill)
    }

    fn fixup_sch_fill_mode(fill: &mut Option<Fill>, stroke: &Option<Stroke>) {
        if let Some(fill) = fill.as_mut() {
            if fill.fill_type == FillType::Outline {
                fill.fill_type = FillType::Color;
                fill.color = stroke.as_ref().and_then(|stroke| stroke.color);
            }
        }
    }

    fn find_invalid_lib_id_char(value: &str) -> Option<char> {
        let (nickname, item) = match value.split_once(':') {
            Some((nickname, item)) => (Some(nickname), item),
            None => (None, value),
        };

        if let Some(nickname) = nickname {
            for ch in nickname.chars() {
                let illegal = match ch {
                    '\\' | ':' => true,
                    _ => ch.is_control(),
                };

                if illegal {
                    return Some(ch);
                }
            }
        }

        for ch in item.chars() {
            let illegal = match ch {
                ':' | '\t' | '\n' | '\r' => true,
                '\\' | '<' | '>' | '"' => true,
                _ => ch.is_control(),
            };

            if illegal {
                return Some(ch);
            }
        }

        None
    }

    fn is_valid_lib_id_shape(value: &str) -> bool {
        if value.is_empty() {
            return false;
        }

        match value.split_once(':') {
            Some((_nickname, item)) => !item.is_empty(),
            None => true,
        }
    }

    fn clamp_text_size(size: [f64; 2]) -> [f64; 2] {
        [
            size[0].clamp(TEXT_MIN_SIZE_MM, TEXT_MAX_SIZE_MM),
            size[1].clamp(TEXT_MIN_SIZE_MM, TEXT_MAX_SIZE_MM),
        ]
    }

    fn parse_eda_text(
        &mut self,
        mut owner: ParsedEdaTextOwner<'_>,
        convert_overbar_syntax: bool,
        enforce_min_text_size: bool,
    ) -> Result<(), Error> {
        if convert_overbar_syntax
            && self.version.unwrap_or(SEXPR_SCHEMATIC_FILE_VERSION) < VERSION_TEXT_OVERBAR_NOTATION
        {
            if let Some(text) = owner.text.as_mut() {
                **text = self.convert_old_overbar_notation((**text).clone());
            }
        }

        let mut effects = owner.effects.take().unwrap_or_default();
        effects.h_justify = TextHJustify::Center;
        effects.v_justify = TextVJustify::Center;

        if self.at_unquoted_symbol_with("effects") {
            let _ = self.need_unquoted_symbol_atom("effects")?;
        } else if !self.at_unquoted_symbol_with("href") {
            return Err(self.expecting("effects"));
        }

        while !self.at_right() {
            let section_is_list = matches!(self.current().kind, TokKind::Left);
            if section_is_list {
                self.need_left()?;
            }
            let head = self.need_unquoted_symbol_atom("font, justify, hide or href")?;

            match head.as_str() {
                "font" => {
                    let mut font_consumed_right = false;
                    while !self.at_right() {
                        let font_is_list = matches!(self.current().kind, TokKind::Left);
                        if font_is_list {
                            self.need_left()?;
                        }
                        let head = self.need_unquoted_symbol_atom(
                            "face, size, thickness, line_spacing, bold, or italic",
                        )?;

                        match head.as_str() {
                            "face" => {
                                effects.font_face = Some(self.need_symbol_atom("symbol")?);
                                if font_is_list {
                                    self.need_right()?;
                                } else {
                                    self.need_right()?;
                                    font_consumed_right = true;
                                    break;
                                }
                            }
                            "size" => {
                                let text_height = self.parse_internal_units_atom("text height")?;
                                let text_width = self.parse_internal_units_atom("text width")?;
                                let mut font_size = [text_width, text_height];

                                if enforce_min_text_size {
                                    font_size = Self::clamp_text_size(font_size);
                                }

                                effects.font_size = Some(font_size);
                                if font_is_list {
                                    self.need_right()?;
                                } else {
                                    self.need_right()?;
                                    font_consumed_right = true;
                                    break;
                                }
                            }
                            "thickness" => {
                                effects.thickness =
                                    Some(self.parse_internal_units_atom("text thickness")?);
                                if font_is_list {
                                    self.need_right()?;
                                } else {
                                    self.need_right()?;
                                    font_consumed_right = true;
                                    break;
                                }
                            }
                            "color" => {
                                effects.color = Some([
                                    f64::from(self.parse_i32_atom("red")?) / 255.0,
                                    f64::from(self.parse_i32_atom("green")?) / 255.0,
                                    f64::from(self.parse_i32_atom("blue")?) / 255.0,
                                    self.parse_f64_atom("alpha")?.clamp(0.0, 1.0),
                                ]);
                                if font_is_list {
                                    self.need_right()?;
                                } else {
                                    self.need_right()?;
                                    font_consumed_right = true;
                                    break;
                                }
                            }
                            "line_spacing" => {
                                effects.line_spacing = Some(self.parse_f64_atom("line spacing")?);
                                if font_is_list {
                                    self.need_right()?;
                                } else {
                                    self.need_right()?;
                                    font_consumed_right = true;
                                    break;
                                }
                            }
                            "bold" => {
                                effects.bold = self.parse_maybe_absent_bool(true)?;
                            }
                            "italic" => {
                                effects.italic = self.parse_maybe_absent_bool(true)?;
                            }
                            _ => {
                                return Err(self.expecting(
                                    "face, size, thickness, line_spacing, bold, or italic",
                                ));
                            }
                        }
                    }

                    if section_is_list && !font_consumed_right {
                        self.need_right()?;
                    }
                }
                "justify" => {
                    while !self.at_right() {
                        match self
                            .need_unquoted_symbol_atom("left, right, top, bottom, or mirror")?
                            .as_str()
                        {
                            "left" => {
                                effects.h_justify = TextHJustify::Left;
                            }
                            "right" => {
                                effects.h_justify = TextHJustify::Right;
                            }
                            "top" => {
                                effects.v_justify = TextVJustify::Top;
                            }
                            "bottom" => {
                                effects.v_justify = TextVJustify::Bottom;
                            }
                            "mirror" => {}
                            _ => return Err(self.expecting("left, right, top, bottom, or mirror")),
                        }
                    }

                    if section_is_list {
                        self.need_right()?;
                    }
                }
                "href" => {
                    let href = self.need_symbol_atom("symbol")?;
                    if !Self::validate_hyperlink(&href) {
                        return Err(self.error_here(format!("Invalid hyperlink url '{href}'")));
                    }
                    effects.hyperlink = Some(href);
                    if section_is_list {
                        self.need_right()?;
                    } else {
                        self.need_right()?;
                        if let Some(has_effects) = owner.has_effects {
                            *has_effects = true;
                        }
                        *owner.effects = Some(effects);
                        return Ok(());
                    }
                }
                "hide" => {
                    effects.hidden = self.parse_maybe_absent_bool(true)?;
                    *owner.visible = !effects.hidden;
                }
                _ => return Err(self.expecting("font, justify, hide or href")),
            }
        }

        if let Some(has_effects) = owner.has_effects {
            *has_effects = true;
        }
        *owner.effects = Some(effects);
        self.need_right()?;
        Ok(())
    }

    fn validate_hyperlink(href: &str) -> bool {
        // Match upstream EDA_TEXT::ValidateHyperlink:
        // - empty is valid (no hyperlink)
        // - "#page" goto-page refs are valid (IsGotoPageHref)
        // - any URI with a scheme (scheme:...) is valid
        if href.is_empty() || href.starts_with('#') {
            return true;
        }

        // Match native KiCad more closely: control characters are invalid, but spaces inside a
        // URI-like string can still be accepted by wxURI as long as the URI has a scheme.
        if href.chars().any(|ch| ch.is_control()) {
            return false;
        }

        // Check for a URI scheme: at least one alpha char followed by ':'
        if let Some(colon_pos) = href.find(':') {
            let scheme = &href[..colon_pos];
            let mut bytes = scheme.bytes();
            let Some(first) = bytes.next() else {
                return false;
            };

            return first.is_ascii_alphabetic()
                && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'-' || b == b'.');
        }

        false
    }

    fn get_label_spin_style(angle: f64) -> LabelSpin {
        match angle.rem_euclid(360.0) as i32 {
            0 => LabelSpin::Right,
            90 => LabelSpin::Up,
            180 => LabelSpin::Left,
            270 => LabelSpin::Bottom,
            _ => LabelSpin::Right,
        }
    }

    fn normalize_text_angle(angle: f64) -> f64 {
        let mut normalized = angle.rem_euclid(360.0);

        if normalized <= 45.0 || normalized >= 315.0 || (normalized > 135.0 && normalized <= 225.0)
        {
            normalized = 0.0;
        } else {
            normalized = 90.0;
        }

        normalized
    }

    fn get_legacy_text_margin(stroke_width: f64, text_size_y: f64) -> f64 {
        (stroke_width / 2.0) + (text_size_y * 0.75)
    }

    fn read_png_ppi(data: &[u8]) -> Option<f64> {
        const PNG_SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

        if data.len() < PNG_SIGNATURE.len() || &data[..8] != PNG_SIGNATURE {
            return None;
        }

        let mut offset = 8usize;

        while offset + 12 <= data.len() {
            let length = u32::from_be_bytes(data[offset..offset + 4].try_into().ok()?) as usize;
            let chunk_type = &data[offset + 4..offset + 8];
            let chunk_data_start = offset + 8;
            let chunk_data_end = chunk_data_start + length;
            let crc_end = chunk_data_end + 4;

            if crc_end > data.len() {
                return None;
            }

            if chunk_type == b"pHYs" && length >= 9 {
                let x_ppm = u32::from_be_bytes(
                    data[chunk_data_start..chunk_data_start + 4]
                        .try_into()
                        .ok()?,
                );
                let unit = data[chunk_data_start + 8];

                if unit == 1 {
                    return Some(f64::from(x_ppm) * 0.0254);
                }
            }

            offset = crc_end;
        }

        None
    }

    fn read_jpeg_ppi(data: &[u8]) -> Option<f64> {
        if data.len() < 4 || data[0] != 0xFF || data[1] != 0xD8 {
            return None;
        }

        let mut offset = 2usize;

        while offset + 4 <= data.len() {
            if data[offset] != 0xFF {
                return None;
            }

            while offset < data.len() && data[offset] == 0xFF {
                offset += 1;
            }

            if offset >= data.len() {
                return None;
            }

            let marker = data[offset];
            offset += 1;

            if marker == 0xD9 || marker == 0xDA {
                break;
            }

            if matches!(marker, 0x01 | 0xD0..=0xD7) {
                continue;
            }

            if offset + 2 > data.len() {
                return None;
            }

            let segment_length = usize::from(u16::from_be_bytes([data[offset], data[offset + 1]]));

            if segment_length < 2 || offset + segment_length > data.len() {
                return None;
            }

            if marker == 0xE0 && segment_length >= 14 {
                let segment = &data[offset + 2..offset + segment_length];

                if &segment[..5] == b"JFIF\0" {
                    let units = segment[7];
                    let x_density = f64::from(u16::from_be_bytes([segment[8], segment[9]]));

                    return match units {
                        1 => Some(x_density),
                        2 => Some(x_density * 2.54),
                        _ => None,
                    };
                }
            }

            offset += segment_length;
        }

        None
    }

    fn read_image_ppi(data: &[u8]) -> Option<f64> {
        Self::read_png_ppi(data).or_else(|| Self::read_jpeg_ppi(data))
    }

    fn validate_image_data(data: &[u8]) -> bool {
        image::load_from_memory(data).is_ok()
    }

    fn parse_xy2(&mut self, context: &str) -> Result<[f64; 2], Error> {
        Ok([
            self.parse_internal_units_atom(format!("{context} x"))?,
            self.parse_internal_units_atom(format!("{context} y"))?,
        ])
    }

    fn parse_xy2_lib(&mut self, context: &str) -> Result<[f64; 2], Error> {
        Ok([
            self.parse_internal_units_atom(format!("{context} x"))?,
            -self.parse_internal_units_atom(format!("{context} y"))?,
        ])
    }

    fn parse_i32_atom(&mut self, field: impl Into<String>) -> Result<i32, Error> {
        let field = field.into();
        let value = match &self.current().kind {
            TokKind::Atom(value) if self.current().atom_class == Some(AtomClass::Number) => {
                let out = value.clone();
                self.idx += 1;
                out
            }
            _ => return Err(self.error_here(format!("missing {field}"))),
        };
        value
            .parse::<i32>()
            .map_err(|_| self.error_here(format!("missing {field}")))
    }

    fn parse_f64_atom(&mut self, field: impl Into<String>) -> Result<f64, Error> {
        let field = field.into();
        let value = match &self.current().kind {
            TokKind::Atom(value) if self.current().atom_class == Some(AtomClass::Number) => {
                let out = value.clone();
                self.idx += 1;
                out
            }
            _ => return Err(self.error_here(format!("missing {field}"))),
        };
        value
            .parse::<f64>()
            .map_err(|_| self.error_here(format!("missing {field}")))
    }

    // upstream: SCH_IO_KICAD_SEXPR_PARSER::parseInternalUnits
    // parity_status: partial
    // local_kind: upstream-native
    // divergence: returns the rounded integer-IU value as millimeters for the reduced model
    // local_only_reason: none
    // replaced_by: integer IU storage on schematic model fields
    // remove_when: schematic model coordinates and dimensions use integer IU directly
    #[allow(clippy::approx_constant)]
    fn parse_internal_units_atom(&mut self, field: impl Into<String>) -> Result<f64, Error> {
        let value = self.parse_f64_atom(field)?;
        let int_limit = f64::from(i32::MAX) * 0.7071;
        Ok((value * SCH_IU_PER_MM).clamp(-int_limit, int_limit).round() / SCH_IU_PER_MM)
    }

    fn parse_bool_atom(&mut self, field: &str) -> Result<bool, Error> {
        let _ = field;
        let head = match &self.current().kind {
            TokKind::Atom(value)
                if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
            {
                value.clone()
            }
            _ => return Err(self.expecting("yes or no")),
        };
        match head.as_str() {
            "yes" => {
                let _ = self.need_unquoted_symbol_atom("yes")?;
                Ok(true)
            }
            "no" => {
                let _ = self.need_unquoted_symbol_atom("no")?;
                Ok(false)
            }
            _ => Err(self.expecting("yes or no")),
        }
    }

    fn parse_kiid(&mut self) -> Result<String, Error> {
        self.parse_kiid_atom("uuid", true)
    }

    fn parse_raw_kiid(&mut self) -> Result<String, Error> {
        self.parse_kiid_atom("uuid", false)
    }

    fn parse_kiid_atom(&mut self, field: &str, track_uniqueness: bool) -> Result<String, Error> {
        let raw = self.need_symbol_atom(field)?;
        Ok(self.normalize_kiid(raw, track_uniqueness))
    }

    // upstream: KIID::KIID( const std::string& ) plus parser UUID uniqueness handling
    // parity_status: partial
    // local_kind: upstream-native
    // divergence: uniqueness collision adjustment is a local parser policy
    // local_only_reason: none
    // replaced_by: none
    // remove_when: none
    fn normalize_kiid(&mut self, raw: String, track_uniqueness: bool) -> String {
        let mut bytes = *kiid_from_string(&raw).as_bytes();

        let mut normalized = Uuid::from_bytes(bytes).hyphenated().to_string();

        if track_uniqueness {
            while self.used_uuids.contains(&normalized) {
                for byte in bytes.iter_mut().rev() {
                    *byte = byte.wrapping_add(1);

                    if *byte != 0 {
                        break;
                    }
                }

                normalized = Uuid::from_bytes(bytes).hyphenated().to_string();
            }

            self.used_uuids.insert(normalized.clone());
        }

        normalized
    }

    fn parse_maybe_absent_bool(&mut self, default: bool) -> Result<bool, Error> {
        let had_left = self.idx >= 2 && matches!(self.tokens[self.idx - 2].kind, TokKind::Left);

        if !had_left {
            return Ok(default);
        }

        if self.at_right() {
            self.need_right()?;
            return Ok(default);
        }

        let value = match &self.current().kind {
            TokKind::Atom(value) if matches!(value.as_str(), "yes" | "no") => {
                self.parse_bool_atom("boolean")?
            }
            _ => return Err(self.expecting("yes or no")),
        };

        self.need_right()?;
        Ok(value)
    }

    fn require_known_version(&self) -> Result<i32, Error> {
        self.version
            .ok_or_else(|| self.error_here("version must appear before this section"))
    }

    fn need_left(&mut self) -> Result<(), Error> {
        match self.current().kind {
            TokKind::Left => {
                self.idx += 1;
                Ok(())
            }
            _ => Err(self.expecting("(")),
        }
    }

    fn need_right(&mut self) -> Result<(), Error> {
        match self.current().kind {
            TokKind::Right => {
                self.idx += 1;
                Ok(())
            }
            _ => Err(self.expecting(")")),
        }
    }

    fn need_symbol_atom(&mut self, expected: &str) -> Result<String, Error> {
        match &self.current().kind {
            TokKind::Atom(value)
                if matches!(
                    self.current().atom_class,
                    Some(AtomClass::Symbol | AtomClass::Quoted)
                ) =>
            {
                let out = value.clone();
                self.idx += 1;
                Ok(out)
            }
            _ => Err(self.expecting(expected)),
        }
    }

    fn need_unquoted_symbol_atom(&mut self, expected: &str) -> Result<String, Error> {
        match &self.current().kind {
            TokKind::Atom(value)
                if matches!(self.current().atom_class, Some(AtomClass::Symbol)) =>
            {
                let out = value.clone();
                self.idx += 1;
                Ok(out)
            }
            _ => Err(self.expecting(expected)),
        }
    }

    fn need_quoted_atom(&mut self, expected: &str) -> Result<String, Error> {
        match &self.current().kind {
            TokKind::Atom(value)
                if matches!(self.current().atom_class, Some(AtomClass::Quoted)) =>
            {
                let out = value.clone();
                self.idx += 1;
                Ok(out)
            }
            _ => Err(self.expecting(expected)),
        }
    }

    fn need_symbol_or_number_atom(&mut self, expected: &str) -> Result<String, Error> {
        match &self.current().kind {
            TokKind::Atom(value)
                if matches!(
                    self.current().atom_class,
                    Some(AtomClass::Symbol | AtomClass::Number | AtomClass::Quoted)
                ) =>
            {
                let out = value.clone();
                self.idx += 1;
                Ok(out)
            }
            _ => Err(self.expecting(expected)),
        }
    }

    fn need_dsn_string_atom(&mut self, expected: &str) -> Result<String, Error> {
        match &self.current().kind {
            TokKind::Atom(value)
                if matches!(
                    self.current().atom_class,
                    Some(AtomClass::Quoted | AtomClass::Number)
                ) || matches!(self.current().atom_class, Some(AtomClass::Symbol))
                    && !self.current().is_keyword =>
            {
                let out = value.clone();
                self.idx += 1;
                Ok(out)
            }
            _ => Err(self.expecting(expected)),
        }
    }

    fn at_right(&self) -> bool {
        matches!(self.current().kind, TokKind::Right)
    }

    fn at_unquoted_symbol_with(&self, expected: &str) -> bool {
        matches!(
            (&self.current().kind, self.current().atom_class),
            (TokKind::Atom(value), Some(AtomClass::Symbol)) if value == expected
        )
    }

    fn current_nesting_depth(&self) -> usize {
        let mut depth = 0usize;

        for token in &self.tokens[..self.idx] {
            match token.kind {
                TokKind::Left => depth += 1,
                TokKind::Right => depth = depth.saturating_sub(1),
                _ => {}
            }
        }

        depth
    }

    fn skip_to_block_right(&mut self, target_depth: usize) {
        let mut depth = self.current_nesting_depth();

        while !matches!(self.current().kind, TokKind::Eof) {
            match self.current().kind {
                TokKind::Left => {
                    depth += 1;
                    self.idx += 1;
                }
                TokKind::Right => {
                    if depth == target_depth {
                        break;
                    }

                    depth = depth.saturating_sub(1);
                    self.idx += 1;
                }
                _ => {
                    self.idx += 1;
                }
            }
        }
    }

    fn current(&self) -> &Token {
        &self.tokens[self.idx]
    }

    fn current_span(&self) -> Span {
        self.current().span
    }

    fn expecting(&self, expected: &str) -> Error {
        self.validation_diagnostic(
            Some(self.current_span()),
            Diagnostic::expecting("schematic-parse", expected.to_string()),
        )
    }

    fn unexpected(&self, found: &str) -> Error {
        self.validation_diagnostic(
            Some(self.current_span()),
            Diagnostic::unexpected("schematic-parse", found.to_string()),
        )
    }

    fn error_here(&self, message: impl Into<String>) -> Error {
        self.validation(Some(self.current_span()), message)
    }

    fn find_standard_page_info(kind: &str) -> Option<StandardPageInfo> {
        STANDARD_PAGE_INFOS
            .iter()
            .find(|candidate| candidate.kind.eq_ignore_ascii_case(kind))
            .copied()
    }

    fn parse_page_info(&mut self) -> Result<Paper, Error> {
        let token_span = self.current_span();
        let raw_kind = self
            .need_symbol_atom("paper kind")
            .map_err(|_| self.error_here("missing paper kind"))?;
        let page_info = Self::find_standard_page_info(&raw_kind)
            .ok_or_else(|| self.validation(Some(token_span), "Invalid page type"))?;
        let [width, height] = if page_info.kind == "User" {
            let width = self
                .parse_f64_atom("width")?
                .clamp(MIN_PAGE_SIZE_MM, MAX_PAGE_SIZE_EESCHEMA_MM);
            let height = self
                .parse_f64_atom("height")?
                .clamp(MIN_PAGE_SIZE_MM, MAX_PAGE_SIZE_EESCHEMA_MM);
            [width, height]
        } else {
            page_info
                .dimensions_mm
                .ok_or_else(|| self.error_here("Invalid page type"))?
        };
        let token = self.current().clone();
        self.idx += 1;
        let portrait = match token.kind {
            TokKind::Right => false,
            TokKind::Atom(value)
                if token.atom_class == Some(AtomClass::Symbol) && value == "portrait" =>
            {
                self.need_right()?;
                true
            }
            _ => return Err(self.validation(Some(token.span), "expecting portrait")),
        };

        let kind = page_info.kind.to_string();
        let mut width = width;
        let mut height = height;
        let mut portrait_state = kind == "User" && height > width;

        if portrait && !portrait_state {
            std::mem::swap(&mut width, &mut height);
            portrait_state = true;
        }

        Ok(Paper {
            kind,
            width: Some(width),
            height: Some(height),
            portrait: portrait_state,
        })
    }

    fn convert_old_overbar_notation(&self, old: String) -> String {
        if old == "~" {
            return old;
        }

        let chars: Vec<char> = old.chars().collect();
        let mut out = String::with_capacity(old.len());
        let mut in_overbar = false;
        let mut i = 0usize;

        while i < chars.len() {
            let ch = chars[i];

            if ch == '~' {
                if i + 1 < chars.len() && chars[i + 1] == '~' {
                    if i + 2 < chars.len() && chars[i + 2] == '{' {
                        out.push_str("~~{}");
                        i += 2;
                        i += 1;
                        continue;
                    }

                    out.push('~');
                    i += 2;
                    continue;
                } else if i + 1 < chars.len() && chars[i + 1] == '{' {
                    return old;
                } else {
                    if in_overbar {
                        out.push('}');
                        in_overbar = false;
                    } else {
                        out.push('~');
                        out.push('{');
                        in_overbar = true;
                    }
                    i += 1;
                    continue;
                }
            } else if matches!(ch, ' ' | '}' | ')') && in_overbar {
                out.push('}');
                in_overbar = false;
            }

            out.push(ch);
            i += 1;
        }

        if in_overbar {
            out.push('}');
        }

        out
    }

    fn unescape_string_markers(source: &str) -> String {
        if source.len() <= 2 {
            return source.to_string();
        }

        let chars: Vec<char> = source.chars().collect();
        let mut out = String::with_capacity(source.len());
        let mut prev = '\0';
        let mut i = 0usize;

        while i < chars.len() {
            let ch = chars[i];

            if ch == '{' {
                let mut token = String::new();
                let mut depth = 1usize;
                let mut j = i + 1;
                let mut terminated = false;

                while j < chars.len() {
                    let nested = chars[j];

                    if nested == '{' {
                        depth += 1;
                    } else if nested == '}' {
                        depth -= 1;
                    }

                    if depth == 0 {
                        terminated = true;
                        break;
                    }

                    token.push(nested);
                    j += 1;
                }

                if !terminated {
                    out.push('{');
                    out.push_str(&Self::unescape_string_markers(&token));
                    break;
                }

                if matches!(prev, '$' | '~' | '^' | '_') {
                    out.push('{');
                    out.push_str(&Self::unescape_string_markers(&token));
                    out.push('}');
                } else {
                    match token.as_str() {
                        "dblquote" => out.push('"'),
                        "quote" => out.push('\''),
                        "lt" => out.push('<'),
                        "gt" => out.push('>'),
                        "backslash" => out.push('\\'),
                        "slash" => out.push('/'),
                        "bar" => out.push('|'),
                        "comma" => out.push(','),
                        "colon" => out.push(':'),
                        "space" => out.push(' '),
                        "dollar" => out.push('$'),
                        "tab" => out.push('\t'),
                        "return" => out.push('\n'),
                        "brace" => out.push('{'),
                        _ => {
                            out.push('{');
                            out.push_str(&Self::unescape_string_markers(&token));
                            out.push('}');
                        }
                    }
                }

                prev = '}';
                i = j + 1;
                continue;
            }

            out.push(ch);
            prev = ch;
            i += 1;
        }

        out
    }

    fn fixup_legacy_lib_symbol_alternate_body_styles(&mut self) {
        let Some(version) = self.version else {
            return;
        };

        if version >= VERSION_CUSTOM_BODY_STYLES {
            return;
        }

        let symbol_index: std::collections::HashMap<String, usize> = self
            .screen
            .lib_symbols
            .iter()
            .enumerate()
            .map(|(idx, symbol)| (symbol.lib_id.clone(), idx))
            .collect();

        let mut cache = std::collections::HashMap::new();

        for idx in 0..self.screen.lib_symbols.len() {
            if self.screen.lib_symbols[idx].extends.is_none() {
                cache.insert(idx, self.screen.lib_symbols[idx].has_demorgan);
                continue;
            }

            let has_demorgan = Self::has_legacy_alternate_body_style(
                idx,
                &self.screen.lib_symbols,
                &symbol_index,
                &mut cache,
            );
            self.screen.lib_symbols[idx].has_demorgan = has_demorgan;
        }
    }

// upstream: SCH_SYMBOL::UpdatePins() placed-pin binding — library pins
//   in SCH_PIN::compare order (LIB_SYMBOL::AddDrawItem sort) bind
//   unassigned serialized child records by number (serialized order;
//   upstream's std::set<SCH_PIN*> pointer order equals allocation =
//   serialized order for fresh parses), leftover records fill unmatched
//   library pins in ascending order, excess records stay unbound.
//   The body-style gate skips a library pin only when both sides carry
//   a nonzero differing body style.
// parity_status: partial
// local_kind: upstream-native
// divergence: binding runs only for embedded-copy library symbols at
//   parse time (external-library symbols keep the projection-side
//   recompute); pointer-order duplicate binding remains serialized
//   order (reachable divergence only via in-session GUI ops)
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn bind_symbol_pins(symbol: &mut Symbol) {
    let Some(lib_symbol) = symbol.lib_symbol.as_ref() else {
        return;
    };
    let body_style = symbol.body_style.unwrap_or(0);
    let mut library_pins: Vec<&LibDrawItem> = lib_symbol
        .units
        .iter()
        .filter(|unit| unit.body_style == 0 || body_style == 0 || unit.body_style == body_style)
        .flat_map(|unit| unit.draw_items.iter().filter(|item| item.kind == "pin"))
        .collect();
    library_pins.sort_by_cached_key(|pin| pin.kicad_pin_draw_order_key());

    let mut available: std::collections::BTreeMap<&str, std::collections::VecDeque<usize>> =
        std::collections::BTreeMap::new();
    for (index, pin) in symbol.pins.iter().enumerate() {
        available
            .entry(pin.number.as_str())
            .or_default()
            .push_back(index);
    }
    let mut assigned_lib: Vec<Option<usize>> = vec![None; library_pins.len()];
    let mut record_assigned = vec![false; symbol.pins.len()];
    let mut unassigned_lib = Vec::new();
    for (lib_index, lib_pin) in library_pins.iter().enumerate() {
        let assigned = lib_pin
            .number
            .as_ref()
            .and_then(|number| available.get_mut(number.as_str()))
            .and_then(std::collections::VecDeque::pop_front);
        match assigned {
            Some(record_index) => {
                assigned_lib[lib_index] = Some(record_index);
                record_assigned[record_index] = true;
            }
            None => unassigned_lib.push(lib_index),
        }
    }
    let mut leftover = (0..symbol.pins.len()).filter(|index| !record_assigned[*index]);
    for lib_index in unassigned_lib {
        if let Some(record_index) = leftover.next() {
            assigned_lib[lib_index] = Some(record_index);
        }
    }
    for pin in &mut symbol.pins {
        pin.bound_lib_pin_index = None;
        pin.effective_alternate = None;
    }
    for (lib_index, record_index) in assigned_lib.into_iter().enumerate() {
        if let Some(record_index) = record_index {
            symbol.pins[record_index].bound_lib_pin_index = Some(lib_index);
        }
    }
    // upstream: SCH_SYMBOL::UpdatePins() altPinMap — last placed pin (in
    //   m_pins order) with a non-empty alternate per number wins; the
    //   selected alternate applies when the bound library pin carries it
    let mut alt_pin_map: std::collections::BTreeMap<&str, &str> =
        std::collections::BTreeMap::new();
    for pin in &symbol.pins {
        if let Some(alternate) = pin.alternate.as_deref() {
            if !alternate.is_empty() {
                alt_pin_map.insert(pin.number.as_str(), alternate);
            }
        }
    }
    let effective_alternates: Vec<Option<(String, String)>> = symbol
        .pins
        .iter()
        .map(|pin| {
            let lib_index = pin.bound_lib_pin_index?;
            let alternate_name = alt_pin_map.get(pin.number.as_str())?;
            let alternate = library_pins[lib_index].alternates.get(*alternate_name)?;
            Some((
                alternate.name.clone(),
                alternate.electrical_type.clone(),
            ))
        })
        .collect();
    for (pin, effective) in symbol.pins.iter_mut().zip(effective_alternates) {
        pin.effective_alternate = effective;
    }
    symbol.pins_bound = true;
}

    fn update_local_lib_symbol_links(&mut self) {
        let lib_symbols: std::collections::HashMap<String, LibSymbol> = self
            .screen
            .lib_symbols
            .iter()
            .cloned()
            .map(|symbol| (symbol.lib_id.clone(), symbol))
            .collect();
        let mut flattened = std::collections::HashMap::new();

        for item in &mut self.screen.items {
            if let SchItem::Symbol(symbol) = item {
                let lib_name = symbol.lib_name.as_deref().unwrap_or(&symbol.lib_id);
                symbol.lib_symbol = Self::flatten_local_lib_symbol(
                    lib_name,
                    &lib_symbols,
                    &mut flattened,
                    &mut std::collections::BTreeSet::new(),
                );
                if symbol.lib_symbol.is_some() {
                    // upstream: SCH_SYMBOL::SetLibSymbol() invokes
                    //   SCH_SYMBOL::UpdatePins() to bind placed pin
                    //   children to library pins at link time
                    Self::bind_symbol_pins(symbol);
                }
            }
        }
    }

    fn flatten_local_lib_symbol(
        lib_id: &str,
        symbols: &std::collections::HashMap<String, LibSymbol>,
        cache: &mut std::collections::HashMap<String, LibSymbol>,
        stack: &mut std::collections::BTreeSet<String>,
    ) -> Option<LibSymbol> {
        if let Some(symbol) = cache.get(lib_id) {
            return Some(symbol.clone());
        }

        let symbol = symbols.get(lib_id)?.clone();

        if !stack.insert(lib_id.to_string()) {
            let mut symbol = symbol;
            symbol.extends = None;
            return Some(symbol);
        }

        let mut flattened = if let Some(parent_name) = symbol.extends.as_deref() {
            let mut parent_chain: Vec<LibSymbol> = Vec::new();
            let mut visited: std::collections::BTreeSet<String> =
                std::collections::BTreeSet::from([symbol.lib_id.clone()]);
            let mut parent_name = Some(parent_name.to_string());

            while let Some(current_parent_name) = parent_name {
                let parent = symbols.get(&current_parent_name)?.clone();

                if visited.contains(&parent.lib_id) {
                    break;
                }

                visited.insert(parent.lib_id.clone());
                parent_name = parent.extends.clone();
                parent_chain.push(parent);
            }

            if parent_chain.is_empty() {
                let mut symbol = symbol.clone();
                symbol.extends = None;
                symbol
            } else {
                let mut flattened = parent_chain
                    .last()
                    .cloned()
                    .expect("non-empty parent chain has a root symbol");

                let apply_overrides =
                    |target: &mut LibSymbol, derived: &LibSymbol, include_embedded_files: bool| {
                        for property in &derived.properties {
                            if property.kind.is_mandatory() {
                                if !property.value.is_empty() {
                                    if let Some(existing) = target
                                        .properties
                                        .iter_mut()
                                        .find(|existing| existing.kind == property.kind)
                                    {
                                        *existing = property.clone();
                                    }
                                }
                            } else if let Some(existing) = target
                                .properties
                                .iter_mut()
                                .find(|existing| existing.key == property.key)
                            {
                                *existing = property.clone();
                            } else {
                                target.properties.push(property.clone());
                            }
                        }

                        for unit in &derived.units {
                            for item in &unit.draw_items {
                                if item.kind != "field" {
                                    continue;
                                }

                                let field_name = item.name.as_deref();
                                let mut replaced = false;

                                for target_unit in &mut target.units {
                                    if let Some(existing) =
                                        target_unit.draw_items.iter_mut().find(|existing| {
                                            existing.kind == "field"
                                                && existing.name.as_deref() == field_name
                                        })
                                    {
                                        *existing = item.clone();
                                        replaced = true;
                                        break;
                                    }
                                }

                                if !replaced {
                                    let unit_count = item.unit_number.max(1);
                                    let body_style_count = item.body_style.max(1);

                                    for current_unit in 1..=unit_count {
                                        for current_body_style in 1..=body_style_count {
                                            if target.units.iter().any(|existing| {
                                                existing.unit_number == current_unit
                                                    && existing.body_style == current_body_style
                                            }) {
                                                continue;
                                            }

                                            let unit_name = target
                                                .units
                                                .iter()
                                                .find(|existing| {
                                                    existing.unit_number == current_unit
                                                })
                                                .and_then(|existing| existing.unit_name.clone());

                                            target.units.push(LibSymbolUnit {
                                                name: format!(
                                                    "{}_{}_{}",
                                                    target.name, current_unit, current_body_style
                                                ),
                                                unit_number: current_unit,
                                                body_style: current_body_style,
                                                unit_name,
                                                draw_item_kinds: Vec::new(),
                                                draw_items: Vec::new(),
                                            });
                                        }
                                    }

                                    target
                                        .units
                                        .sort_by_key(|unit| (unit.unit_number, unit.body_style));

                                    let materialized_unit_number = item.unit_number.max(1);
                                    let materialized_body_style = item.body_style.max(1);
                                    let unit_index = target
                                        .units
                                        .iter()
                                        .position(|existing| {
                                            existing.unit_number == materialized_unit_number
                                                && existing.body_style == materialized_body_style
                                        })
                                        .expect("materialized lib symbol unit must exist");
                                    target.units[unit_index].name = format!(
                                        "{}_{}_{}",
                                        target.name, item.unit_number, item.body_style
                                    );
                                    target.units[unit_index]
                                        .draw_item_kinds
                                        .push(item.kind.clone());
                                    target.units[unit_index].draw_items.push(item.clone());
                                }
                            }
                        }

                        if let Some(keywords) = derived.keywords.as_ref()
                            && !keywords.is_empty()
                        {
                            target.keywords = Some(keywords.clone());
                        }

                        if !derived.fp_filters.is_empty() {
                            target.fp_filters_specified = true;
                            target.fp_filters = derived.fp_filters.clone();
                        }

                        if include_embedded_files {
                            for embedded_file in &derived.embedded_files {
                                let already_present =
                                    embedded_file.name.as_ref().is_some_and(|name| {
                                        target
                                            .embedded_files
                                            .iter()
                                            .any(|existing| existing.name.as_ref() == Some(name))
                                    });

                                if !already_present {
                                    target.embedded_files.push(embedded_file.clone());
                                }
                            }
                        }
                    };

                for derived in parent_chain.iter().rev().skip(1) {
                    apply_overrides(&mut flattened, derived, false);
                }

                flattened.lib_id = symbol.lib_id.clone();
                flattened.name = symbol.name.clone();
                flattened.extends = None;

                apply_overrides(&mut flattened, &symbol, true);

                let immediate_parent = parent_chain
                    .first()
                    .expect("non-empty parent chain has an immediate parent");
                flattened.excluded_from_sim = immediate_parent.excluded_from_sim;
                flattened.in_bom = immediate_parent.in_bom;
                flattened.on_board = immediate_parent.on_board;

                for unit in &mut flattened.units {
                    unit.name = format!(
                        "{}_{}_{}",
                        flattened.name, unit.unit_number, unit.body_style
                    );
                }

                flattened
            }
        } else {
            symbol.clone()
        };

        flattened.description = flattened
            .properties
            .iter()
            .find(|property| property.kind == PropertyKind::SymbolDescription)
            .map(|property| property.value.clone())
            .filter(|value| !value.is_empty());
        for unit in &mut flattened.units {
            unit.draw_items.sort_by(LibDrawItem::cmp_kicad_draw_order);
            unit.draw_item_kinds = unit
                .draw_items
                .iter()
                .map(|item| item.kind.clone())
                .collect();
        }
        stack.remove(lib_id);
        cache.insert(lib_id.to_string(), flattened.clone());
        Some(flattened)
    }

    fn has_legacy_alternate_body_style(
        idx: usize,
        symbols: &[LibSymbol],
        symbol_index: &std::collections::HashMap<String, usize>,
        cache: &mut std::collections::HashMap<usize, bool>,
    ) -> bool {
        if let Some(cached) = cache.get(&idx) {
            return *cached;
        }

        let symbol = &symbols[idx];

        if symbol.has_legacy_alternate_body_style() {
            cache.insert(idx, true);
            return true;
        }

        if let Some(parent_name) = symbol.extends.as_ref() {
            if let Some(parent_idx) = symbol_index.get(parent_name) {
                let inherited = Self::has_legacy_alternate_body_style(
                    *parent_idx,
                    symbols,
                    symbol_index,
                    cache,
                );
                cache.insert(idx, inherited);
                return inherited;
            }
        }

        cache.insert(idx, false);
        false
    }

    fn fixup_embedded_data(&mut self) {
        let global_files: std::collections::HashMap<String, EmbeddedFile> = self
            .screen
            .embedded_files
            .iter()
            .filter_map(|file| Some((file.name.clone()?, file.clone())))
            .collect();

        let hydrate_files = |files: &mut Vec<EmbeddedFile>| {
            for embedded_file in files {
                if let Some(name) = embedded_file.name.as_ref() {
                    if let Some(file) = global_files.get(name) {
                        if embedded_file.checksum.is_none() {
                            embedded_file.checksum = file.checksum.clone();
                        }
                        if embedded_file.file_type.is_none() {
                            embedded_file.file_type = file.file_type;
                        }
                        if embedded_file.data.is_none() {
                            embedded_file.data = file.data.clone();
                        }
                    }
                }
            }
        };

        for lib_symbol in &mut self.screen.lib_symbols {
            hydrate_files(&mut lib_symbol.embedded_files);
        }

        for item in &mut self.screen.items {
            if let SchItem::Symbol(symbol) = item {
                if let Some(lib_symbol) = symbol.lib_symbol.as_mut() {
                    hydrate_files(&mut lib_symbol.embedded_files);
                }
            }
        }
    }

    fn resolve_groups(&mut self) {
        if self.pending_groups.is_empty() {
            return;
        }

        for group_info in &self.pending_groups {
            self.screen.items.push(SchItem::Group(Group {
                name: group_info.name.clone(),
                uuid: group_info.uuid.clone(),
                lib_id: group_info.lib_id.clone(),
                members: Vec::new(),
            }));
        }

        let pending_groups = self.pending_groups.drain(..).collect::<Vec<_>>();

        for group_info in pending_groups {
            let Some(group_uuid) = group_info.uuid.as_ref() else {
                continue;
            };

            let Some(group_index) = self.get_item_index_by_uuid(group_uuid) else {
                continue;
            };

            let resolved_members = group_info
                .member_uuids
                .into_iter()
                .filter(|member_uuid| self.get_item_index_by_uuid(member_uuid).is_some())
                .collect::<Vec<_>>();

            let SchItem::Group(group) = &mut self.screen.items[group_index] else {
                continue;
            };

            group.members = resolved_members;
        }

        self.groups_sanity_check();
    }

    fn get_item_index_by_uuid(&self, uuid: &str) -> Option<usize> {
        self.screen
            .items
            .iter()
            .enumerate()
            .find_map(|(idx, item)| (Self::item_uuid(item) == Some(uuid)).then_some(idx))
    }

    fn item_uuid(item: &SchItem) -> Option<&str> {
        match item {
            SchItem::Junction(item) => item.uuid.as_deref(),
            SchItem::NoConnect(item) => item.uuid.as_deref(),
            SchItem::BusEntry(item) => item.uuid.as_deref(),
            SchItem::Wire(item) | SchItem::Bus(item) | SchItem::Polyline(item) => {
                item.uuid.as_deref()
            }
            SchItem::Label(item) => item.uuid.as_deref(),
            SchItem::Text(item) => item.uuid.as_deref(),
            SchItem::TextBox(item) => item.uuid.as_deref(),
            SchItem::Table(item) => item.uuid.as_deref(),
            SchItem::Image(item) => item.uuid.as_deref(),
            SchItem::Shape(item) => item.uuid.as_deref(),
            SchItem::Symbol(item) => item.uuid.as_deref(),
            SchItem::Sheet(item) => item.uuid.as_deref(),
            SchItem::Group(item) => item.uuid.as_deref(),
        }
    }

    fn groups_sanity_check(&mut self) {
        loop {
            let groups = self
                .screen
                .items
                .iter()
                .enumerate()
                .filter_map(|(idx, item)| match item {
                    SchItem::Group(group) => Some((idx, group)),
                    _ => None,
                })
                .collect::<Vec<_>>();

            let group_indices = groups
                .iter()
                .filter_map(|(idx, group)| Some((group.uuid.as_ref()?.clone(), *idx)))
                .collect::<std::collections::HashMap<_, _>>();

            let mut parent = std::collections::HashMap::<String, String>::new();

            for (_, group) in &groups {
                let Some(parent_uuid) = group.uuid.as_ref() else {
                    continue;
                };

                for member in &group.members {
                    if group_indices.contains_key(member) {
                        parent.entry(member.clone()).or_insert(parent_uuid.clone());
                    }
                }
            }

            let mut removed_uuid = None;
            let mut known_cycle_free = std::collections::HashSet::<String>::new();

            for (_, group) in &groups {
                let Some(start_uuid) = group.uuid.as_ref() else {
                    continue;
                };

                if known_cycle_free.contains(start_uuid) {
                    continue;
                }

                let mut current_chain = std::collections::HashSet::<String>::new();
                let mut current = start_uuid.clone();

                loop {
                    if current_chain.contains(&current) {
                        removed_uuid = Some(current);
                        break;
                    }

                    if known_cycle_free.contains(&current) {
                        break;
                    }

                    current_chain.insert(current.clone());

                    let Some(next) = parent.get(&current).cloned() else {
                        break;
                    };

                    current = next;
                }

                if removed_uuid.is_some() {
                    break;
                }

                known_cycle_free.extend(current_chain);
            }

            let Some(removed_uuid) = removed_uuid else {
                break;
            };

            if let Some(remove_idx) = group_indices.get(&removed_uuid).copied() {
                self.screen.items.remove(remove_idx);
            } else {
                break;
            }
        }

        let valid_uuids = self
            .screen
            .items
            .iter()
            .filter_map(Self::item_uuid)
            .map(str::to_string)
            .collect::<std::collections::HashSet<_>>();

        for item in &mut self.screen.items {
            if let SchItem::Group(group) = item {
                group.members.retain(|member| valid_uuids.contains(member));
            }
        }
    }

    fn validation(&self, span: Option<Span>, message: impl Into<String>) -> Error {
        self.validation_diagnostic(
            span,
            Diagnostic::validation("schematic-parse", message.into()),
        )
    }

    fn validation_diagnostic(&self, span: Option<Span>, diagnostic: Diagnostic) -> Error {
        let mut diagnostic = diagnostic.with_path(self.path.clone());
        if let Some(span) = span {
            diagnostic = diagnostic.with_span(span);
            let (line, column) = self.offset_to_line_column(span.start);
            diagnostic = diagnostic.with_position(line, column);
        }
        Error::Validation {
            path: self.path.clone(),
            diagnostic,
        }
    }

    fn offset_to_line_column(&self, offset: usize) -> (usize, usize) {
        let clamped = offset.min(self.source.len());
        let mut line = 1usize;
        let mut column = 1usize;

        for ch in self.source[..clamped].chars() {
            if ch == '\n' {
                line += 1;
                column = 1;
            } else {
                column += 1;
            }
        }

        (line, column)
    }
}

#[cfg(test)]
mod parser_tests {
    use super::{
        KiCadSchematicParser, ParsedEdaTextOwner, Text, TextKind, kiid_from_string,
        kiid_path_as_string,
    };
    use crate::token::lex;
    use std::path::PathBuf;

    #[test]
    fn reads_jfif_jpeg_ppi_in_inches() {
        let data = [
            0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0x00, 0x01, 0x02, 0x01,
            0x01, 0x2C, 0x01, 0x2C, 0x00, 0x00, 0xFF, 0xD9,
        ];

        assert_eq!(KiCadSchematicParser::read_jpeg_ppi(&data), Some(300.0));
        assert_eq!(KiCadSchematicParser::read_image_ppi(&data), Some(300.0));
    }

    #[test]
    fn reads_jfif_jpeg_density_in_centimeters() {
        let data = [
            0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0x00, 0x01, 0x02, 0x02,
            0x00, 0x76, 0x00, 0x76, 0x00, 0x00, 0xFF, 0xD9,
        ];

        assert_eq!(KiCadSchematicParser::read_jpeg_ppi(&data), Some(299.72));
        assert_eq!(KiCadSchematicParser::read_image_ppi(&data), Some(299.72));
    }

    #[test]
    fn parse_eda_text_accepts_direct_href_entry() {
        let tokens = lex(r#"(href "https://example.com")"#).expect("lex");
        let mut parser = KiCadSchematicParser::new(
            PathBuf::from("direct_href.kicad_sch"),
            r#"(href "https://example.com")"#.to_string(),
            tokens,
        );
        parser.need_left().expect("open href section");

        let mut text = Text::new(TextKind::Text, "hello".to_string());
        parser
            .parse_eda_text(ParsedEdaTextOwner::text(&mut text), true, true)
            .expect("direct href should parse like upstream");

        assert_eq!(
            text.effects
                .as_ref()
                .and_then(|effects| effects.hyperlink.as_deref()),
            Some("https://example.com")
        );
        assert_eq!(parser.idx, parser.tokens.len() - 1);
    }

    #[test]
    fn kiid_path_parses_and_formats_each_segment() {
        assert_eq!(
            kiid_path_as_string("//AABBCCDD-0000-0000-0000-000000000001//1234/"),
            "/aabbccdd-0000-0000-0000-000000000001/00000000-0000-0000-0000-000000001234"
        );
        assert_eq!(kiid_path_as_string("/"), "");
    }

    #[test]
    fn malformed_kiid_path_segment_uses_kicad_random_fallback_shape() {
        let generated = kiid_from_string("invalid");
        assert_eq!(generated.get_version_num(), 4);
    }

    // upstream: SCH_IO_KICAD_SEXPR_PARSER::parseSymbolArc() applies its
    //   complement/179.5deg adjustment only when m_requiredVersion <= 20230121
    #[test]
    fn legacy_library_version_adjusts_semicircle_arc_at_parse() {
        fn only_arc(version: i32) -> crate::model::LibDrawItem {
            let source = format!(
                "(kicad_symbol_lib (version {version}) (generator \"test\") \
                 (symbol \"ARC180\" \
                 (arc (start -1 0) (mid 0 1) (end 1 0) \
                 (stroke (width 0) (type default)) (fill (type none)))))"
            );
            let tokens = lex(&source).expect("lex");
            let parser =
                KiCadSchematicParser::new(PathBuf::from("legacy.kicad_sym"), source, tokens);
            let symbols = parser.parse_symbol_library().expect("parse symbol library");
            symbols[0]
                .units
                .iter()
                .flat_map(|unit| unit.draw_items.iter())
                .find(|item| item.kind == "arc")
                .expect("arc draw item")
                .clone()
        }

        let legacy = only_arc(20230121);
        assert_eq!(legacy.points.len(), 2);
        let center = legacy.arc_center.expect("adjusted center");
        assert_eq!(center[0], 0.0);
        // Library Y is negated at parse (parse_xy2_lib), so the 179.5deg
        // center offset lands at +44 IU internally.
        assert!((center[1] - 0.0044).abs() < 0.0002);

        let current = only_arc(20230122);
        assert_eq!(current.points.len(), 3);
        assert_eq!(current.arc_center, None);
    }
}

// upstream: KIID_PATH::KIID_PATH( const wxString& ) followed by KIID_PATH::AsString
// parity_status: partial
// local_kind: upstream-native
// divergence: Boost and Rust UUID string generators may accept different noncanonical spellings
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(crate) fn kiid_path_as_string(path: &str) -> String {
    path.split('/')
        .filter(|segment| !segment.is_empty())
        .map(|segment| format!("/{}", kiid_from_string(segment).hyphenated()))
        .collect()
}

// upstream: KIID::KIID( const std::string& )
// parity_status: partial
// local_kind: upstream-native
// divergence: Rust UUID parsing may accept a different set of noncanonical strings than Boost
// local_only_reason: shares KiCad's KIID conversion across schematic UUIDs and path segments
// replaced_by: none
// remove_when: none
fn kiid_from_string(raw: &str) -> Uuid {
    if !raw.is_empty() && raw.len() <= 8 && raw.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        let mut bytes = [0_u8; 16];
        let padded = format!("{raw:0>8}");

        for i in 0..4 {
            bytes[12 + i] = u8::from_str_radix(&padded[i * 2..i * 2 + 2], 16).unwrap_or_default();
        }

        Uuid::from_bytes(bytes)
    } else {
        Uuid::parse_str(raw).unwrap_or_else(|_| Uuid::new_v4())
    }
}

