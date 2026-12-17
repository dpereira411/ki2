#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::connectivity::*;

#[test]
fn reduced_project_net_identity_covers_non_anchor_label_points() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_project_points_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));

    fs::write(
        &path,
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (uuid "73050000-0000-0000-0000-000000000003")
  (paper "A4")
  (lib_symbols
(symbol "Device:R"
  (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1))))
  (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1))))
  (symbol "R_1_1"
    (pin passive line (at 0 0 180) (length 2.54)
      (name "~" (effects (font (size 1 1))))
      (number "1" (effects (font (size 1 1))))))))
  (symbol
(lib_id "Device:R")
(uuid "73050000-0000-0000-0000-000000000004")
(at 0 0 0)
(property "Reference" "R1" (at 0 0 0) (effects (font (size 1 1))))
(property "Value" "10k" (at 0 0 0) (effects (font (size 1 1)))))
  (wire (pts (xy 0 0) (xy 10 0)))
  (global_label "NET_A" (shape input) (at 10 0 0) (effects (font (size 1 1)))))"#,
    )
    .expect("write schematic");

    let loaded = load_schematic_tree(&path).expect("load tree");
    let sheet_path = loaded
        .sheet_paths
        .iter()
        .find(|sheet_path| sheet_path.instance_path.is_empty())
        .cloned()
        .expect("root sheet path");
    let project = SchematicProject::from_load_result(loaded);

    let graph = project.reduced_project_net_graph(false);
    let net = resolve_reduced_project_net_at(&graph, &sheet_path, [10.0, 0.0])
        .expect("project net at label point");

    assert_eq!(net.name, "NET_A");

    let _ = fs::remove_file(path);
}

#[test]
fn reduced_project_label_identity_can_differ_from_generic_point_identity() {
    let reduced = crate::connectivity::ReducedProjectNetGraph {
        dangling_directive_label_links: Vec::new(),
        junction_endpoints: BTreeMap::new(),
        nc_pin_connected_points: BTreeMap::new(),
        named_label_entries: Vec::new(),
        live_wire_items_by_path: BTreeMap::new(),
        live_bus_items_by_path: BTreeMap::new(),
        label_name_caches: ReducedProjectLabelNameCaches::default(),
        live_point_subgraph_identities: BTreeMap::new(),
        live_sheet_pin_subgraph_identities: BTreeMap::new(),
        live_item_subgraph_identities: BTreeMap::new(),
        live_handle_positions: BTreeMap::new(),
        live_label_subgraph_identities: BTreeMap::new(),
        live_no_connect_subgraph_identities: BTreeMap::new(),
        live_symbol_pin_identities: crate::connectivity::LiveSymbolPinIdentities::default(),
        live_bus_entry_identities: crate::connectivity::LiveBusEntryIdentities::default(),
        live_bus_connection_owners_by_ptr: BTreeMap::new(),
        live_base_pin_points: std::collections::BTreeMap::new(),
        live_hierarchy_parents: crate::connectivity::LiveHierarchyParentMap::default(),
        reduced_hier_child_index_map: std::collections::BTreeMap::new(),
        reduced_base_pin_points: std::collections::BTreeMap::new(),
        live_subgraphs_by_name: std::collections::BTreeMap::new(),
        live_subgraphs_by_sheet_and_name: std::collections::BTreeMap::new(),
        live_run_erc_handles: Vec::new(),
        live_creation_ranks: std::collections::BTreeMap::new(),
        live_handles_by_instance: std::collections::BTreeMap::new(),
        live_subgraphs: Vec::new(),
        subgraphs: vec![
            ReducedProjectSubgraphEntry {
                subgraph_code: 1,
                code: 1,
                name: "label-net".to_string(),
                resolved_connection: test_net_connection(
                    "label-net",
                    "LABEL_LOCAL",
                    "/LABEL_LOCAL",
                    "",
                ),
                driver_connection: test_net_connection(
                    "label-net",
                    "LABEL_LOCAL",
                    "/LABEL_LOCAL",
                    "",
                ),
                chosen_driver_index: None,
                drivers: Vec::new(),
                class: "LabelClass".to_string(),
                netclasses: Default::default(),
                source_items: BTreeMap::new(),
                has_no_connect: false,
                sheet_instance_path: String::new(),
                anchor: PointKey(0, 0),
                points: vec![PointKey(0, 0)],
                nodes: Vec::new(),
                base_pins: Vec::new(),
                label_links: vec![ReducedLabelLink {
                    schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                    source_item_index: 0,
                    label_uuid: None,
                    at: PointKey(0, 0),
                    kind: LabelKind::Global,
                    dangling: false,
                    non_endpoint_wire_segment_count: 0,
                    connection: test_net_connection(
                        "label-net",
                        "LABEL_LOCAL",
                        "/LABEL_LOCAL",
                        "",
                    ),
                }],
                no_connect_points: Vec::new(),
                hier_sheet_pins: Vec::new(),
                hier_ports: Vec::new(),
                bus_members: Vec::new(),
                bus_items: Vec::new(),
                wire_items: Vec::new(),
                bus_neighbor_links: Vec::new(),
                bus_parent_links: Vec::new(),
                bus_parent_indexes: Vec::new(),
                hier_parent_index: None,
                hier_child_indexes: Vec::new(),
            },
            ReducedProjectSubgraphEntry {
                subgraph_code: 2,
                code: 2,
                name: "point-net".to_string(),
                resolved_connection: test_net_connection(
                    "point-net",
                    "POINT_LOCAL",
                    "/POINT_LOCAL",
                    "",
                ),
                driver_connection: test_net_connection(
                    "point-net",
                    "POINT_LOCAL",
                    "/POINT_LOCAL",
                    "",
                ),
                chosen_driver_index: None,
                drivers: Vec::new(),
                class: "PointClass".to_string(),
                netclasses: Default::default(),
                source_items: BTreeMap::new(),
                has_no_connect: false,
                sheet_instance_path: String::new(),
                anchor: PointKey(0, 0),
                points: vec![PointKey(0, 0)],
                nodes: Vec::new(),
                base_pins: Vec::new(),
                label_links: Vec::new(),
                no_connect_points: Vec::new(),
                hier_sheet_pins: Vec::new(),
                hier_ports: Vec::new(),
                bus_members: Vec::new(),
                bus_items: Vec::new(),
                wire_items: Vec::new(),
                bus_neighbor_links: Vec::new(),
                bus_parent_links: Vec::new(),
                bus_parent_indexes: Vec::new(),
                hier_parent_index: None,
                hier_child_indexes: Vec::new(),
            },
        ],
        subgraphs_by_name: BTreeMap::new(),
        subgraphs_by_sheet_and_name: BTreeMap::new(),
        symbol_pins_by_symbol: BTreeMap::new(),
        projected_symbol_pin_inventories: Vec::new(),
        pin_subgraph_identities: BTreeMap::new(),
        pin_subgraph_identities_by_location: BTreeMap::new(),
        point_subgraph_identities: BTreeMap::from([(
            String::new(),
            BTreeMap::from([(PointKey(0, 0), 1)]),
        )]),
        label_subgraph_identities: BTreeMap::from([(
            String::new(),
            BTreeMap::from([(
                PointKey(0, 0),
                BTreeMap::from([(crate::connectivity::reduced_label_kind_sort_key(LabelKind::Global), 0)]),
            )]),
        )]),
        no_connect_subgraph_identities: BTreeMap::new(),
        sheet_pin_subgraph_identities: BTreeMap::new(),
        connected_items: ConnectedItemsCache::default(),
    };
    let sheet_path = crate::loader::LoadedSheetPath {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        instance_path: String::new(),
        symbol_path: String::new(),
        sheet_uuid: None,
        sheet_name: Some("Root".to_string()),
        page: Some("1".to_string()),
        sheet_number: 1,
        sheet_count: 1,
    };
    let label = crate::model::Label {
        kind: LabelKind::Global,
        text: "${SHORT_NET_NAME}/${NET_CLASS}/${NET_NAME}".to_string(),
        at: [0.0, 0.0],
        ..crate::model::Label::new(LabelKind::Global, String::new())
    };

    let by_label =
        resolve_reduced_project_net_for_label(&reduced, &sheet_path, &label).expect("label");
    let driver_name =
        resolve_reduced_project_driver_name_for_label(&reduced, &sheet_path, &label)
            .expect("label driver");
    let by_point =
        resolve_reduced_project_net_at(&reduced, &sheet_path, [0.0, 0.0]).expect("point");

    assert_eq!(by_label.name, "label-net");
    assert_eq!(by_label.class, "LabelClass");
    assert_eq!(driver_name, "LABEL_LOCAL");
    assert_eq!(by_point.name, "point-net");
}

// upstream: CONNECTION_GRAPH::updateItemConnectivity() +
//   SCH_SCREEN::TestDanglingEnds() (SCH_LABEL_BASE::UpdateDanglingState
//   bus/wire segment branch) cache adjacency vs the production DSU
//   components on bundled upstream fixtures. Differential only: the DSU
//   path is the temporary oracle, not the Gate 1 acceptance evidence.
//   Bus-entry interior-on-bus membership is intentionally not compared:
//   upstream records it as m_connected_bus_item, not a ConnectedItems
//   edge, so raw cache components legitimately differ from DSU bus
//   groupings on bus_connection child sheets.
#[test]
fn connected_items_cache_matches_dsu_components_on_upstream_fixtures() {
    use std::collections::{BTreeMap, BTreeSet};

    fn find_root(
        uf: &mut BTreeMap<crate::connectivity::ConnectionItemIdentity, crate::connectivity::ConnectionItemIdentity>,
        x: crate::connectivity::ConnectionItemIdentity,
    ) -> crate::connectivity::ConnectionItemIdentity {
        let parent = *uf.get(&x).unwrap_or(&x);
        if parent == x {
            x
        } else {
            let root = find_root(uf, parent);
            uf.insert(x, root);
            root
        }
    }

    for fixture in [
        "tests/upstream/kicad/qa/data/eeschema/netlists/complex_hierarchy_shared/complex_hierarchy.kicad_sch",
        "tests/upstream/kicad/qa/data/eeschema/netlists/test_multiunit_reannotate_5/test_multiunit_reannotate_5.kicad_sch",
        "tests/upstream/kicad/qa/data/eeschema/netlists/bus_connection/bus_connection.kicad_sch",
    ] {
        let path = std::path::Path::new(fixture);
        let loaded = crate::loader::load_schematic_tree(path)
            .unwrap_or_else(|e| panic!("load {fixture}: {e}"));
        let project = crate::core::SchematicProject::from_load_result(loaded);
        let inputs = crate::connectivity::ReducedProjectGraphInputs {
            schematics: &project.schematics,
            sheet_paths: &project.sheet_paths,
            project: project.project.as_ref(),
            current_variant: None,
        };
        for sch in &project.schematics {
            // bus_connection child sheets group bus entries through
            // m_connected_bus_item + processSubGraphs bus links, which
            // raw ConnectedItems components intentionally do not model.
            if fixture.contains("bus_connection")
                && sch.path.file_name().is_some_and(|n| n != "bus_connection.kicad_sch")
            {
                continue;
            }
            let sheet_path = project
                .sheet_paths
                .iter()
                .find(|p| p.schematic_path == sch.path)
                .expect("sheet path for schematic");
            let screen_index = crate::screen_rtree::ScreenItemIndex::new(&sch.screen);
            let occurrence =
                crate::connectivity::update_item_connectivity(&inputs, sch, sheet_path, &screen_index, None);

            let mut uf: BTreeMap<crate::connectivity::ConnectionItemIdentity, crate::connectivity::ConnectionItemIdentity> =
                BTreeMap::new();
            for id in &occurrence.item_order {
                uf.entry(*id).or_insert(*id);
            }
            for (a, neighbors) in &occurrence.by_item {
                for b in neighbors {
                    let ra = find_root(&mut uf, *a);
                    let rb = find_root(&mut uf, *b);
                    if ra != rb {
                        uf.insert(rb, ra);
                    }
                }
            }
            let cache_groups: Vec<BTreeSet<usize>> = {
                let mut by_root: BTreeMap<
                    crate::connectivity::ConnectionItemIdentity,
                    BTreeSet<usize>,
                > = BTreeMap::new();
                for id in &occurrence.item_order {
                    let root = find_root(&mut uf, *id);
                    by_root
                        .entry(root)
                        .or_default()
                        .insert(id.screen_item_index());
                }
                by_root.into_values().collect()
            };
            let dsu = crate::connectivity::collect_connection_components(sch);
            let universe: BTreeSet<usize> = occurrence
                .item_order
                .iter()
                .map(|id| id.screen_item_index())
                .collect();
            let uni: Vec<usize> = universe.iter().copied().collect();
            for (i, &a) in uni.iter().enumerate() {
                // A parent (symbol/sheet) can appear in several identity
                // components via distinct pins; same-component means any
                // cache group containing both parents.
                let _ = i;
                for &b in &uni[i + 1..] {
                    let same_cache =
                        cache_groups.iter().any(|g| g.contains(&a) && g.contains(&b));
                    let same_dsu = dsu.iter().any(|c| {
                        c.source_items.contains_key(&a) && c.source_items.contains_key(&b)
                    });
                    assert_eq!(
                        same_cache, same_dsu,
                        "cache/DSU membership mismatch in {fixture} screen {} for items {a} and {b}",
                        sch.path.display()
                    );
                }
            }
        }
    }
}

