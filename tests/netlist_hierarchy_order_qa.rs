mod support;

use ki2::core::SchematicProject;
use ki2::loader::load_schematic_tree;
use ki2::netlist::collect_xml_design;

#[test]
#[ignore = "requires upstream KiCad QA fixtures"]
fn netlist_design_keeps_root_sheet_before_page_sorted_children() {
    let path = support::upstream_fixture("netlists/complex_hierarchy/complex_hierarchy.kicad_sch");
    let loaded = load_schematic_tree(&path).expect("load upstream complex hierarchy");
    let project = SchematicProject::from_load_result(loaded);
    let sheets = collect_xml_design(&project).sheets;
    let names = sheets
        .iter()
        .map(|sheet| sheet.name.as_str())
        .collect::<Vec<_>>();

    assert_eq!(names, ["/", "/ampli_ht_vertical/", "/ampli_ht_horizontal/"]);
}
