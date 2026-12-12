use std::path::PathBuf;

pub(crate) fn upstream_fixture(relative_path: &str) -> PathBuf {
    let qa_dir = std::env::var_os("KI2_QA_DIR").expect("set KI2_QA_DIR to KiCad qa/data/eeschema");
    let fixture = PathBuf::from(qa_dir).join(relative_path);
    assert!(
        fixture.is_file(),
        "missing QA fixture: {}",
        fixture.display()
    );
    fixture
}