// upstream: CONNECTION_SUBGRAPH::ResolveDrivers() priority tiers and
//   candidate ranking (bus superset, power-parent pins, output sheet
//   pins, "-Pad" name quality, alphabetical)
#[test]
fn merge_inputs_from_cache_resolve_drivers_ranking() {
    use std::time::{SystemTime, UNIX_EPOCH};

    let path = env::temp_dir().join(format!(
        "ki2_resolve_drivers_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::write(
        &path,
        r##"(kicad_sch
  (version 20260306)
  (generator "eeschema")
  (paper "A4")
  (lib_symbols
(symbol "testlib:REG" (pin_names (offset 0))
  (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1.27 1.27))))
  (property "Value" "REG" (id 1) (at 0 0 0) (effects (font (size 1.27 1.27))))
  (symbol "REG_1_1"
    (pin passive line (at 0 0 0) (length 1.27)
      (name "P" (effects (font (size 1.27 1.27))))
      (number "1" (effects (font (size 1.27 1.27)))))))
(symbol "testlib:PWRREG" (power) (pin_names (offset 0))
  (property "Reference" "Z" (id 0) (at 0 0 0) (effects (font (size 1.27 1.27))))
  (property "Value" "PWRREG" (id 1) (at 0 0 0) (effects (font (size 1.27 1.27))))
  (symbol "PWRREG_1_1"
    (pin passive line (at 0 0 0) (length 1.27)
      (name "P" (effects (font (size 1.27 1.27))))
      (number "1" (effects (font (size 1.27 1.27)))))))
(symbol "testlib:GPWR" (power) (pin_names (offset 0))
  (property "Reference" "#PWR" (id 0) (at 0 0 0) (effects (font (size 1.27 1.27))))
  (property "Value" "VCC" (id 1) (at 0 0 0) (effects (font (size 1.27 1.27))))
  (symbol "GPWR_1_1"
    (pin power_in line (at 0 0 0) (length 1.27)
      (name "VCC" (effects (font (size 1.27 1.27))))
      (number "1" (effects (font (size 1.27 1.27))))))))
  (symbol (lib_id "testlib:REG") (at 100 100 0) (unit 1)
(uuid "10000000-0000-4000-8000-000000000001")
(property "Reference" "R1" (at 100 100 0) (effects (font (size 1.27 1.27))))
(property "Value" "REG" (at 100 100 0) (effects (font (size 1.27 1.27)))))
  (label "LOC" (at 100 100 0) (effects (font (size 1.27 1.27)))
(uuid "10000000-0000-4000-8000-000000000002"))
  (symbol (lib_id "testlib:REG") (at 200 100 0) (unit 1)
(uuid "10000000-0000-4000-8000-000000000003")
(property "Reference" "R2" (at 200 100 0) (effects (font (size 1.27 1.27))))
(property "Value" "REG" (at 200 100 0) (effects (font (size 1.27 1.27)))))
  (hierarchical_label "HIER" (shape input) (at 200 100 0) (effects (font (size 1.27 1.27)))
(uuid "10000000-0000-4000-8000-000000000004"))
  (label "LOC2" (at 200 100 0) (effects (font (size 1.27 1.27)))
(uuid "10000000-0000-4000-8000-000000000005"))
  (symbol (lib_id "testlib:GPWR") (at 300 100 0) (unit 1)
(uuid "10000000-0000-4000-8000-000000000006")
(property "Reference" "#PWR01" (at 300 100 0) (effects (font (size 1.27 1.27))))
(property "Value" "VCC" (at 300 100 0) (effects (font (size 1.27 1.27)))))
  (global_label "GLOB" (shape input) (at 300 100 0) (effects (font (size 1.27 1.27)))
(uuid "10000000-0000-4000-8000-000000000007"))
  (symbol (lib_id "testlib:PWRREG") (at 400 100 0) (unit 1)
(uuid "10000000-0000-4000-8000-000000000008")
(property "Reference" "Z9" (at 400 100 0) (effects (font (size 1.27 1.27))))
(property "Value" "PWRREG" (at 400 100 0) (effects (font (size 1.27 1.27)))))
  (symbol (lib_id "testlib:REG") (at 400 100 0) (unit 1)
(uuid "10000000-0000-4000-8000-000000000009")
(property "Reference" "A1" (at 400 100 0) (effects (font (size 1.27 1.27))))
(property "Value" "REG" (at 400 100 0) (effects (font (size 1.27 1.27)))))
  (wire (pts (xy 590 110) (xy 610 110))
(stroke (width 0) (type default))
(uuid "10000000-0000-4000-8000-00000000000a"))
  (sheet (at 600 100) (size 20 20)
(stroke (width 0.1524) (type default))
(uuid "10000000-0000-4000-8000-00000000000b")
(property "Sheet name" "SUB" (id 0) (at 600 100 0) (effects (font (size 1.27 1.27))))
(property "Sheet file" "sub.kicad_sch" (id 1) (at 600 100 0) (effects (font (size 1.27 1.27))))
(pin "AAA" input (at 600 110 0) (effects (font (size 1.27 1.27))) (uuid "10000000-0000-4000-8000-00000000000c"))
(pin "ZZZ" output (at 600 110 0) (effects (font (size 1.27 1.27))) (uuid "10000000-0000-4000-8000-00000000000d")))
  (sheet_instances (path "/" (page "1")))
)"##,
    )
    .expect("write schematic");

    let mut schematic = crate::parser::parse_schematic_file(&path).expect("parse schematic");
    for item in &mut schematic.screen.items {
        if let crate::model::SchItem::Symbol(symbol) = item {
            let reference = crate::connectivity::symbol_reference_text(symbol);
            symbol.instances.push(crate::model::SymbolLocalInstance {
                project: String::new(),
                path: "/root".to_string(),
                reference,
                unit: Some(1),
                value: None,
                footprint: None,
                variants: std::collections::BTreeMap::new(),
            });
        }
    }
    let sheet_path = crate::loader::LoadedSheetPath {
        schematic_path: path.clone(),
        instance_path: "/root".to_string(),
        symbol_path: "/root".to_string(),
        sheet_uuid: None,
        sheet_name: None,
        page: Some("1".to_string()),
        sheet_number: 1,
        sheet_count: 1,
    };
    let schematics = std::slice::from_ref(&schematic);
    let sheet_paths = std::slice::from_ref(&sheet_path);
    let graph_inputs = crate::connectivity::ReducedProjectGraphInputs {
        schematics,
        sheet_paths,
        project: None,
        current_variant: None,
    };
    let screen_index = crate::screen_rtree::ScreenItemIndex::new(&schematic.screen);
    let occurrence =
        crate::connectivity::update_item_connectivity(&graph_inputs, &schematic, &sheet_path, &screen_index, None);
    let built = crate::connectivity::build_item_subgraphs(
        &occurrence,
        &|_| true,
        &|_| false,
    );
    let merged = crate::connectivity::merge_inputs_from_cache(
        &occurrence,
        &built,
        &schematic,
        &sheet_path,
        &graph_inputs,
    );

    let item_index = |pred: &dyn Fn(&crate::model::SchItem) -> bool| {
        schematic
            .screen
            .items
            .iter()
            .position(pred)
            .expect("fixture item")
    };
    let label_id = |text: &str| {
        crate::connectivity::ConnectionItemIdentity::ScreenItem {
            screen_item_index: item_index(&|item| {
                matches!(item, crate::model::SchItem::Label(l) if l.text == text)
            }),
        }
    };
    let pin_id = |reference: &str| {
        let parent = item_index(&|item| {
            matches!(item, crate::model::SchItem::Symbol(s)
                if s.properties.iter().any(|p| p.kind == crate::model::PropertyKind::SymbolReference && p.value == reference))
        });
        crate::connectivity::ConnectionItemIdentity::SymbolPin {
            screen_item_index: parent,
            pin_index: 0,
        }
    };
    let sheet_pin_id = |index: usize| {
        let parent = item_index(&|item| matches!(item, crate::model::SchItem::Sheet(_)));
        crate::connectivity::ConnectionItemIdentity::SheetPin {
            screen_item_index: parent,
            pin_index: index,
        }
    };
    let chosen_for = |marker: crate::connectivity::ConnectionItemIdentity| {
        merged
            .iter()
            .find(|sg| sg.items.contains(&marker))
            .map(|sg| (sg.chosen_driver, sg.driver_connection.short_name.clone()))
            .unwrap_or_else(|| panic!("no subgraph for {marker:?}"))
    };

    // G1: local label (LOCAL_LABEL) beats regular pin (PIN).
    assert_eq!(chosen_for(pin_id("R1")), (Some(label_id("LOC")), "LOC".to_string()));
    // G2: local label beats hierarchical label.
    assert_eq!(chosen_for(pin_id("R2")), (Some(label_id("LOC2")), "LOC2".to_string()));
    // G3: global label (GLOBAL) beats global power pin.
    assert_eq!(chosen_for(pin_id("#PWR01")), (Some(label_id("GLOB")), "GLOB".to_string()));
    // G4: power-parent pin (Z9) beats regular pin (A1) at the same tier.
    assert_eq!(chosen_for(pin_id("A1")).0, Some(pin_id("Z9")));
    // G5: output sheet pin beats input sheet pin at the same tier.
    assert_eq!(chosen_for(sheet_pin_id(0)).0, Some(sheet_pin_id(1)));

    let _ = fs::remove_file(&path);
}

// upstream: CONNECTION_GRAPH::buildConnectionGraph() component source
//   cutover seam: the DSU oracle is test-only now; cache-derived
//   components are the sole production path and must reproduce the
//   oracle's universe-restricted partition exactly on these fixtures.
#[test]
fn cache_derived_components_match_dsu_oracle_partition() {
    let path = std::path::Path::new(
        "tests/upstream/kicad/qa/data/eeschema/netlists/complex_hierarchy_shared/complex_hierarchy.kicad_sch",
    );
    let loaded = crate::loader::load_schematic_tree(path).expect("load");
    let project = crate::core::SchematicProject::from_load_result(loaded);
    let inputs = crate::connectivity::ReducedProjectGraphInputs {
        schematics: &project.schematics,
        sheet_paths: &project.sheet_paths,
        project: project.project.as_ref(),
        current_variant: None,
    };
    for sch in &project.schematics {
        let sheet_path = project
            .sheet_paths
            .iter()
            .find(|p| p.schematic_path == sch.path)
            .expect("sheet path");
        let screen_index = crate::screen_rtree::ScreenItemIndex::new(&sch.screen);
        let occurrence =
            crate::connectivity::update_item_connectivity(&inputs, sch, sheet_path, &screen_index, None);
        let (dsu_components, split_bus_wires) =
            crate::connectivity::collect_reduced_graph_connection_components(sch, Some(sheet_path));
        assert!(!split_bus_wires, "fixture screen unexpectedly splits bus wires");
        let derived = crate::connectivity::build_occurrence_merge_subgraphs(
            &occurrence,
            sch,
            sheet_path,
            &inputs,
        );
        let universe: std::collections::BTreeSet<usize> = occurrence
            .item_order
            .iter()
            .map(|id| id.screen_item_index())
            .collect();
        let partition = |components: &[crate::connectivity::ConnectionComponent]| {
            components
                .iter()
                .map(|c| {
                    c.source_items
                        .keys()
                        .copied()
                        .filter(|parent| universe.contains(parent))
                        .collect::<std::collections::BTreeSet<usize>>()
                })
                .filter(|g: &std::collections::BTreeSet<usize>| !g.is_empty())
                .collect::<std::collections::BTreeSet<_>>()
        };
        // Differential: every derived group is an exact union of whole
        // DSU oracle groups (adapter absorption merges only), and the
        // two partitions cover the same universe.
        let derived_partition: std::collections::BTreeSet<std::collections::BTreeSet<usize>> =
            derived
                .iter()
                .filter(|sg| !sg.absorbed)
                .map(|sg| {
                    sg.items
                        .iter()
                        .map(|id| id.screen_item_index())
                        .filter(|parent| universe.contains(parent))
                        .collect::<std::collections::BTreeSet<usize>>()
                })
                .filter(|g: &std::collections::BTreeSet<usize>| !g.is_empty())
                .collect();
        let dsu_partition = partition(&dsu_components);
        let derived_union: std::collections::BTreeSet<usize> =
            derived_partition.iter().flatten().copied().collect();
        let dsu_union: std::collections::BTreeSet<usize> =
            dsu_partition.iter().flatten().copied().collect();
        assert_eq!(
            derived_union, dsu_union,
            "cache-derived and DSU partitions cover different universes for {}",
            sch.path.display()
        );
        for group in &derived_partition {
            let contained: std::collections::BTreeSet<usize> = dsu_partition
                .iter()
                .filter(|dsu_group| group.is_superset(*dsu_group))
                .flatten()
                .copied()
                .collect();
            assert_eq!(
                &contained, group,
                "derived group should be a union of DSU groups for {}",
                sch.path.display()
            );
        }
    }

    // Bus-connection child sheets group bus entries through
    // m_connected_bus_item bus-neighbor links; adoption is via the
    // post-merge bus-linked partition (level B gate).
    let path = std::path::Path::new(
        "tests/upstream/kicad/qa/data/eeschema/netlists/bus_connection/bus_connection.kicad_sch",
    );
    let loaded = crate::loader::load_schematic_tree(path).expect("load");
    let project = crate::core::SchematicProject::from_load_result(loaded);
    let inputs = crate::connectivity::ReducedProjectGraphInputs {
        schematics: &project.schematics,
        sheet_paths: &project.sheet_paths,
        project: project.project.as_ref(),
        current_variant: None,
    };
    let sch = project
        .schematics
        .iter()
        .find(|s| s.path.file_name().is_some_and(|n| n == "a.kicad_sch"))
        .expect("child schematic a");
    let sheet_path = project
        .sheet_paths
        .iter()
        .find(|p| p.schematic_path == sch.path)
        .expect("sheet path");
    let screen_index = crate::screen_rtree::ScreenItemIndex::new(&sch.screen);
    let occurrence =
        crate::connectivity::update_item_connectivity(&inputs, sch, sheet_path, &screen_index, None);
    // Differential: cache-derived components for the bus-entry child
    // sheet must refine the unsplit DSU oracle partition (layered
    // copies may split bus/wire layers, never merge across nets).
    let (_, split_bus_wires) =
        crate::connectivity::collect_reduced_graph_connection_components(sch, Some(sheet_path));
    assert!(!split_bus_wires, "fixture screen should not split bus wires");
    let dsu_components = crate::connectivity::collect_connection_components(sch);
    let derived = crate::connectivity::build_occurrence_merge_subgraphs(
        &occurrence,
        sch,
        sheet_path,
        &inputs,
    );
    let universe: std::collections::BTreeSet<usize> = occurrence
        .item_order
        .iter()
        .map(|id| id.screen_item_index())
        .collect();
    let unsplit_identities: Vec<std::collections::BTreeSet<crate::connectivity::ConnectionItemIdentity>> =
        dsu_components
            .iter()
            .map(|c| {
                c.members
                    .iter()
                    .map(|m| m.source_item)
                    .filter(|id| universe.contains(&id.screen_item_index()))
                    .collect()
            })
            .collect();
    for component in derived.iter().filter(|sg| !sg.absorbed) {
        let identities: std::collections::BTreeSet<crate::connectivity::ConnectionItemIdentity> =
            component
                .items
                .iter()
                .copied()
                .filter(|id| universe.contains(&id.screen_item_index()))
                .collect();
        if identities.is_empty() {
            continue;
        }
        assert!(
            unsplit_identities
                .iter()
                .any(|unsplit| identities.is_subset(unsplit)),
            "derived component should refine an unsplit DSU component"
        );
    }
}

#[test]
fn reduced_wire_endpoint_owner_skips_only_the_current_record() {
    let mut subgraph = test_net_subgraph(
        1,
        test_net_connection("/SIG", "SIG", "/SIG", ""),
        Vec::new(),
        "",
    );
    let endpoint = PointKey(10, 0);
    subgraph.wire_items = vec![
        ReducedSubgraphWireItem {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            start: PointKey(0, 0),
            end: endpoint,
            is_bus_entry: false,
            start_is_wire_side: false,
            connected_bus_subgraph_index: None,
        },
        ReducedSubgraphWireItem {
            schematic_path: std::path::PathBuf::from("root.kicad_sch"),
            start: endpoint,
            end: PointKey(20, 0),
            is_bus_entry: false,
            start_is_wire_side: false,
            connected_bus_subgraph_index: None,
        },
    ];

    assert!(crate::connectivity::reduced_subgraph_endpoint_has_owner(
        &subgraph,
        endpoint,
        false,
        Some(&subgraph.wire_items[0]),
    ));
    assert!(crate::connectivity::reduced_subgraph_endpoint_has_owner(
        &subgraph,
        endpoint,
        false,
        Some(&subgraph.wire_items[1]),
    ));
}

