use std::path::PathBuf;

#[allow(dead_code)]
pub(crate) fn upstream_fixture(relative_path: &str) -> PathBuf {
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/upstream/kicad/qa/data/eeschema")
        .join(relative_path);
    assert!(
        fixture.is_file(),
        "missing QA fixture: {}",
        fixture.display()
    );
    fixture
}