#[test]
fn reduced_wire_endpoint_owner_uses_same_name_neighbor_wire_segment() {
    let graph = ReducedProjectNetGraph {
        subgraphs: vec![
            ReducedProjectSubgraphEntry {
                subgraph_code: 1,
                code: 1,
                name: "/SIG".to_string(),
                resolved_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
                driver_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
                chosen_driver_index: None,
                drivers: Vec::new(),
                class: String::new(),
                netclasses: Default::default(),
                source_items: BTreeMap::new(),
                has_no_connect: false,
                sheet_instance_path: String::new(),
                anchor: PointKey(0, 0),
                points: Vec::new(),
                nodes: Vec::new(),
                base_pins: Vec::new(),
                label_links: Vec::new(),
                no_connect_points: Vec::new(),
                hier_sheet_pins: Vec::new(),
                hier_ports: Vec::new(),
                bus_members: Vec::new(),
                bus_items: Vec::new(),
                wire_items: vec![ReducedSubgraphWireItem {
                    schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                    start: PointKey(0, 0),
                    end: PointKey(10, 0),
                    is_bus_entry: false,
                    start_is_wire_side: false,
                    connected_bus_subgraph_index: None,
                }],
                bus_neighbor_links: Vec::new(),
                bus_parent_links: Vec::new(),
                bus_parent_indexes: Vec::new(),
                hier_parent_index: None,
                hier_child_indexes: Vec::new(),
            },
            ReducedProjectSubgraphEntry {
                subgraph_code: 2,
                code: 2,
                name: "/SIG".to_string(),
                resolved_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
                driver_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
                chosen_driver_index: None,
                drivers: Vec::new(),
                class: String::new(),
                netclasses: Default::default(),
                source_items: BTreeMap::new(),
                has_no_connect: false,
                sheet_instance_path: String::new(),
                anchor: PointKey(10, 0),
                points: Vec::new(),
                nodes: Vec::new(),
                base_pins: Vec::new(),
                label_links: Vec::new(),
                no_connect_points: Vec::new(),
                hier_sheet_pins: Vec::new(),
                hier_ports: Vec::new(),
                bus_members: Vec::new(),
                bus_items: Vec::new(),
                wire_items: vec![ReducedSubgraphWireItem {
                    schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                    start: PointKey(10, 0),
                    end: PointKey(20, 0),
                    is_bus_entry: false,
                    start_is_wire_side: false,
                    connected_bus_subgraph_index: None,
                }],
                bus_neighbor_links: Vec::new(),
                bus_parent_links: Vec::new(),
                bus_parent_indexes: Vec::new(),
                hier_parent_index: None,
                hier_child_indexes: Vec::new(),
            },
        ],
        live_subgraphs: Vec::new(),
        dangling_directive_label_links: Vec::new(),
        junction_endpoints: BTreeMap::new(),
        nc_pin_connected_points: BTreeMap::new(),
        named_label_entries: Vec::new(),
        live_wire_items_by_path: BTreeMap::new(),
        live_bus_items_by_path: BTreeMap::new(),
        label_name_caches: ReducedProjectLabelNameCaches::default(),
        live_point_subgraph_identities: BTreeMap::new(),
        live_sheet_pin_subgraph_identities: BTreeMap::new(),
        live_item_subgraph_identities: BTreeMap::new(),
        live_handle_positions: BTreeMap::new(),
        live_label_subgraph_identities: BTreeMap::new(),
        live_no_connect_subgraph_identities: BTreeMap::new(),
        live_symbol_pin_identities: crate::connectivity::LiveSymbolPinIdentities::default(),
        live_bus_entry_identities: crate::connectivity::LiveBusEntryIdentities::default(),
        live_bus_connection_owners_by_ptr: BTreeMap::new(),
        live_base_pin_points: std::collections::BTreeMap::new(),
        live_hierarchy_parents: crate::connectivity::LiveHierarchyParentMap::default(),
        reduced_hier_child_index_map: std::collections::BTreeMap::new(),
        reduced_base_pin_points: std::collections::BTreeMap::new(),
        live_subgraphs_by_name: std::collections::BTreeMap::new(),
        live_subgraphs_by_sheet_and_name: std::collections::BTreeMap::new(),
        live_run_erc_handles: Vec::new(),
        live_creation_ranks: std::collections::BTreeMap::new(),
        live_handles_by_instance: std::collections::BTreeMap::new(),
        subgraphs_by_name: BTreeMap::from([("/SIG".to_string(), vec![0, 1])]),
        subgraphs_by_sheet_and_name: BTreeMap::from([
            (
                String::new(),
                BTreeMap::from([
                    ("/SIG".to_string(), vec![0, 1]),
                ]),
            ),
        ]),
        symbol_pins_by_symbol: BTreeMap::new(),
        projected_symbol_pin_inventories: Vec::new(),
        pin_subgraph_identities: BTreeMap::new(),
        pin_subgraph_identities_by_location: BTreeMap::new(),
        point_subgraph_identities: BTreeMap::new(),
        label_subgraph_identities: BTreeMap::new(),
        no_connect_subgraph_identities: BTreeMap::new(),
        sheet_pin_subgraph_identities: BTreeMap::new(),
        connected_items: ConnectedItemsCache::default(),
    };

    assert!(crate::connectivity::reduced_same_sheet_named_neighbor_endpoint_has_owner(
        &graph,
        &graph.subgraphs[0],
        PointKey(10, 0),
        false,
    ));
}

#[test]
fn live_wire_endpoint_owner_uses_same_name_neighbor_wire_segment() {
    let graph = test_graph_with_live_subgraphs(vec![
        ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "/SIG".to_string(),
            resolved_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
            driver_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
            chosen_driver_index: None,
            drivers: Vec::new(),
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: String::new(),
            anchor: PointKey(0, 0),
            points: Vec::new(),
            nodes: Vec::new(),
            base_pins: Vec::new(),
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: Vec::new(),
            wire_items: vec![ReducedSubgraphWireItem {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                start: PointKey(0, 0),
                end: PointKey(10, 0),
                is_bus_entry: false,
                start_is_wire_side: false,
                connected_bus_subgraph_index: None,
            }],
            bus_neighbor_links: Vec::new(),
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        },
        ReducedProjectSubgraphEntry {
            subgraph_code: 2,
            code: 2,
            name: "/SIG".to_string(),
            resolved_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
            driver_connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
            chosen_driver_index: None,
            drivers: Vec::new(),
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: String::new(),
            anchor: PointKey(10, 0),
            points: Vec::new(),
            nodes: Vec::new(),
            base_pins: Vec::new(),
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: Vec::new(),
            wire_items: vec![ReducedSubgraphWireItem {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                start: PointKey(10, 0),
                end: PointKey(20, 0),
                is_bus_entry: false,
                start_is_wire_side: false,
                connected_bus_subgraph_index: None,
            }],
            bus_neighbor_links: Vec::new(),
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        },
    ]);

    assert!(crate::connectivity::live_same_sheet_named_neighbor_endpoint_has_owner(
        &graph,
        &graph.live_subgraphs[0],
        PointKey(10, 0),
        false,
    ));
}

#[test]
fn reduced_project_graph_name_caches_assign_net_codes_to_ranked_primary_when_chosen_missing() {
    let mut subgraphs = vec![test_net_subgraph(
        1,
        test_net_connection("/STALE", "STALE", "/STALE", ""),
        vec![ReducedProjectStrongDriver {
            kind: ReducedProjectDriverKind::Label,
            priority: crate::connectivity::reduced_local_label_driver_priority(),
            connection: test_net_connection("/SIG", "SIG", "/SIG", ""),
            identity: None,
        }],
        "",
    )];
    subgraphs[0].chosen_driver_index = None;

    let (by_name, by_sheet_and_name) =
        crate::connectivity::rebuild_reduced_project_graph_name_caches(&mut subgraphs);

    assert_eq!(subgraphs[0].code, 1);
    assert_eq!(subgraphs[0].name, "/SIG");
    assert_eq!(subgraphs[0].driver_connection.name, "/SIG");
    assert_eq!(subgraphs[0].driver_connection.net_code, 1);
    assert_eq!(subgraphs[0].resolved_connection.net_code, 1);
    assert_eq!(subgraphs[0].drivers[0].connection.name, "/SIG");
    assert_eq!(subgraphs[0].drivers[0].connection.net_code, 1);
    assert_eq!(by_name.get("/SIG"), Some(&vec![0]));
    assert_eq!(
        by_sheet_and_name.get("").and_then(|by_name| by_name.get("/SIG")),
        Some(&vec![0])
    );
    assert!(!by_name.contains_key("/STALE"));
}

#[test]
fn point_query_prefers_live_subgraph_points_over_stale_identity_map() {
    let graph = vec![
        test_net_subgraph(
            1,
            test_net_connection("/LIVE", "LIVE", "/LIVE", ""),
            Vec::new(),
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/STALE", "STALE", "/STALE", ""),
            Vec::new(),
            "",
        ),
    ];
    let mut graph = test_graph_with_live_subgraphs(graph);
    let sheet_path = crate::loader::LoadedSheetPath {
        instance_path: String::new(),
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        symbol_path: String::new(),
        sheet_uuid: Some("root-sheet".to_string()),
        sheet_name: None,
        page: None,
        sheet_number: 1,
        sheet_count: 1,
    };
    graph
        .point_subgraph_identities
        .entry(String::new())
        .or_default()
        .insert(PointKey(0, 0), 1);
    graph.live_subgraphs[0]
        .borrow_mut()
        .points
        .push(PointKey(0, 0));

    let subgraph =
        test_projected_subgraph_at(&graph, &sheet_path, [0.0, 0.0]).expect("live point owner");

    assert_eq!(subgraph.subgraph_code, 1);
}

#[test]
fn point_query_projects_live_owner_over_stale_reduced_subgraph_payload() {
    let graph = vec![test_net_subgraph(
        1,
        test_net_connection("/REDUCED", "REDUCED", "/REDUCED", ""),
        Vec::new(),
        "",
    )];
    let graph = test_graph_with_live_subgraphs(graph);
    let sheet_path = crate::loader::LoadedSheetPath {
        instance_path: String::new(),
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        symbol_path: String::new(),
        sheet_uuid: Some("root-sheet".to_string()),
        sheet_name: None,
        page: None,
        sheet_number: 1,
        sheet_count: 1,
    };
    graph.live_subgraphs[0]
        .borrow_mut()
        .points
        .push(PointKey(0, 0));
    clone_reduced_connection_into_live_connection_owner(
        &mut graph.live_subgraphs[0]
            .borrow()
            .driver_connection
            .borrow_mut(),
        &test_net_connection("/LIVE", "LIVE", "/LIVE", ""),
    );

    let subgraph = test_projected_subgraph_at(&graph, &sheet_path, [0.0, 0.0])
        .expect("live projected point owner");

    assert_eq!(subgraph.name, "/LIVE");
    assert_eq!(subgraph.driver_connection.name, "/LIVE");
}

#[test]
fn point_query_skips_approximate_reduced_rescan_when_live_graph_exists() {
    let mut graph = test_graph_with_live_subgraphs(vec![test_net_subgraph(
        1,
        test_net_connection("/STALE", "STALE", "/STALE", ""),
        Vec::new(),
        "",
    )]);
    let sheet_path = crate::loader::LoadedSheetPath {
        instance_path: String::new(),
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        symbol_path: String::new(),
        sheet_uuid: Some("root-sheet".to_string()),
        sheet_name: None,
        page: None,
        sheet_number: 1,
        sheet_count: 1,
    };
    graph
        .point_subgraph_identities
        .entry(String::new())
        .or_default()
        .insert(PointKey((1e-10f64).to_bits(), 0), 0);

    assert!(test_projected_subgraph_at(&graph, &sheet_path, [0.0, 0.0]).is_none());
}

#[test]
fn same_name_collection_prefers_live_subgraph_name_cache_over_stale_reduced_index() {
    let graph = vec![
        test_net_subgraph(
            1,
            test_net_connection("/OLD", "OLD", "/OLD", ""),
            Vec::new(),
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/STALE", "STALE", "/STALE", ""),
            Vec::new(),
            "",
        ),
    ];
    let mut graph = test_graph_with_live_subgraphs(graph);

    clone_reduced_connection_into_live_connection_owner(
        &mut graph.live_subgraphs[0]
            .borrow()
            .driver_connection
            .borrow_mut(),
        &test_net_connection("/LIVE", "LIVE", "/LIVE", ""),
    );
    graph.live_subgraphs[0].borrow_mut().chosen_driver = None;
    graph.subgraphs_by_name = BTreeMap::from([
        ("/OLD".to_string(), vec![0]),
        ("/LIVE".to_string(), vec![1]),
    ]);

    let subgraphs = test_collect_projected_subgraphs_by_name(&graph, "/LIVE");

    assert_eq!(subgraphs.len(), 1);
    assert_eq!(subgraphs[0].subgraph_code, 1);
    assert_eq!(subgraphs[0].name, "/LIVE");
}

#[test]
fn first_same_name_lookup_prefers_live_subgraph_name_cache_over_stale_reduced_index() {
    let graph = vec![
        test_net_subgraph(
            1,
            test_net_connection("/OLD", "OLD", "/OLD", ""),
            Vec::new(),
            "",
        ),
        test_net_subgraph(
            2,
            test_net_connection("/STALE", "STALE", "/STALE", ""),
            Vec::new(),
            "",
        ),
    ];
    let mut graph = test_graph_with_live_subgraphs(graph);

    clone_reduced_connection_into_live_connection_owner(
        &mut graph.live_subgraphs[0]
            .borrow()
            .driver_connection
            .borrow_mut(),
        &test_net_connection("/LIVE", "LIVE", "/LIVE", ""),
    );
    graph.live_subgraphs[0].borrow_mut().chosen_driver = None;
    graph.subgraphs_by_name = BTreeMap::from([
        ("/OLD".to_string(), vec![0]),
        ("/LIVE".to_string(), vec![1]),
    ]);

    let subgraph =
        test_find_first_projected_subgraph_by_name(&graph, "/LIVE").expect("live name");

    assert_eq!(subgraph.subgraph_code, 1);
    assert_eq!(subgraph.name, "/LIVE");
}

#[test]
fn live_label_and_point_queries_read_live_subgraph_owner() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_live_label_point_owner_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));

    fs::write(
        &path,
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (global_label "SIG" (shape input) (at 0 0 0) (effects (font (size 1 1)))))"#,
    )
    .expect("write schematic");

    let loaded = load_schematic_tree(&path).expect("load tree");
    let sheet_path = loaded
        .sheet_paths
        .iter()
        .find(|sheet_path| sheet_path.instance_path.is_empty())
        .cloned()
        .expect("root sheet path");
    let project = SchematicProject::from_load_result(loaded);
    let schematic = project
        .schematic(&sheet_path.schematic_path)
        .expect("root schematic");
    let label = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Label(label) => Some(label),
            _ => None,
        })
        .expect("label");
    let graph = project.reduced_project_net_graph(false);
    clone_reduced_connection_into_live_connection_owner(
        &mut graph.live_subgraphs[0]
            .borrow()
            .driver_connection
            .borrow_mut(),
        &test_net_connection("/LIVE", "LIVE", "/LIVE", ""),
    );

    assert_eq!(
        crate::connectivity::resolve_reduced_project_net_for_label(&graph, &sheet_path, label)
            .expect("label net")
            .name,
        "/LIVE"
    );
    assert_eq!(
        crate::connectivity::resolve_reduced_project_driver_name_for_label(&graph, &sheet_path, label)
            .expect("label driver"),
        "LIVE"
    );
    assert_eq!(
        crate::connectivity::resolve_reduced_project_net_at(&graph, &sheet_path, [0.0, 0.0])
            .expect("point net")
            .name,
        "/LIVE"
    );
    assert_eq!(
        crate::connectivity::resolve_reduced_project_driver_name_at(&graph, &sheet_path, [0.0, 0.0])
            .expect("point driver"),
        "LIVE"
    );

    let _ = fs::remove_file(path);
}

#[test]
fn reduced_project_driver_name_by_location_distinguishes_stacked_pin_numbers() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_stacked_pin_location_driver_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));

    fs::write(
        &path,
        r##"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
(symbol "device:Stacked"
  (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
  (property "Value" "Stacked" (id 1) (at 0 0 0) (effects (font (size 1 1))))
  (symbol "Stacked_0_1"
    (pin passive line (at 0 0 180) (length 2.54)
      (name "SHARED" (effects (font (size 1 1))))
      (number "0" (effects (font (size 1 1))))))
  (symbol "Stacked_1_1"
    (pin input line (at 0 0 180) (length 2.54)
      (name "PWR" (effects (font (size 1 1))))
      (number "1" (effects (font (size 1 1)))))
    (pin input line (at 0 0 180) (length 2.54)
      (name "PWR" (effects (font (size 1 1))))
      (number "2" (effects (font (size 1 1))))))))
  (symbol
(lib_id "device:Stacked")
(uuid "73050000-0000-0000-0000-000000000302")
(at 0 0 0)
(unit 1)
(property "Reference" "U1" (at 0 0 0) (effects (font (size 1 1))))
(property "Value" "Stacked" (at 0 0 0) (effects (font (size 1 1))))))"##,
    )
    .expect("write schematic");

    let loaded = load_schematic_tree(&path).expect("load tree");
    let sheet_path = loaded
        .sheet_paths
        .iter()
        .find(|sheet_path| sheet_path.instance_path.is_empty())
        .cloned()
        .expect("root sheet path");
    let schematic = loaded
        .schematics
        .iter()
        .find(|schematic| schematic.path == sheet_path.schematic_path)
        .expect("root schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");
    let graph = crate::connectivity::ReducedProjectNetGraph {
        dangling_directive_label_links: Vec::new(),
        junction_endpoints: BTreeMap::new(),
        nc_pin_connected_points: BTreeMap::new(),
        named_label_entries: Vec::new(),
        live_wire_items_by_path: BTreeMap::new(),
        live_bus_items_by_path: BTreeMap::new(),
        label_name_caches: ReducedProjectLabelNameCaches::default(),
        live_point_subgraph_identities: BTreeMap::new(),
        live_sheet_pin_subgraph_identities: BTreeMap::new(),
        live_item_subgraph_identities: BTreeMap::new(),
        live_handle_positions: BTreeMap::new(),
        live_label_subgraph_identities: BTreeMap::new(),
        live_no_connect_subgraph_identities: BTreeMap::new(),
        live_symbol_pin_identities: crate::connectivity::LiveSymbolPinIdentities::default(),
        live_bus_entry_identities: crate::connectivity::LiveBusEntryIdentities::default(),
        live_bus_connection_owners_by_ptr: BTreeMap::new(),
        live_base_pin_points: std::collections::BTreeMap::new(),
        live_hierarchy_parents: crate::connectivity::LiveHierarchyParentMap::default(),
        reduced_hier_child_index_map: std::collections::BTreeMap::new(),
        reduced_base_pin_points: std::collections::BTreeMap::new(),
        live_subgraphs_by_name: std::collections::BTreeMap::new(),
        live_subgraphs_by_sheet_and_name: std::collections::BTreeMap::new(),
        live_run_erc_handles: Vec::new(),
        live_creation_ranks: std::collections::BTreeMap::new(),
        live_handles_by_instance: std::collections::BTreeMap::new(),
        live_subgraphs: Vec::new(),
        subgraphs: vec![crate::connectivity::ReducedProjectSubgraphEntry {
            subgraph_code: 1,
            code: 1,
            name: "PWR".to_string(),
            resolved_connection: crate::connectivity::ReducedProjectConnection {
                net_code: 0,
                connection_type: crate::connectivity::ReducedProjectConnectionType::Net,
                name: "PWR".to_string(),
                local_name: "PWR".to_string(),
                full_local_name: "PWR".to_string(),
                sheet_instance_path: sheet_path.instance_path.clone(),
                members: Vec::new(),
            },
            driver_connection: crate::connectivity::ReducedProjectConnection {
                net_code: 0,
                connection_type: crate::connectivity::ReducedProjectConnectionType::Net,
                name: "PWR".to_string(),
                local_name: "PWR".to_string(),
                full_local_name: "PWR".to_string(),
                sheet_instance_path: sheet_path.instance_path.clone(),
                members: Vec::new(),
            },
            chosen_driver_index: None,
            drivers: Vec::new(),
            class: String::new(),
            netclasses: Default::default(),
            source_items: BTreeMap::new(),
            has_no_connect: false,
            sheet_instance_path: sheet_path.instance_path.clone(),
            anchor: PointKey(0, 0),
            points: Vec::new(),
            nodes: Vec::new(),
            base_pins: vec![
                crate::connectivity::ReducedProjectBasePin {
                    schematic_path: sheet_path.schematic_path.clone(),
                    key: crate::connectivity::ReducedNetBasePinKey {
                        sheet_instance_path: sheet_path.instance_path.clone(),
                        symbol_uuid: symbol.uuid.clone(),
                        at: crate::connectivity::point_key([0.0, 0.0]),
                        name: Some("PWR".to_string()),
                        number: Some("1".to_string()),
                    },
                    reference: None,
                    number: Some("1".to_string()),
                    electrical_type: None,
                    visible: true,
                    is_power_symbol: true,
                    connection: crate::connectivity::ReducedProjectConnection {
                        net_code: 0,
                        connection_type: crate::connectivity::ReducedProjectConnectionType::Net,
                        name: "VCC".to_string(),
                        local_name: "VCC".to_string(),
                        full_local_name: "VCC".to_string(),
                        sheet_instance_path: sheet_path.instance_path.clone(),
                        members: Vec::new(),
                    },
                    driver_connection: crate::connectivity::ReducedProjectConnection {
                        net_code: 0,
                        connection_type: crate::connectivity::ReducedProjectConnectionType::Net,
                        name: "VCC".to_string(),
                        local_name: "VCC".to_string(),
                        full_local_name: "VCC".to_string(),
                        sheet_instance_path: sheet_path.instance_path.clone(),
                        members: Vec::new(),
                    },
                    preserve_local_name_on_refresh: true,
                },
                crate::connectivity::ReducedProjectBasePin {
                    schematic_path: sheet_path.schematic_path.clone(),
                    key: crate::connectivity::ReducedNetBasePinKey {
                        sheet_instance_path: sheet_path.instance_path.clone(),
                        symbol_uuid: symbol.uuid.clone(),
                        at: crate::connectivity::point_key([0.0, 0.0]),
                        name: Some("PWR".to_string()),
                        number: Some("2".to_string()),
                    },
                    reference: None,
                    number: Some("2".to_string()),
                    electrical_type: None,
                    visible: true,
                    is_power_symbol: true,
                    connection: crate::connectivity::ReducedProjectConnection {
                        net_code: 0,
                        connection_type: crate::connectivity::ReducedProjectConnectionType::Net,
                        name: "GND".to_string(),
                        local_name: "GND".to_string(),
                        full_local_name: "GND".to_string(),
                        sheet_instance_path: sheet_path.instance_path.clone(),
                        members: Vec::new(),
                    },
                    driver_connection: crate::connectivity::ReducedProjectConnection {
                        net_code: 0,
                        connection_type: crate::connectivity::ReducedProjectConnectionType::Net,
                        name: "GND".to_string(),
                        local_name: "GND".to_string(),
                        full_local_name: "GND".to_string(),
                        sheet_instance_path: sheet_path.instance_path.clone(),
                        members: Vec::new(),
                    },
                    preserve_local_name_on_refresh: true,
                },
            ],
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: Vec::new(),
            bus_members: Vec::new(),
            bus_items: Vec::new(),
            wire_items: Vec::new(),
            bus_neighbor_links: Vec::new(),
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
        }],
        subgraphs_by_name: BTreeMap::new(),
        subgraphs_by_sheet_and_name: BTreeMap::new(),
        symbol_pins_by_symbol: BTreeMap::new(),
        projected_symbol_pin_inventories: Vec::new(),
        pin_subgraph_identities: BTreeMap::new(),
        pin_subgraph_identities_by_location: BTreeMap::from([(
            sheet_path.instance_path.clone(),
            BTreeMap::from([(
                symbol.uuid.clone(),
                BTreeMap::from([(
                    crate::connectivity::point_key([0.0, 0.0]),
                    BTreeMap::from([
                        (Some("1".to_string()), 0),
                        (Some("2".to_string()), 0),
                    ]),
                )]),
            )]),
        )]),
        point_subgraph_identities: BTreeMap::new(),
        label_subgraph_identities: BTreeMap::new(),
        no_connect_subgraph_identities: BTreeMap::new(),
        sheet_pin_subgraph_identities: BTreeMap::new(),
        connected_items: ConnectedItemsCache::default(),
    };

    assert_eq!(
        crate::connectivity::resolve_reduced_project_driver_name_for_symbol_pin(
            &graph,
            &sheet_path,
            symbol,
            [0.0, 0.0],
            None,
            Some("1"),
        )
        .as_deref(),
        Some("VCC")
    );
    assert_eq!(
        crate::connectivity::resolve_reduced_project_driver_name_for_symbol_pin(
            &graph,
            &sheet_path,
            symbol,
            [0.0, 0.0],
            None,
            Some("2"),
        )
        .as_deref(),
        Some("GND")
    );

    let _ = fs::remove_file(path);
}

#[test]
fn reduced_symbol_pin_default_net_name_uses_effective_stacked_pad_number() {
    let mut symbol = crate::model::Symbol::new();
    symbol.uuid = Some("73050000-0000-0000-0000-000000000777".to_string());
    symbol.set_field_text(
        crate::model::PropertyKind::SymbolReference,
        "U1".to_string(),
    );

    let pin = crate::connectivity::ProjectedSymbolPin {
        pin_index: 0,
        at: [0.0, 0.0],
        base_name: Some("A".to_string()),
        name: Some("A".to_string()),
        number: Some("[2-3]".to_string()),
        electrical_type: Some("input".to_string()),
        visible: true,
    };
    let unit_pins = vec![
        pin.clone(),
        crate::connectivity::ProjectedSymbolPin {
            pin_index: 1,
            at: [10.0, 0.0],
            base_name: Some("A".to_string()),
            name: Some("A".to_string()),
            number: Some("[4-5]".to_string()),
            electrical_type: Some("input".to_string()),
            visible: true,
        },
    ];

    let name = crate::connectivity::reduced_symbol_pin_default_net_name(
        &symbol, &pin, &unit_pins, false, None, None,
    )
    .expect("default net name");

    assert_eq!(name, "Net-(U1-A-Pad2)");
}

#[test]
fn alternate_pin_default_net_name_uses_lib_base_name() {
    // upstream: SCH_PIN::GetDefaultNetName branches on the lib pin's
    //   shown (base) name; a selected alternate whose base name
    //   equals the number takes the Pad branch
    //   (issue22286: Net-(J1-Pad3) for pin 3 alternate "3.out")
    let mut symbol = crate::model::Symbol::new();
    symbol.uuid = Some("73050000-0000-0000-0000-000000000779".to_string());
    symbol.set_field_text(
        crate::model::PropertyKind::SymbolReference,
        "J1".to_string(),
    );
    let pin = crate::connectivity::ProjectedSymbolPin {
        pin_index: 0,
        at: [0.0, 0.0],
        base_name: Some("3".to_string()),
        name: Some("3.out".to_string()),
        number: Some("3".to_string()),
        electrical_type: Some("output".to_string()),
        visible: true,
    };
    let unit_pins = vec![pin.clone()];
    let name = crate::connectivity::reduced_symbol_pin_default_net_name(
        &symbol, &pin, &unit_pins, false, None, None,
    )
    .expect("default net name");
    assert_eq!(name, "Net-(J1-Pad3)");

    // named base pin with a selected alternate: token is the base
    // name, and force-no-connect still appends the pad suffix once
    let named_pin = crate::connectivity::ProjectedSymbolPin {
        pin_index: 1,
        at: [10.0, 0.0],
        base_name: Some("SIG".to_string()),
        name: Some("SIG_ALT".to_string()),
        number: Some("4".to_string()),
        electrical_type: Some("input".to_string()),
        visible: true,
    };
    let unit_pins = vec![named_pin.clone()];
    let name = crate::connectivity::reduced_symbol_pin_default_net_name(
        &symbol, &named_pin, &unit_pins, false, None, None,
    )
    .expect("default net name");
    assert_eq!(name, "Net-(J1-SIG)");
}

#[test]
fn hidden_legacy_power_pin_default_uses_base_name_not_selected_alternate() {
    let mut symbol = crate::model::Symbol::new();
    symbol.lib_symbol = Some(crate::model::LibSymbol::new("Device:R".to_string()));
    let pin = crate::connectivity::ProjectedSymbolPin {
        pin_index: 0,
        at: [0.0, 0.0],
        base_name: Some("BASE_PWR".to_string()),
        name: Some("ALT_PWR".to_string()),
        number: Some("1".to_string()),
        electrical_type: Some("power_in".to_string()),
        visible: false,
    };
    let unit_pins = [pin.clone()];
    let schematics = [];
    let sheet_paths = [];
    let inputs = crate::connectivity::ReducedProjectGraphInputs {
        schematics: &schematics,
        sheet_paths: &sheet_paths,
        project: None,
        current_variant: None,
    };
    let sheet_path = crate::loader::LoadedSheetPath {
        schematic_path: std::path::PathBuf::from("legacy_power.kicad_sch"),
        instance_path: "/root".to_string(),
        symbol_path: "/root".to_string(),
        sheet_uuid: None,
        sheet_name: None,
        page: Some("1".to_string()),
        sheet_number: 1,
        sheet_count: 1,
    };

    assert_eq!(
        crate::connectivity::projected_pin_default_net_name(&inputs, &sheet_path, &symbol, &pin, &unit_pins, false)
            .as_deref(),
        Some("BASE_PWR")
    );
}

// upstream: SCH_SYMBOL::UpdatePins() altPinMap (last non-empty alternate
//   per number in m_pins order wins; a trailing duplicate with no
//   alternate does not clear it) and its body-style gate (skipped when
//   either side is unspecified/0)
#[test]
fn update_pins_alt_map_keeps_last_nonempty_alternate_and_body_style_gate() {
    let make_symbol = |placed_alternates: Vec<Option<&str>>| {
        let mut symbol = crate::model::Symbol::new();
        let mut lib_symbol = crate::model::LibSymbol::new("Test:Part".to_string());
        let mut pin = crate::model::LibDrawItem::new("pin", 1, 1);
        pin.number = Some("1".to_string());
        pin.name = Some("BASE".to_string());
        pin.electrical_type = Some("input".to_string());
        pin.at = Some([0.0, 0.0]);
        pin.alternates.insert(
            "ALT1".to_string(),
            crate::model::LibPinAlternate {
                name: "ALT1".to_string(),
                electrical_type: "no_connect".to_string(),
                graphic_shape: "line".to_string(),
            },
        );
        pin.alternates.insert(
            "ALT2".to_string(),
            crate::model::LibPinAlternate {
                name: "ALT2".to_string(),
                electrical_type: "output".to_string(),
                graphic_shape: "line".to_string(),
            },
        );
        lib_symbol.units[0].draw_items.push(pin);
        symbol.lib_symbol = Some(lib_symbol);
        symbol.pins = placed_alternates
            .into_iter()
            .map(|alternate| {
                let mut placed = crate::model::SymbolPin::new("1".to_string());
                placed.alternate = alternate.map(str::to_string);
                placed
            })
            .collect();
        symbol
    };

    // Trailing duplicate without an alternate must not clear ALT1.
    let symbol = make_symbol(vec![Some("ALT1"), None]);
    let pins = crate::connectivity::projected_symbol_pin_info_all_units(&symbol);
    let pin = pins
        .iter()
        .find(|pin| pin.number.as_deref() == Some("1"))
        .expect("projected pin 1");
    assert_eq!(pin.name.as_deref(), Some("ALT1"));
    assert_eq!(pin.electrical_type.as_deref(), Some("no_connect"));

    // Alternate order swaps the winner, matching m_pins iteration order.
    let symbol = make_symbol(vec![Some("ALT2"), Some("ALT1")]);
    let pins = crate::connectivity::projected_symbol_pin_info_all_units(&symbol);
    let pin = pins
        .iter()
        .find(|pin| pin.number.as_deref() == Some("1"))
        .expect("projected pin 1");
    assert_eq!(pin.name.as_deref(), Some("ALT1"));

    // Unspecified placed body style (0) disables the body-style gate:
    // a body-style-2 library unit still binds.
    let mut symbol = make_symbol(vec![Some("ALT1")]);
    symbol.body_style = None;
    let lib_symbol = symbol.lib_symbol.as_mut().expect("library symbol");
    let mut demorgan_pin = crate::model::LibDrawItem::new("pin", 1, 2);
    demorgan_pin.number = Some("2".to_string());
    demorgan_pin.name = Some("DEMORGAN".to_string());
    demorgan_pin.electrical_type = Some("input".to_string());
    demorgan_pin.at = Some([5.0, 0.0]);
    lib_symbol.units.push(crate::model::LibSymbolUnit {
        name: "Part_1_2".to_string(),
        unit_number: 1,
        body_style: 2,
        unit_name: None,
        draw_item_kinds: Vec::new(),
        draw_items: vec![demorgan_pin],
    });
    let pins = crate::connectivity::projected_symbol_pin_info_all_units(&symbol);
    assert!(
        pins.iter()
            .any(|pin| pin.number.as_deref() == Some("2")),
        "body-style-2 pin must bind when placed body style is unspecified: {pins:?}"
    );
}

#[test]
fn merge_subgraph_for_symbol_pin_uses_stacked_pin_number_identity() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_stacked_pin_component_identity_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));

    fs::write(
        &path,
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
(symbol "Device:Stacked"
  (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
  (property "Value" "Stacked" (id 1) (at 0 0 0) (effects (font (size 1 1))))
  (symbol "Stacked_1_1"
    (pin passive line (at 0 0 180) (length 2.54)
      (name "A" (effects (font (size 1 1))))
      (number "1" (effects (font (size 1 1)))))
    (pin passive line (at 0 0 180) (length 2.54)
      (name "B" (effects (font (size 1 1))))
      (number "2" (effects (font (size 1 1))))))))
  (symbol
(lib_id "Device:Stacked")
(uuid "73050000-0000-0000-0000-000000000604")
(at 0 0 0)
(unit 1)
(property "Reference" "U1" (at 0 0 0) (effects (font (size 1 1))))
(property "Value" "Stacked" (at 0 0 0) (effects (font (size 1 1)))))
  (wire (pts (xy 0 0) (xy -10 0)))
  (global_label "NET" (shape input) (at -10 0 0) (effects (font (size 1 1)))))"#,
    )
    .expect("write schematic");

    let schematic = crate::parser::parse_schematic_file(&path).expect("parse schematic");
    let symbol = schematic
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        })
        .expect("symbol");

    assert!(
        crate::connectivity::merge_subgraph_for_symbol_pin(&schematic, symbol, [0.0, 0.0], Some("2"), None)
            .is_some()
    );
    assert!(
        crate::connectivity::merge_subgraph_for_symbol_pin(&schematic, symbol, [0.0, 0.0], Some("3"), None)
            .is_none()
    );

    let _ = fs::remove_file(&path);
}

#[test]
fn collect_connection_components_links_duplicate_jumper_pin_numbers() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_duplicate_jumper_pin_numbers_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));

    fs::write(
        &path,
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
(symbol "Device:JumperDup"
  (duplicate_pin_numbers_are_jumpers yes)
  (property "Reference" "JP" (id 0) (at 0 0 0) (effects (font (size 1 1))))
  (property "Value" "JumperDup" (id 1) (at 0 0 0) (effects (font (size 1 1))))
  (symbol "JumperDup_1_1"
    (pin passive line (at 0 0 180) (length 2.54)
      (name "A" (effects (font (size 1 1))))
      (number "1" (effects (font (size 1 1)))))
    (pin passive line (at 10 0 0) (length 2.54)
      (name "B" (effects (font (size 1 1))))
      (number "1" (effects (font (size 1 1))))))))
  (symbol
(lib_id "Device:JumperDup")
(uuid "73050000-0000-0000-0000-000000000601")
(at 0 0 0)
(unit 1)
(property "Reference" "JP1" (at 0 0 0) (effects (font (size 1 1))))
(property "Value" "JumperDup" (at 0 0 0) (effects (font (size 1 1)))))
  (wire (pts (xy 0 0) (xy -10 0)))
  (global_label "NET_A" (shape input) (at -10 0 0) (effects (font (size 1 1))))
  (wire (pts (xy 10 0) (xy 20 0)))
  (global_label "NET_B" (shape input) (at 20 0 0) (effects (font (size 1 1)))))"#,
    )
    .expect("write schematic");

    let schematic = crate::parser::parse_schematic_file(&path).expect("parse schematic");
    let components = crate::connectivity::collect_connection_components(&schematic);

    assert_eq!(components.len(), 1);
    assert_eq!(
        components[0]
            .members
            .iter()
            .filter(|member| member.kind == crate::connectivity::ConnectionMemberKind::SymbolPin)
            .count(),
        2
    );
    assert!(
        components[0]
            .members
            .iter()
            .any(|member| member.kind == crate::connectivity::ConnectionMemberKind::Label
                && crate::loader::points_equal(member.at, [-10.0, 0.0]))
    );
    assert!(
        components[0]
            .members
            .iter()
            .any(|member| member.kind == crate::connectivity::ConnectionMemberKind::Label
                && crate::loader::points_equal(member.at, [20.0, 0.0]))
    );

    let _ = fs::remove_file(&path);
}

#[test]
fn collect_connection_points_keeps_stacked_symbol_pins_distinct() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_stacked_symbol_pins_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));

    fs::write(
        &path,
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (lib_symbols
(symbol "Device:Stacked"
  (property "Reference" "U" (id 0) (at 0 0 0) (effects (font (size 1 1))))
  (property "Value" "Stacked" (id 1) (at 0 0 0) (effects (font (size 1 1))))
  (jumper_pin_groups (1 2))
  (symbol "Stacked_0_1"
    (pin passive line (at 0 0 180) (length 2.54)
      (name "SHARED" (effects (font (size 1 1))))
      (number "0" (effects (font (size 1 1))))))
  (symbol "Stacked_1_1"
    (pin passive line (at 0 0 180) (length 2.54)
      (name "A" (effects (font (size 1 1))))
      (number "1" (effects (font (size 1 1)))))
    (pin passive line (at 10 0 180) (length 2.54)
      (name "B" (effects (font (size 1 1))))
      (number "2" (effects (font (size 1 1)))))
    (pin passive line (at 0 0 180) (length 2.54)
      (name "C" (effects (font (size 1 1))))
      (number "3" (effects (font (size 1 1)))))
    (pin no_connect line (at 20 0 180) (length 2.54)
      (name "NC" (effects (font (size 1 1))))
      (number "4" (effects (font (size 1 1))))))
  (symbol "Stacked_2_1"
    (pin passive line (at 30 0 180) (length 2.54)
      (name "UNIT2" (effects (font (size 1 1))))
      (number "5" (effects (font (size 1 1))))))))
  (symbol
(lib_id "Device:Stacked")
(uuid "73050000-0000-0000-0000-000000000603")
(at 0 0 0)
(unit 1)
(property "Reference" "U1" (at 0 0 0) (effects (font (size 1 1))))
(property "Value" "Stacked" (at 0 0 0) (effects (font (size 1 1)))))
  (wire (pts (xy 0 0) (xy -10 0)))
  (wire (pts (xy 20 0) (xy 30 0)))
  (global_label "NET" (shape input) (at -10 0 0) (effects (font (size 1 1)))))"#,
    )
    .expect("write schematic");

    let schematic = crate::parser::parse_schematic_file(&path).expect("parse schematic");
    let points = crate::connectivity::collect_connection_points_for_sheet(&schematic, None);
    let point = points
        .get(&crate::connectivity::point_key([0.0, 0.0]))
        .expect("stacked pin point");

    assert_eq!(
        point
            .members
            .iter()
            .filter(|member| member.kind == crate::connectivity::ConnectionMemberKind::SymbolPin)
            .count(),
        3
    );
    assert!(point.members.iter().any(|member| {
        member.kind == crate::connectivity::ConnectionMemberKind::SymbolPin
            && member.pin_number.as_deref() == Some("0")
    }));
    assert!(point.members.iter().any(|member| {
        member.kind == crate::connectivity::ConnectionMemberKind::SymbolPin
            && member.pin_number.as_deref() == Some("1")
    }));
    assert!(point.members.iter().any(|member| {
        member.kind == crate::connectivity::ConnectionMemberKind::SymbolPin
            && member.pin_number.as_deref() == Some("3")
    }));
    assert_eq!(
        point
            .members
            .iter()
            .filter_map(|member| match member.source_item {
                crate::connectivity::ConnectionItemIdentity::SymbolPin {
                    screen_item_index,
                    pin_index,
                } => Some((screen_item_index, pin_index)),
                _ => None,
            })
            .collect::<Vec<_>>(),
        // The symbol-wide library pin sequence includes pin 2 at another point.
        vec![(0, 0), (0, 1), (0, 3)]
    );

    let sheet_path = crate::loader::LoadedSheetPath {
        schematic_path: path.clone(),
        instance_path: "/root".to_string(),
        symbol_path: "/root".to_string(),
        sheet_uuid: None,
        sheet_name: None,
        page: Some("1".to_string()),
        sheet_number: 1,
        sheet_count: 1,
    };
    let schematics = std::slice::from_ref(&schematic);
    let sheet_paths = std::slice::from_ref(&sheet_path);
    let graph_inputs = crate::connectivity::ReducedProjectGraphInputs {
        schematics,
        sheet_paths,
        project: None,
        current_variant: None,
    };
    let projected = match &schematic.screen.items[0] {
        SchItem::Symbol(symbol) => {
            crate::connectivity::projected_symbol_pin_info_for_sheet(symbol, &sheet_path)
        }
        _ => panic!("expected placed symbol"),
    };
    assert_eq!(
        projected
            .iter()
            .map(|pin| pin.number.as_deref())
            .collect::<Vec<_>>(),
        vec![Some("0"), Some("1"), Some("2"), Some("3"), Some("4")]
    );
    let mut occurrence_symbol = match &schematic.screen.items[0] {
        SchItem::Symbol(symbol) => symbol.clone(),
        _ => panic!("expected placed symbol"),
    };
    let mut pin_order_symbol = occurrence_symbol.clone();
    pin_order_symbol.pins = vec![
        crate::model::SymbolPin::new("3".to_string()),
        crate::model::SymbolPin::new("1".to_string()),
    ];
    assert_eq!(
        crate::connectivity::projected_symbol_pin_info_for_unit(&pin_order_symbol, 1)
            .iter()
            .map(|pin| pin.number.as_deref())
            .collect::<Vec<_>>(),
        vec![Some("3"), Some("1"), Some("0"), Some("2"), Some("4")]
    );
    let mut reused_child_symbol = occurrence_symbol.clone();
    reused_child_symbol
        .pins
        .push(crate::model::SymbolPin::new("missing".to_string()));
    assert_eq!(
        crate::connectivity::projected_symbol_pin_info_for_unit(&reused_child_symbol, 1)
            .iter()
            .map(|pin| pin.number.as_deref())
            .collect::<Vec<_>>(),
        vec![Some("0"), Some("1"), Some("2"), Some("3"), Some("4")]
    );
    occurrence_symbol.instances = vec![
        crate::model::SymbolLocalInstance {
            project: "test".to_string(),
            path: "/root/left".to_string(),
            reference: Some("U1".to_string()),
            unit: Some(1),
            value: Some("Stacked".to_string()),
            footprint: None,
            variants: BTreeMap::new(),
        },
        crate::model::SymbolLocalInstance {
            project: "test".to_string(),
            path: "/root/right".to_string(),
            reference: Some("U1".to_string()),
            unit: Some(2),
            value: Some("Stacked".to_string()),
            footprint: None,
            variants: BTreeMap::new(),
        },
    ];
    let mut left_occurrence = sheet_path.clone();
    left_occurrence.instance_path = "/root/left".to_string();
    let mut right_occurrence = sheet_path.clone();
    right_occurrence.instance_path = "/root/right".to_string();
    let left_numbers =
        crate::connectivity::projected_symbol_pin_info_for_sheet(&occurrence_symbol, &left_occurrence)
            .into_iter()
            .filter_map(|pin| pin.number)
            .collect::<Vec<_>>();
    let right_numbers =
        crate::connectivity::projected_symbol_pin_info_for_sheet(&occurrence_symbol, &right_occurrence)
            .into_iter()
            .filter_map(|pin| pin.number)
            .collect::<Vec<_>>();
    assert!(left_numbers.contains(&"1".to_string()));
    assert!(!left_numbers.contains(&"5".to_string()));
    assert!(right_numbers.contains(&"5".to_string()));
    assert!(!right_numbers.contains(&"1".to_string()));

    // `updateSymbolConnectivity()` builds duplicate-number groups from GetPins(sheet),
    // but explicit JumperPinGroups() resolve each number through GetPin(number), which scans
    // the full placed-symbol pin vector without selected-unit filtering.
    let mut cross_unit_symbol = occurrence_symbol.clone();
    let cross_unit_lib_symbol = cross_unit_symbol
        .lib_symbol
        .as_mut()
        .expect("library symbol");
    cross_unit_lib_symbol.jumper_pin_groups = vec![
        ["1".to_string(), "5".to_string()].into_iter().collect(),
        ["1".to_string(), "404".to_string()].into_iter().collect(),
        ["998".to_string(), "999".to_string()].into_iter().collect(),
    ];
    let mut cross_unit_schematic = schematic.clone();
    cross_unit_schematic.screen.items[0] = SchItem::Symbol(cross_unit_symbol);
    let cross_unit_index =
        crate::screen_rtree::ScreenItemIndex::new(&cross_unit_schematic.screen);
    let cross_unit_cache = crate::connectivity::update_item_connectivity(
        &graph_inputs,
        &cross_unit_schematic,
        &right_occurrence,
        &cross_unit_index,
        None,
    );
    let inactive_unit_pin = crate::connectivity::ConnectionItemIdentity::SymbolPin {
        screen_item_index: 0,
        pin_index: 1,
    };
    let active_unit_pin = crate::connectivity::ConnectionItemIdentity::SymbolPin {
        screen_item_index: 0,
        pin_index: 5,
    };
    assert!(!cross_unit_cache.item_order.contains(&inactive_unit_pin));
    assert!(cross_unit_cache.by_item[&inactive_unit_pin].contains(&active_unit_pin));
    assert!(cross_unit_cache.by_item[&active_unit_pin].contains(&inactive_unit_pin));

    // Duplicate-number jumpers use only GetPins(sheet), so an equal-number pin from an
    // inactive unit must not be pulled into the active unit's duplicate group.
    let mut active_unit_duplicate_symbol = occurrence_symbol.clone();
    let duplicate_lib_symbol = active_unit_duplicate_symbol
        .lib_symbol
        .as_mut()
        .expect("library symbol");
    duplicate_lib_symbol.duplicate_pin_numbers_are_jumpers = true;
    duplicate_lib_symbol.jumper_pin_groups.clear();
    let unit_two_pin_definition = duplicate_lib_symbol
        .units
        .iter_mut()
        .flat_map(|unit| &mut unit.draw_items)
        .find(|pin| pin.kind == "pin" && pin.number.as_deref() == Some("5"))
        .expect("unit two pin definition");
    unit_two_pin_definition.number = Some("1".to_string());
    let mut active_unit_duplicate_schematic = schematic.clone();
    active_unit_duplicate_schematic.screen.items[0] =
        SchItem::Symbol(active_unit_duplicate_symbol);
    let active_unit_duplicate_index =
        crate::screen_rtree::ScreenItemIndex::new(&active_unit_duplicate_schematic.screen);
    let active_unit_duplicate_cache = crate::connectivity::update_item_connectivity(
        &graph_inputs,
        &active_unit_duplicate_schematic,
        &right_occurrence,
        &active_unit_duplicate_index,
        None,
    );
    assert!(
        !active_unit_duplicate_cache
            .by_item
            .get(&inactive_unit_pin)
            .is_some_and(|connected| connected.contains(&active_unit_pin))
    );
    assert!(
        !active_unit_duplicate_cache
            .by_item
            .get(&active_unit_pin)
            .is_some_and(|connected| connected.contains(&inactive_unit_pin))
    );

    let right_pins =
        crate::connectivity::projected_symbol_pin_info_for_sheet(&occurrence_symbol, &right_occurrence);
    let unit_two_pin = right_pins
        .iter()
        .find(|pin| pin.number.as_deref() == Some("5"))
        .expect("unit two pin");
    assert_eq!(
        crate::connectivity::projected_pin_default_net_name(
            &graph_inputs,
            &right_occurrence,
            &occurrence_symbol,
            unit_two_pin,
            &right_pins,
            false,
        )
        .as_deref(),
        Some("Net-(U1B-UNIT2)")
    );

    let configured_suffix_project = crate::loader::LoadedProjectSettings::from_json(
        std::path::PathBuf::from("configured_suffix.kicad_pro"),
        serde_json::json!({
            "schematic": {
                "subpart_id_separator": 45,
                "subpart_first_id": 49
            }
        }),
    );
    let configured_suffix_inputs = crate::connectivity::ReducedProjectGraphInputs {
        schematics,
        sheet_paths,
        project: Some(&configured_suffix_project),
        current_variant: None,
    };
    assert_eq!(
        crate::connectivity::projected_pin_default_net_name(
            &configured_suffix_inputs,
            &right_occurrence,
            &occurrence_symbol,
            unit_two_pin,
            &right_pins,
            false,
        )
        .as_deref(),
        Some("Net-(U1-2-UNIT2)")
    );

    let mut alternate_symbol = occurrence_symbol.clone();
    alternate_symbol
        .pins
        .push(crate::model::SymbolPin::new("1".to_string()));
    alternate_symbol.pins[0].alternate = Some("NC_ALT".to_string());
    alternate_symbol
        .pins
        .push(crate::model::SymbolPin::new("1".to_string()));
    alternate_symbol.pins[1].alternate = Some("NC_ALT2".to_string());
    let alternate_pin = alternate_symbol
        .lib_symbol
        .as_mut()
        .expect("library symbol")
        .units
        .iter_mut()
        .flat_map(|unit| &mut unit.draw_items)
        .find(|item| item.kind == "pin" && item.number.as_deref() == Some("1"))
        .expect("alternate pin definition");
    alternate_pin.alternates.insert(
        "NC_ALT".to_string(),
        crate::model::LibPinAlternate {
            name: "NC_ALT".to_string(),
            electrical_type: "no_connect".to_string(),
            graphic_shape: "line".to_string(),
        },
    );
    alternate_pin.alternates.insert(
        "NC_ALT2".to_string(),
        crate::model::LibPinAlternate {
            name: "NC_ALT2".to_string(),
            electrical_type: "no_connect".to_string(),
            graphic_shape: "line".to_string(),
        },
    );
    let alternate_pins =
        crate::connectivity::projected_symbol_pin_info_for_sheet(&alternate_symbol, &left_occurrence);
    let alternate_pin = alternate_pins
        .iter()
        .find(|pin| pin.number.as_deref() == Some("1"))
        .expect("selected alternate pin");
    assert_eq!(alternate_pin.electrical_type.as_deref(), Some("no_connect"));
    assert_eq!(alternate_pin.name.as_deref(), Some("NC_ALT2"));
    // upstream: SCH_PIN::GetDefaultNetName branches on the LIB pin's
    //   shown name (base name "A"; lib pins carry no selected
    //   alternate) — verified against kicad-cli on issue22286
    //   (Net-(J1-Pad3)/Pad7 for alternate-selected pins 3/7)
    assert_eq!(
        crate::connectivity::projected_pin_default_net_name(
            &graph_inputs,
            &left_occurrence,
            &alternate_symbol,
            alternate_pin,
            &alternate_pins,
            false,
        )
        .as_deref(),
        Some("unconnected-(U1A-A-Pad1)")
    );

    let screen_index = crate::screen_rtree::ScreenItemIndex::new(&schematic.screen);
    let indexed_items = screen_index.item_order();
    assert_ne!(
        indexed_items.as_slice(),
        (0..schematic.screen.items.len()).collect::<Vec<_>>().as_slice()
    );
    let cache =
        crate::connectivity::update_item_connectivity(&graph_inputs, &schematic, &sheet_path, &screen_index, None);
    let screen_item_ranks = indexed_items
        .iter()
        .copied()
        .enumerate()
        .map(|(rank, screen_item_index)| (screen_item_index, rank))
        .collect::<BTreeMap<_, _>>();
    for pair in cache.item_order.windows(2) {
        let left_item = pair[0].screen_item_index();
        let right_item = pair[1].screen_item_index();
        assert!(screen_item_ranks[&left_item] <= screen_item_ranks[&right_item]);
        if left_item == right_item {
            assert!(pair[0] <= pair[1], "child pins must follow GetPins() order");
        }
    }
    let jumper_pin_1 = crate::connectivity::ConnectionItemIdentity::SymbolPin {
        screen_item_index: 0,
        pin_index: 1,
    };
    let jumper_pin_2 = crate::connectivity::ConnectionItemIdentity::SymbolPin {
        screen_item_index: 0,
        pin_index: 2,
    };
    assert!(cache.by_item[&jumper_pin_1].contains(&jumper_pin_2));
    assert!(cache.by_item[&jumper_pin_2].contains(&jumper_pin_1));
    let no_connect_pin = crate::connectivity::ConnectionItemIdentity::SymbolPin {
        screen_item_index: 0,
        pin_index: 4,
    };
    let wire_at_no_connect = crate::connectivity::ConnectionItemIdentity::ScreenItem {
        screen_item_index: 2,
    };
    assert!(cache.by_item.contains_key(&no_connect_pin));
    assert!(!cache.by_item[&no_connect_pin].contains(&wire_at_no_connect));
    assert!(!cache.by_item[&wire_at_no_connect].contains(&no_connect_pin));
    assert_eq!(
        cache.default_net_names[&no_connect_pin].as_deref(),
        Some("unconnected-(U1A-NC-Pad4)")
    );

    occurrence_symbol.instances[0].path = "/root".to_string();
    occurrence_symbol.instances[1].path = "/root/reused".to_string();
    let mut reused_schematic = schematic.clone();
    reused_schematic.screen.items[0] = SchItem::Symbol(occurrence_symbol);
    let mut reused_unit_one = sheet_path.clone();
    reused_unit_one.instance_path = "/root".to_string();
    let mut reused_unit_two = sheet_path.clone();
    reused_unit_two.instance_path = "/root/reused".to_string();
    let reused_paths = [reused_unit_one, reused_unit_two];
    let reused_graph = crate::connectivity::collect_reduced_project_net_graph(
        std::slice::from_ref(&reused_schematic),
        &reused_paths,
        None,
        None,
        false,
    );
    let root_pin_count = reused_graph.connected_items.by_occurrence["/root"]
        .item_order
        .iter()
        .filter(|identity| matches!(identity, crate::connectivity::ConnectionItemIdentity::SymbolPin { .. }))
        .count();
    let reused_pin_count = reused_graph.connected_items.by_occurrence["/root/reused"]
        .item_order
        .iter()
        .filter(|identity| matches!(identity, crate::connectivity::ConnectionItemIdentity::SymbolPin { .. }))
        .count();
    assert_eq!(root_pin_count, 5);
    // Unit 0 pins are shared and remain in GetPins(sheet) for unit 2.
    assert_eq!(reused_pin_count, 2);

    let mut power_schematic = schematic.clone();
    let SchItem::Symbol(symbol) = &mut power_schematic.screen.items[0] else {
        panic!("expected placed symbol");
    };
    let library = symbol.lib_symbol.as_mut().expect("linked library symbol");
    library.power = true;
    let power_pin = library
        .units
        .iter_mut()
        .flat_map(|unit| &mut unit.draw_items)
        .find(|item| item.kind == "pin" && item.number.as_deref() == Some("1"))
        .expect("power pin draw item");
    power_pin.electrical_type = Some("power_in".to_string());
    let power_schematics = std::slice::from_ref(&power_schematic);
    let power_inputs = crate::connectivity::ReducedProjectGraphInputs {
        schematics: power_schematics,
        sheet_paths,
        project: None,
        current_variant: None,
    };
    let power_screen_index = crate::screen_rtree::ScreenItemIndex::new(&power_schematic.screen);
    let power_cache = crate::connectivity::update_item_connectivity(
        &power_inputs,
        &power_schematic,
        &sheet_path,
        &power_screen_index,
        None,
    );
    let power_pin_identity = crate::connectivity::ConnectionItemIdentity::SymbolPin {
        screen_item_index: 0,
        pin_index: 1,
    };
    assert_eq!(
        power_cache.global_power_pins,
        std::collections::BTreeSet::from([power_pin_identity])
    );
    assert_eq!(
        power_cache.default_net_names[&power_pin_identity].as_deref(),
        Some("Stacked")
    );
    assert_eq!(power_cache.connection_names[&power_pin_identity], "Stacked");

    let _ = fs::remove_file(&path);
}

#[test]
fn item_connectivity_preserves_line_layers_and_junction_midpoints() {
    assert!(crate::connectivity::point_on_kicad_segment(
        [0.0, 0.0],
        [-10.0, 0.0],
        [10.0, 0.0]
    ));
    assert!(!crate::connectivity::point_on_kicad_segment(
        [0.0, 0.0001],
        [-10.0, 0.0],
        [10.0, 0.0]
    ));
    assert!(!crate::connectivity::point_on_kicad_segment(
        [11.0, 0.0],
        [-10.0, 0.0],
        [10.0, 0.0]
    ));
    assert!(crate::connectivity::point_on_kicad_segment(
        [-0.00004, 0.0],
        [0.0, 0.0],
        [1.0, 0.0]
    ));
    assert!(!crate::connectivity::point_on_kicad_segment(
        [-0.00006, 0.0],
        [0.0, 0.0],
        [1.0, 0.0]
    ));
    assert!(crate::connectivity::point_on_kicad_segment(
        [0.5, 0.00004],
        [0.0, 0.0],
        [1.0, 0.0]
    ));
    assert!(!crate::connectivity::point_on_kicad_segment(
        [0.5, 0.00006],
        [0.0, 0.0],
        [1.0, 0.0]
    ));

    let path = env::temp_dir().join(format!(
        "ki2_item_connectivity_lines_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::write(
        &path,
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (wire (pts (xy 0 0) (xy 10 0)))
  (wire (pts (xy 10 0) (xy 20 0)))
  (bus (pts (xy 10 0) (xy 10 10)))
  (wire (pts (xy -10 30) (xy 10 30)))
  (wire (pts (xy 0 20) (xy 0 40)))
  (junction (at 0 30))
  (wire (pts (xy -10 50) (xy 10 50)))
  (wire (pts (xy 0 40) (xy 0 60)))
  (global_label "OVERLAP" (shape input) (at 0 50 0) (effects (font (size 1 1))))
  (wire (pts (xy -10 70) (xy 10 70)))
  (global_label "SINGLE" (shape input) (at 0 70 0) (effects (font (size 1 1))))
  (bus (pts (xy -30 0) (xy -40 0)))
  (wire (pts (xy -27.46 2.54) (xy -20 2.54)))
  (bus_entry (at -30 0) (size 2.54 2.54))
  (wire (pts (xy -10 90) (xy 10 90)))
  (wire (pts (xy 0 80) (xy 0 100)))
  (global_label "NEAR_OVERLAP" (shape input) (at 0 90.0000011 0) (effects (font (size 1 1))))
  (wire (pts (xy -10 110) (xy 10 110)))
  (polyline (pts (xy -10 110) (xy 10 110)))
  (global_label "WIRE_AND_GRAPHIC" (shape input) (at 0 110 0) (effects (font (size 1 1))))
  (bus (pts (xy 0 130) (xy 10 130)))
  (bus_entry (at 0 130.1) (size 2.54 2.54))
  (bus (pts (xy 0 150) (xy 10 150)))
  (bus_entry (at 0 150.1524005) (size 2.54 2.54))
  (wire (pts (xy 0 170) (xy 10 170)))
  (junction (at 0 170)))"#,
    )
    .expect("write schematic");

    let schematic = parse_schematic_file(&path).expect("parse schematic");
    let sheet_path = crate::loader::LoadedSheetPath {
        schematic_path: path.clone(),
        instance_path: "/root".to_string(),
        symbol_path: "/root".to_string(),
        sheet_uuid: None,
        sheet_name: None,
        page: Some("1".to_string()),
        sheet_number: 1,
        sheet_count: 1,
    };
    let schematics = std::slice::from_ref(&schematic);
    let sheet_paths = std::slice::from_ref(&sheet_path);
    let graph_inputs = crate::connectivity::ReducedProjectGraphInputs {
        schematics,
        sheet_paths,
        project: None,
        current_variant: None,
    };
    let screen_index = crate::screen_rtree::ScreenItemIndex::new(&schematic.screen);
    let indexed_order = screen_index.item_order();
    assert_ne!(
        indexed_order.as_slice(),
        (0..schematic.screen.items.len()).collect::<Vec<_>>().as_slice()
    );
    let connected =
        crate::connectivity::update_item_connectivity(&graph_inputs, &schematic, &sheet_path, &screen_index, None);
    let expected_item_order = indexed_order
        .iter()
        .copied()
        .filter(|index| {
            matches!(
                schematic.screen.items[*index],
                SchItem::Wire(_)
                    | SchItem::Bus(_)
                    | SchItem::BusEntry(_)
                    | SchItem::Label(_)
                    | SchItem::Junction(_)
                    | SchItem::NoConnect(_)
            )
        })
        .map(
            |screen_item_index| crate::connectivity::ConnectionItemIdentity::ScreenItem { screen_item_index },
        )
        .collect::<Vec<_>>();
    assert_eq!(connected.item_order, expected_item_order);
    let wire_0 = crate::connectivity::ConnectionItemIdentity::ScreenItem {
        screen_item_index: 0,
    };
    let wire_1 = crate::connectivity::ConnectionItemIdentity::ScreenItem {
        screen_item_index: 1,
    };
    let bus_2 = crate::connectivity::ConnectionItemIdentity::ScreenItem {
        screen_item_index: 2,
    };
    let wire_3 = crate::connectivity::ConnectionItemIdentity::ScreenItem {
        screen_item_index: 3,
    };
    let wire_4 = crate::connectivity::ConnectionItemIdentity::ScreenItem {
        screen_item_index: 4,
    };
    let junction = crate::connectivity::ConnectionItemIdentity::ScreenItem {
        screen_item_index: 5,
    };
    let overlap_wire_0 = crate::connectivity::ConnectionItemIdentity::ScreenItem {
        screen_item_index: 6,
    };
    let overlap_wire_1 = crate::connectivity::ConnectionItemIdentity::ScreenItem {
        screen_item_index: 7,
    };
    let overlap_label = crate::connectivity::ConnectionItemIdentity::ScreenItem {
        screen_item_index: 8,
    };
    let single_wire = crate::connectivity::ConnectionItemIdentity::ScreenItem {
        screen_item_index: 9,
    };
    let single_label = crate::connectivity::ConnectionItemIdentity::ScreenItem {
        screen_item_index: 10,
    };
    let entry_bus = crate::connectivity::ConnectionItemIdentity::ScreenItem {
        screen_item_index: 11,
    };
    let near_overlap_wire_0 = crate::connectivity::ConnectionItemIdentity::ScreenItem {
        screen_item_index: 14,
    };
    let near_overlap_wire_1 = crate::connectivity::ConnectionItemIdentity::ScreenItem {
        screen_item_index: 15,
    };
    let near_overlap_label = crate::connectivity::ConnectionItemIdentity::ScreenItem {
        screen_item_index: 16,
    };
    let graphic_overlap_wire = crate::connectivity::ConnectionItemIdentity::ScreenItem {
        screen_item_index: 17,
    };
    let graphic_overlap_line = crate::connectivity::ConnectionItemIdentity::ScreenItem {
        screen_item_index: 18,
    };
    let graphic_overlap_label = crate::connectivity::ConnectionItemIdentity::ScreenItem {
        screen_item_index: 19,
    };
    let tolerance_bus = crate::connectivity::ConnectionItemIdentity::ScreenItem {
        screen_item_index: 20,
    };
    let tolerance_bus_entry = crate::connectivity::ConnectionItemIdentity::ScreenItem {
        screen_item_index: 21,
    };
    let boundary_bus_entry = crate::connectivity::ConnectionItemIdentity::ScreenItem {
        screen_item_index: 23,
    };
    let boundary_bus = crate::connectivity::ConnectionItemIdentity::ScreenItem {
        screen_item_index: 22,
    };
    let endpoint_wire = crate::connectivity::ConnectionItemIdentity::ScreenItem {
        screen_item_index: 24,
    };
    let endpoint_junction = crate::connectivity::ConnectionItemIdentity::ScreenItem {
        screen_item_index: 25,
    };
    let entry_wire = crate::connectivity::ConnectionItemIdentity::ScreenItem {
        screen_item_index: 12,
    };
    let bus_entry = crate::connectivity::ConnectionItemIdentity::ScreenItem {
        screen_item_index: 13,
    };

    assert!(connected.by_item[&wire_0].contains(&wire_1));
    assert!(connected.by_item[&wire_1].contains(&wire_0));
    assert!(!connected.by_item[&wire_0].contains(&bus_2));
    assert!(!connected.by_item[&bus_2].contains(&wire_1));
    assert!(connected.by_item[&wire_3].contains(&wire_4));
    assert!(connected.by_item[&wire_3].contains(&junction));
    assert!(connected.by_item[&wire_4].contains(&junction));
    assert!(connected.by_item[&junction].contains(&wire_3));
    assert_eq!(
        connected.connection_types[&wire_0],
        crate::connectivity::ReducedProjectConnectionType::Net
    );
    assert_eq!(
        connected.connection_types[&bus_2],
        crate::connectivity::ReducedProjectConnectionType::Bus
    );
    assert!(connected.by_item[&overlap_wire_0].contains(&overlap_wire_1));
    assert!(connected.by_item[&overlap_wire_0].contains(&overlap_label));
    assert!(connected.by_item[&overlap_label].contains(&overlap_wire_1));
    // upstream: the <2 overlap branch in updateItemConnectivity does not
    // assign the label through the connection map, but
    // SCH_LABEL_BASE::UpdateDanglingState() then connects it to the
    // single wire through whose interior its anchor lies.
    assert!(connected.by_item[&single_wire].contains(&single_label));
    assert!(connected.by_item[&single_label].contains(&single_wire));
    assert!(connected.by_item[&bus_entry].contains(&entry_wire));
    assert!(!connected.by_item[&bus_entry].contains(&entry_bus));
    assert_eq!(
        connected.connection_types[&bus_entry],
        crate::connectivity::ReducedProjectConnectionType::Net
    );
    assert_eq!(connected.connected_bus_items[&bus_entry], entry_bus);
    assert!(connected.by_item[&near_overlap_wire_0].contains(&near_overlap_wire_1));
    assert!(connected.by_item[&near_overlap_wire_0].contains(&near_overlap_label));
    assert!(connected.by_item[&near_overlap_label].contains(&near_overlap_wire_1));
    assert!(connected.by_item[&graphic_overlap_wire].contains(&graphic_overlap_line));
    assert!(connected.by_item[&graphic_overlap_wire].contains(&graphic_overlap_label));
    assert!(connected.by_item[&graphic_overlap_line].contains(&graphic_overlap_label));
    assert!(!connected.item_order.contains(&graphic_overlap_line));
    assert!(
        !connected
            .connection_types
            .contains_key(&graphic_overlap_line)
    );
    assert_eq!(
        connected.connected_bus_items[&tolerance_bus_entry],
        tolerance_bus
    );
    assert_eq!(
        connected.connected_bus_items[&boundary_bus_entry], boundary_bus,
        "GetBus(point) raises its default zero accuracy to 1 IU before adding half the pen width"
    );
    assert!(connected.by_item[&endpoint_wire].contains(&endpoint_junction));
    assert!(connected.by_item[&endpoint_junction].contains(&endpoint_wire));

    let mut reused_occurrence = sheet_path.clone();
    reused_occurrence.instance_path = "/root/reused".to_string();
    let occurrence_paths = [sheet_path.clone(), reused_occurrence];
    let graph = crate::connectivity::collect_reduced_project_net_graph(
        std::slice::from_ref(&schematic),
        &occurrence_paths,
        None,
        None,
        false,
    );
    assert_eq!(graph.connected_items.by_occurrence.len(), 2);
    assert!(graph.connected_items.by_occurrence.contains_key("/root"));
    assert!(
        graph
            .connected_items
            .by_occurrence
            .contains_key("/root/reused")
    );

    let _ = fs::remove_file(&path);
}

#[test]
fn reduced_label_link_counts_non_endpoint_wire_segments() {
    let path = env::temp_dir().join(format!(
        "ki2_connectivity_label_wire_touch_count_{}.kicad_sch",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));

    fs::write(
        &path,
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (paper "A4")
  (label "L" (at 0 0 0) (effects (font (size 1 1))))
  (wire (pts (xy -10 0) (xy 10 0)))
  (wire (pts (xy 0 -10) (xy 0 10))))"#,
    )
    .expect("write schematic");

    let loaded = load_schematic_tree(&path).expect("load tree");
    let project = SchematicProject::from_load_result(loaded);
    let graph = project.reduced_project_net_graph(false);
    let link = graph
        .subgraphs
        .iter()
        .flat_map(|subgraph| subgraph.label_links.iter())
        .find(|label| label.kind == LabelKind::Local)
        .expect("local label link");

    assert_eq!(link.non_endpoint_wire_segment_count, 2);
    assert!(!link.dangling);

    let _ = fs::remove_file(&path);
}

#[test]
fn recache_live_reduced_subgraph_name_updates_live_name_indexes() {
    let live_subgraphs = vec![
        LiveReducedSubgraph {
            source_index: 0,
            code: 0,
            class: String::new(),
            driver_connection: Rc::new(RefCell::new(
                ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "/OLD".to_string(),
                    local_name: "OLD".to_string(),
                    full_local_name: "/OLD".to_string(),
                    sheet_instance_path: String::new(),
                    members: Vec::new(),
                }
                .into(),
            )),
            drivers: Vec::new(),
            chosen_driver: None,
            sheet_instance_path: String::new(),
            has_no_connect: false,
            points: Vec::new(),
            source_items: BTreeMap::new(),
            unowned_export_nodes: Vec::new(),
            bus_neighbor_links: Vec::new(),
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            bus_parent_handles: Vec::new(),
            base_pins: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
            hier_parent_handle: None,
            hier_child_handles: Vec::new(),
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: Vec::new(),
            bus_items: Vec::new(),
            wire_items: Vec::new(),
            dirty: true,
        },
        LiveReducedSubgraph {
            source_index: 1,
            code: 0,
            class: String::new(),
            driver_connection: Rc::new(RefCell::new(
                ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "/KEEP".to_string(),
                    local_name: "KEEP".to_string(),
                    full_local_name: "/KEEP".to_string(),
                    sheet_instance_path: "/child".to_string(),
                    members: Vec::new(),
                }
                .into(),
            )),
            drivers: Vec::new(),
            chosen_driver: None,
            sheet_instance_path: "/child".to_string(),
            has_no_connect: false,
            points: Vec::new(),
            source_items: BTreeMap::new(),
            unowned_export_nodes: Vec::new(),
            bus_neighbor_links: Vec::new(),
            bus_parent_links: Vec::new(),
            bus_parent_indexes: Vec::new(),
            bus_parent_handles: Vec::new(),
            base_pins: Vec::new(),
            hier_parent_index: None,
            hier_child_indexes: Vec::new(),
            hier_parent_handle: None,
            hier_child_handles: Vec::new(),
            label_links: Vec::new(),
            no_connect_points: Vec::new(),
            hier_sheet_pins: Vec::new(),
            hier_ports: Vec::new(),
            bus_items: Vec::new(),
            wire_items: Vec::new(),
            dirty: true,
        },
    ];

    let handles = live_subgraphs
        .into_iter()
        .map(|subgraph| Rc::new(RefCell::new(subgraph)))
        .collect::<Vec<_>>();
    let (mut by_name, mut by_sheet_and_name) =
        build_live_reduced_name_caches_from_handles(&handles);

    {
        let subgraph = handles[0].borrow();
        let mut connection = subgraph.driver_connection.borrow_mut();
        connection.name = "/NEW".to_string();
        connection.local_name = "NEW".to_string();
        connection.full_local_name = "/NEW".to_string();
    }

    recache_live_reduced_subgraph_name_from_handles(
        &handles,
        &mut by_name,
        &mut by_sheet_and_name,
        0,
        "/OLD",
    );

    assert_eq!(by_name.get("/OLD"), Some(&Vec::new()));
    assert_eq!(by_name.get("/NEW"), Some(&vec![0]));
    assert_eq!(
        by_sheet_and_name.get("").and_then(|by_name| by_name.get("/NEW")),
        Some(&vec![0])
    );
}

#[test]
fn recache_live_reduced_subgraph_name_handle_cache_keeps_shared_identity() {
    let live_subgraphs = vec![LiveReducedSubgraph {
        source_index: 0,
        code: 0,
        class: String::new(),
        driver_connection: Rc::new(RefCell::new(
            ReducedProjectConnection {
                net_code: 0,
                connection_type: ReducedProjectConnectionType::Net,
                name: "/OLD".to_string(),
                local_name: "OLD".to_string(),
                full_local_name: "/OLD".to_string(),
                sheet_instance_path: String::new(),
                members: Vec::new(),
            }
            .into(),
        )),
        drivers: Vec::new(),
        chosen_driver: None,
        sheet_instance_path: String::new(),
        has_no_connect: false,
        points: Vec::new(),
        source_items: BTreeMap::new(),
        unowned_export_nodes: Vec::new(),
        bus_neighbor_links: Vec::new(),
        bus_parent_links: Vec::new(),
        bus_parent_indexes: Vec::new(),
        bus_parent_handles: Vec::new(),
        base_pins: Vec::new(),
        hier_parent_index: None,
        hier_child_indexes: Vec::new(),
        hier_parent_handle: None,
        hier_child_handles: Vec::new(),
        label_links: Vec::new(),
        no_connect_points: Vec::new(),
        hier_sheet_pins: Vec::new(),
        hier_ports: Vec::new(),
        bus_items: Vec::new(),
        wire_items: Vec::new(),
        dirty: true,
    }];

    let handles = live_subgraphs
        .into_iter()
        .map(|subgraph| Rc::new(RefCell::new(subgraph)))
        .collect::<Vec<_>>();
    let mut by_name = BTreeMap::<String, Vec<LiveReducedSubgraphHandle>>::new();
    let mut by_sheet_and_name =
        BTreeMap::<String, BTreeMap<String, Vec<LiveReducedSubgraphHandle>>>::new();
    by_name
        .entry("/OLD".to_string())
        .or_default()
        .push(handles[0].clone());
    by_sheet_and_name
        .entry(String::new())
        .or_default()
        .entry("/OLD".to_string())
        .or_default()
        .push(handles[0].clone());

    {
        let subgraph = handles[0].borrow();
        let mut connection = subgraph.driver_connection.borrow_mut();
        connection.name = "/NEW".to_string();
        connection.local_name = "NEW".to_string();
        connection.full_local_name = "/NEW".to_string();
    }

    recache_live_reduced_subgraph_name_handle_cache_from_handles(
        &mut by_name,
        &mut by_sheet_and_name,
        &handles[0],
        "/OLD",
    );

    assert_eq!(by_name.get("/OLD"), Some(&Vec::new()));
    assert_eq!(by_name.get("/NEW").map(Vec::len), Some(1));
    assert!(
        by_name
            .get("/NEW")
            .into_iter()
            .flatten()
            .any(|handle| Rc::ptr_eq(handle, &handles[0]))
    );
}

#[test]
fn live_label_lookup_uses_item_identity_for_same_point_labels() {
    let mut first = test_net_subgraph(
        1,
        test_net_connection("/FIRST", "FIRST", "/FIRST", "/root"),
        Vec::new(),
        "/root",
    );
    first
        .source_items
        .insert(11, BTreeSet::from([crate::connectivity::ConnectionMemberKind::Label]));
    first.label_links.push(ReducedLabelLink {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        source_item_index: 11,
        label_uuid: Some("first-label".to_string()),
        at: PointKey(0, 0),
        kind: LabelKind::Global,
        dangling: false,
        non_endpoint_wire_segment_count: 0,
        connection: test_net_connection("/FIRST", "FIRST", "/FIRST", "/root"),
    });
    let mut second = test_net_subgraph(
        2,
        test_net_connection("/SECOND", "SECOND", "/SECOND", "/root"),
        Vec::new(),
        "/root",
    );
    second
        .source_items
        .insert(12, BTreeSet::from([crate::connectivity::ConnectionMemberKind::Label]));
    second.label_links.push(ReducedLabelLink {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        source_item_index: 12,
        label_uuid: Some("second-label".to_string()),
        at: PointKey(0, 0),
        kind: LabelKind::Global,
        dangling: false,
        non_endpoint_wire_segment_count: 0,
        connection: test_net_connection("/SECOND", "SECOND", "/SECOND", "/root"),
    });
    let graph = test_graph_with_live_subgraphs(vec![first, second]);
    let sheet_path = crate::loader::LoadedSheetPath {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        instance_path: "/root".to_string(),
        symbol_path: String::new(),
        sheet_uuid: Some("root-sheet".to_string()),
        sheet_name: None,
        page: None,
        sheet_number: 1,
        sheet_count: 1,
    };
    let make_label = |uuid: &str| {
        let mut label = crate::model::Label::new(LabelKind::Global, "SHARED".to_string());
        label.at = [0.0, 0.0];
        label.uuid = Some(uuid.to_string());
        label
    };

    assert_eq!(
        crate::connectivity::live_reduced_project_subgraph_index_for_label(
            &graph,
            &sheet_path,
            &make_label("first-label"),
        ),
        Some(0)
    );
    assert_eq!(
        crate::connectivity::live_reduced_project_subgraph_index_for_label(
            &graph,
            &sheet_path,
            &make_label("second-label"),
        ),
        Some(1)
    );
}

#[test]
fn build_live_reduced_subgraph_handles_keep_stacked_symbol_pin_driver_owners_distinct() {
    let reduced = vec![ReducedProjectSubgraphEntry {
        subgraph_code: 1,
        code: 1,
        name: "PWR".to_string(),
        resolved_connection: ReducedProjectConnection {
            net_code: 1,
            connection_type: ReducedProjectConnectionType::Net,
            name: "PWR".to_string(),
            local_name: "PWR".to_string(),
            full_local_name: "PWR".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        driver_connection: ReducedProjectConnection {
            net_code: 1,
            connection_type: ReducedProjectConnectionType::Net,
            name: "PWR".to_string(),
            local_name: "PWR".to_string(),
            full_local_name: "PWR".to_string(),
            sheet_instance_path: String::new(),
            members: Vec::new(),
        },
        chosen_driver_index: None,
        drivers: vec![
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::PowerPin,
                priority: 6,
                connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "VCC".to_string(),
                    local_name: "VCC".to_string(),
                    full_local_name: "VCC".to_string(),
                    sheet_instance_path: String::new(),
                    members: Vec::new(),
                },
                identity: Some(crate::connectivity::ReducedProjectDriverIdentity::SymbolPin {
                    schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                    sheet_instance_path: String::new(),
                    symbol_uuid: Some("sym".to_string()),
                    at: PointKey(10, 20),
                    pin_number: Some("1".to_string()),
                }),
            },
            ReducedProjectStrongDriver {
                kind: ReducedProjectDriverKind::PowerPin,
                priority: 6,
                connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "GND".to_string(),
                    local_name: "GND".to_string(),
                    full_local_name: "GND".to_string(),
                    sheet_instance_path: String::new(),
                    members: Vec::new(),
                },
                identity: Some(crate::connectivity::ReducedProjectDriverIdentity::SymbolPin {
                    schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                    sheet_instance_path: String::new(),
                    symbol_uuid: Some("sym".to_string()),
                    at: PointKey(10, 20),
                    pin_number: Some("2".to_string()),
                }),
            },
        ],
        class: String::new(),
        netclasses: Default::default(),
        source_items: BTreeMap::new(),
        has_no_connect: false,
        sheet_instance_path: String::new(),
        anchor: PointKey(10, 20),
        points: Vec::new(),
        nodes: Vec::new(),
        base_pins: vec![
            crate::connectivity::ReducedProjectBasePin {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                key: crate::connectivity::ReducedNetBasePinKey {
                    sheet_instance_path: String::new(),
                    symbol_uuid: Some("sym".to_string()),
                    at: PointKey(10, 20),
                    name: Some("PWR".to_string()),
                    number: Some("1".to_string()),
                },
                reference: None,
                number: Some("1".to_string()),
                electrical_type: Some("power_in".to_string()),
                visible: true,
                is_power_symbol: true,
                connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "VCC".to_string(),
                    local_name: "VCC".to_string(),
                    full_local_name: "VCC".to_string(),
                    sheet_instance_path: String::new(),
                    members: Vec::new(),
                },
                driver_connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "VCC".to_string(),
                    local_name: "VCC".to_string(),
                    full_local_name: "VCC".to_string(),
                    sheet_instance_path: String::new(),
                    members: Vec::new(),
                },
                preserve_local_name_on_refresh: true,
            },
            crate::connectivity::ReducedProjectBasePin {
                schematic_path: std::path::PathBuf::from("root.kicad_sch"),
                key: crate::connectivity::ReducedNetBasePinKey {
                    sheet_instance_path: String::new(),
                    symbol_uuid: Some("sym".to_string()),
                    at: PointKey(10, 20),
                    name: Some("PWR".to_string()),
                    number: Some("2".to_string()),
                },
                reference: None,
                number: Some("2".to_string()),
                electrical_type: Some("power_in".to_string()),
                visible: true,
                is_power_symbol: true,
                connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "GND".to_string(),
                    local_name: "GND".to_string(),
                    full_local_name: "GND".to_string(),
                    sheet_instance_path: String::new(),
                    members: Vec::new(),
                },
                driver_connection: ReducedProjectConnection {
                    net_code: 0,
                    connection_type: ReducedProjectConnectionType::Net,
                    name: "GND".to_string(),
                    local_name: "GND".to_string(),
                    full_local_name: "GND".to_string(),
                    sheet_instance_path: String::new(),
                    members: Vec::new(),
                },
                preserve_local_name_on_refresh: true,
            },
        ],
        label_links: Vec::new(),
        no_connect_points: Vec::new(),
        hier_sheet_pins: Vec::new(),
        hier_ports: Vec::new(),
        bus_members: Vec::new(),
        bus_items: Vec::new(),
        wire_items: Vec::new(),
        bus_neighbor_links: Vec::new(),
        bus_parent_links: Vec::new(),
        bus_parent_indexes: Vec::new(),
        hier_parent_index: None,
        hier_child_indexes: Vec::new(),
    }];

    let handles = build_live_reduced_subgraph_handles(&reduced);
    let subgraph = handles[0].borrow();
    let first_owner = match &*subgraph.drivers[0].borrow() {
        crate::connectivity::LiveProjectStrongDriverOwner::SymbolPin { owner, .. } => {
            owner.upgrade().expect("first symbol pin owner")
        }
        _ => panic!("expected first symbol pin strong-driver owner"),
    };
    let second_owner = match &*subgraph.drivers[1].borrow() {
        crate::connectivity::LiveProjectStrongDriverOwner::SymbolPin { owner, .. } => {
            owner.upgrade().expect("second symbol pin owner")
        }
        _ => panic!("expected second symbol pin strong-driver owner"),
    };

    assert_eq!(first_owner.borrow().pin.key.number.as_deref(), Some("1"));
    assert_eq!(second_owner.borrow().pin.key.number.as_deref(), Some("2"));
    assert_eq!(first_owner.borrow().connection.borrow().name, "VCC");
    assert_eq!(second_owner.borrow().connection.borrow().name, "GND");
}

#[test]
fn reduced_project_subgraph_classes_refresh_from_post_propagation_points() {
    let mut label = crate::model::Label::new(LabelKind::Local, "SIG".to_string());
    label.at = [0.0, 0.0];
    label.properties.push(crate::model::Property::new_named(
        crate::model::PropertyKind::User,
        "Netclass",
        "HV".to_string(),
        false,
    ));

    let schematic = Schematic {
        path: std::path::PathBuf::from("root.kicad_sch"),
        version: 20260306,
        generator: "ki2".to_string(),
        generator_version: None,
        root_sheet: crate::model::RootSheet {
            uuid: Some("root-sheet".to_string()),
        },
        screen: Screen {
            file_format_version_at_load: None,
            uuid: None,
            paper: None,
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
            text_offset_ratio: 0.15,
            is_root_screen: false,
            sheet_path_occurrences: 1,
            default_wire_width_iu: 1524,
            default_bus_width_iu: 3048,
            items: vec![
                SchItem::Label(label),
                SchItem::Wire(crate::model::Line {
                    kind: crate::model::LineKind::Wire,
                    points: vec![[0.0, 0.0], [10.0, 0.0]],
                    has_stroke: false,
                    stroke: None,
                    uuid: None,
                }),
            ],
            sheet_instances: Vec::new(),
            symbol_instances: Vec::new(),
        },
    };
    let sheet_path = crate::loader::LoadedSheetPath {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        instance_path: String::new(),
        symbol_path: "/root".to_string(),
        sheet_uuid: Some("root-sheet".to_string()),
        sheet_name: Some("Root".to_string()),
        page: None,
        sheet_number: 1,
        sheet_count: 1,
    };
    let inputs = ReducedProjectGraphInputs {
        schematics: std::slice::from_ref(&schematic),
        sheet_paths: std::slice::from_ref(&sheet_path),
        project: None,
        current_variant: None,
    };
    let mut subgraphs = vec![test_net_subgraph(
        1,
        test_net_connection("/SIG", "SIG", "/SIG", ""),
        Vec::new(),
        "",
    )];
    subgraphs[0].points = vec![PointKey(0.0f64.to_bits(), 0.0f64.to_bits())];
    subgraphs[0].source_items = BTreeMap::from([(
        0,
        std::collections::BTreeSet::from([crate::connectivity::ConnectionMemberKind::Label]),
    )]);
    subgraphs[0].class = "OLD".to_string();

    crate::connectivity::refresh_reduced_project_subgraph_classes_from_inputs(&mut subgraphs, &inputs);

    // upstream: sweep assignments feed
    //   NET_SETTINGS::GetEffectiveNetClass("/SIG") — the implicit HV
    //   constituent completes with the default class.
    assert_eq!(subgraphs[0].class, "HV,Default");
}

#[test]
fn live_label_name_caches_use_shown_text_names() {
    let connection = test_net_connection("/NET", "RESOLVED", "/NET", "");
    let mut subgraph = test_net_subgraph(1, connection.clone(), Vec::new(), "");
    subgraph.label_links.push(ReducedLabelLink {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        source_item_index: 0,
        label_uuid: None,
        at: PointKey(1, 2),
        kind: LabelKind::Global,
        dangling: false,
        non_endpoint_wire_segment_count: 0,
        connection,
    });

    let graph = test_graph_with_live_subgraphs(vec![subgraph]);
    graph.live_subgraphs[0].borrow_mut().label_links[0]
        .borrow_mut()
        .shown_text_local_name = "SHOWN".to_string();

    let caches = crate::connectivity::reduced_project_label_name_caches(&graph);

    assert!(caches.global_names.contains("SHOWN"));
    assert!(!caches.global_names.contains("RESOLVED"));
}


// upstream: CONNECTION_GRAPH::updateItemConnectivity() bus-entry linking +
//   processSubGraphs() m_connected_bus_item bus linking (Stage 1 owner:
//   build_occurrence_merge_subgraphs over the ConnectedItems cache)
#[test]
fn layered_synthesis_entry_joins_wire_subgraph_not_bus() {
    // Bus along y=0 (item 0), bus entry at the bus midpoint (item 1,
    // wire side hanging down to y=-2.54), wire along y=-2.54 (item 2).
    let schematic = Schematic {
        path: std::path::PathBuf::from("root.kicad_sch"),
        version: 20260306,
        generator: "ki2".to_string(),
        generator_version: None,
        root_sheet: crate::model::RootSheet {
            uuid: Some("root-sheet".to_string()),
        },
        screen: Screen {
            file_format_version_at_load: None,
            uuid: None,
            paper: None,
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
            text_offset_ratio: 0.15,
            is_root_screen: false,
            sheet_path_occurrences: 1,
            default_wire_width_iu: 1524,
            default_bus_width_iu: 3048,
            items: vec![
                SchItem::Bus(crate::model::Line {
                    kind: crate::model::LineKind::Bus,
                    points: vec![[0.0, 0.0], [10.0, 0.0]],
                    has_stroke: false,
                    stroke: None,
                    uuid: None,
                }),
                SchItem::BusEntry(crate::model::BusEntry {
                    at: [5.0, 0.0],
                    size: [0.0, -2.54],
                    has_stroke: false,
                    stroke: None,
                    uuid: None,
                }),
                SchItem::Wire(crate::model::Line {
                    kind: crate::model::LineKind::Wire,
                    points: vec![[5.0, -2.54], [12.0, -2.54]],
                    has_stroke: false,
                    stroke: None,
                    uuid: None,
                }),
            ],
            sheet_instances: Vec::new(),
            symbol_instances: Vec::new(),
        },
    };
    let sheet_path = crate::loader::LoadedSheetPath {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        instance_path: String::new(),
        symbol_path: "/root".to_string(),
        sheet_uuid: Some("root-sheet".to_string()),
        sheet_name: Some("Root".to_string()),
        page: None,
        sheet_number: 1,
        sheet_count: 1,
    };
    let inputs = ReducedProjectGraphInputs {
        schematics: std::slice::from_ref(&schematic),
        sheet_paths: std::slice::from_ref(&sheet_path),
        project: None,
        current_variant: None,
    };
    let screen_index = crate::screen_rtree::ScreenItemIndex::new(&schematic.screen);
    let occurrence =
        crate::connectivity::update_item_connectivity(&inputs, &schematic, &sheet_path, &screen_index, None);

    // upstream: m_connected_bus_item — the entry's bus-side midpoint has
    // no ConnectedItems edge to the bus; the link lives in the cache map.
    assert_eq!(
        occurrence.connected_bus_items.len(),
        1,
        "entry-to-bus link recorded"
    );

    let derived = crate::connectivity::build_occurrence_merge_subgraphs(
        &occurrence,
        &schematic,
        &sheet_path,
        &inputs,
    );

    let kind_of = |index: usize| match schematic.screen.items.get(index) {
        Some(SchItem::Bus(_)) => Some(crate::connectivity::ConnectionMemberKind::Bus),
        Some(SchItem::Wire(_)) => Some(crate::connectivity::ConnectionMemberKind::Wire),
        Some(SchItem::BusEntry(_)) => Some(crate::connectivity::ConnectionMemberKind::BusEntry),
        _ => None,
    };
    let has_pair = |a: usize, ka: crate::connectivity::ConnectionMemberKind,
                    b: usize, kb: crate::connectivity::ConnectionMemberKind| {
        derived.iter().filter(|sg| !sg.absorbed).any(|sg| {
            sg.items.contains(&crate::connectivity::ConnectionItemIdentity::ScreenItem {
                screen_item_index: a,
            }) && kind_of(a) == Some(ka)
                && sg.items.contains(&crate::connectivity::ConnectionItemIdentity::ScreenItem {
                    screen_item_index: b,
                }) && kind_of(b) == Some(kb)
        })
    };
    // M3: one MergeSubgraph per non-absorbed subgraph. The
    // entry item joins the wire-side subgraph through its ConnectedItems
    // edge; the bus-side link is the occurrence's connected_bus_items
    // midpoint map (m_connected_bus_item), not subgraph membership, so
    // the bus stays its own subgraph.
    assert!(
        has_pair(1, crate::connectivity::ConnectionMemberKind::BusEntry,
                 2, crate::connectivity::ConnectionMemberKind::Wire),
        "bus entry must share a subgraph with the wire: {derived:#?}"
    );
    assert!(
        !has_pair(1, crate::connectivity::ConnectionMemberKind::BusEntry,
                  0, crate::connectivity::ConnectionMemberKind::Bus),
        "bus entry must not join the bus subgraph: {derived:#?}"
    );
    assert!(
        !has_pair(0, crate::connectivity::ConnectionMemberKind::Bus,
                  2, crate::connectivity::ConnectionMemberKind::Wire),
        "bus and wire sides must stay in separate subgraphs: {derived:#?}"
    );
}

// upstream: CONNECTION_GRAPH::updateItemConnectivity() — a symbol pin at a bus
//   interior point propagates to nothing (the bus item has no member there and
//   SCH_PIN pins do not pair with bus segments), so it stays its own component
#[test]
fn merge_subgraphs_keep_interior_symbol_pin_out_of_bus_subgraph() {
    let mut symbol = crate::model::Symbol::new();
    symbol.at = [7.0, 0.0];
    let mut lib_symbol = crate::model::LibSymbol::new("Test:Part".to_string());
    let mut pin = crate::model::LibDrawItem::new("pin", 1, 1);
    pin.number = Some("1".to_string());
    pin.name = Some("P".to_string());
    pin.electrical_type = Some("passive".to_string());
    pin.at = Some([0.0, 0.0]);
    lib_symbol.units[0].draw_items.push(pin);
    symbol.lib_symbol = Some(lib_symbol);
    symbol.pins = vec![crate::model::SymbolPin::new("1".to_string())];

    let schematic = Schematic {
        path: std::path::PathBuf::from("root.kicad_sch"),
        version: 20260306,
        generator: "ki2".to_string(),
        generator_version: None,
        root_sheet: crate::model::RootSheet {
            uuid: Some("root-sheet".to_string()),
        },
        screen: Screen {
            file_format_version_at_load: None,
            uuid: None,
            paper: None,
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
            text_offset_ratio: 0.15,
            is_root_screen: false,
            sheet_path_occurrences: 1,
            default_wire_width_iu: 1524,
            default_bus_width_iu: 3048,
            items: vec![
                SchItem::Bus(crate::model::Line {
                    kind: crate::model::LineKind::Bus,
                    points: vec![[0.0, 0.0], [10.0, 0.0]],
                    has_stroke: false,
                    stroke: None,
                    uuid: None,
                }),
                SchItem::Symbol(symbol),
            ],
            sheet_instances: Vec::new(),
            symbol_instances: Vec::new(),
        },
    };
    let sheet_path = crate::loader::LoadedSheetPath {
        schematic_path: std::path::PathBuf::from("root.kicad_sch"),
        instance_path: String::new(),
        symbol_path: "/root".to_string(),
        sheet_uuid: Some("root-sheet".to_string()),
        sheet_name: Some("Root".to_string()),
        page: None,
        sheet_number: 1,
        sheet_count: 1,
    };
    let inputs = ReducedProjectGraphInputs {
        schematics: std::slice::from_ref(&schematic),
        sheet_paths: std::slice::from_ref(&sheet_path),
        project: None,
        current_variant: None,
    };
    let screen_index = crate::screen_rtree::ScreenItemIndex::new(&schematic.screen);
    let occurrence =
        crate::connectivity::update_item_connectivity(&inputs, &schematic, &sheet_path, &screen_index, None);
    let derived = crate::connectivity::build_occurrence_merge_subgraphs(
        &occurrence,
        &schematic,
        &sheet_path,
        &inputs,
    );

    // The pin lands on the bus interior (7.0, 0.0); the bus item only has
    // ConnectedItems edges at its endpoints, so the pin must not join the
    // bus subgraph.
    let pin_subgraph = derived.iter().filter(|sg| !sg.absorbed).find(|sg| {
        sg.items.iter().any(|identity| {
            matches!(
                identity,
                crate::connectivity::ConnectionItemIdentity::SymbolPin { .. }
            )
        })
    });
    let pin_subgraph = pin_subgraph.expect("pin identity present in merge output");
    assert!(
        !pin_subgraph.items.contains(
            &crate::connectivity::ConnectionItemIdentity::ScreenItem {
                screen_item_index: 0,
            }
        ),
        "interior pin must not join the bus subgraph: {derived:#?}"
    );
}

// upstream: bus_connection fixture — each bus entry belongs to its
//   wire-side MergeSubgraph; the bus link is the connected_bus_items
//   midpoint map, not subgraph membership (bus_connection plus
//   bus_entries coverage over a real upstream screen)
#[test]
fn merge_subgraphs_keep_bus_entries_with_wire_on_bus_connection_fixture() {
    let path = std::path::Path::new(
        "tests/upstream/kicad/qa/data/eeschema/netlists/bus_connection/bus_connection.kicad_sch",
    );
    let loaded = crate::loader::load_schematic_tree(path).expect("load");
    let project = crate::core::SchematicProject::from_load_result(loaded);
    let inputs = ReducedProjectGraphInputs {
        schematics: &project.schematics,
        sheet_paths: &project.sheet_paths,
        project: project.project.as_ref(),
        current_variant: None,
    };
    for sch in &project.schematics {
        let sheet_path = project
            .sheet_paths
            .iter()
            .find(|p| p.schematic_path == sch.path)
            .expect("sheet path");
        let screen_index = crate::screen_rtree::ScreenItemIndex::new(&sch.screen);
        let occurrence =
            crate::connectivity::update_item_connectivity(&inputs, sch, sheet_path, &screen_index, None);
        let derived = crate::connectivity::build_occurrence_merge_subgraphs(
            &occurrence,
            sch,
            sheet_path,
            &inputs,
        );
        // Bus entries ride their bus via the connected_bus_items midpoint
        // link: each entry shares a subgraph with a wire item.
        let entry_indexes: Vec<usize> = sch
            .screen
            .items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| {
                matches!(item, SchItem::BusEntry(_)).then_some(index)
            })
            .collect();
        // M3 stage 3b-ii: each bus entry belongs to its own (wire-side)
        // subgraph; the bus link is the occurrence's connected_bus_items
        // midpoint map (m_connected_bus_item), not subgraph membership.
        for entry_index in entry_indexes {
            assert!(
                derived.iter().filter(|sg| !sg.absorbed).any(|sg| {
                    sg.items.contains(
                        &crate::connectivity::ConnectionItemIdentity::ScreenItem {
                            screen_item_index: entry_index,
                        },
                    ) && sg.items.iter().any(|identity| {
                        *identity
                            != crate::connectivity::ConnectionItemIdentity::ScreenItem {
                                screen_item_index: entry_index,
                            } && matches!(
                            identity,
                            crate::connectivity::ConnectionItemIdentity::ScreenItem {
                                screen_item_index: other,
                            } if sch.screen.items.get(*other).is_some_and(|item| matches!(item, SchItem::Wire(_)))
                        )
                    })
                }),
                "bus entry {entry_index} must share a subgraph with a wire on {}: {derived:#?}",
                sch.path.display()
            );
        }
    }
}
