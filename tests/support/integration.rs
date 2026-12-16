#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};
use std::{env, fs};

use ki2::diagnostic::{Diagnostic, Severity};

pub(crate) fn fixture(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(path)
}

pub(crate) fn temp_schematic(name: &str, src: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let path = env::temp_dir().join(format!("{name}_{nanos}.kicad_sch"));
    fs::write(&path, src).expect("write temp schematic");
    path
}

pub(crate) fn ki2_binary() -> &'static str {
    env!("CARGO_BIN_EXE_ki2")
}

/// Returns a `Command` for the `ki2` binary isolated from the host machine's
/// KiCad configuration, documents, and library environment variables.
/// Individual tests can still override any env var via `.env(...)`.
pub(crate) fn ki2_command() -> Command {
    let empty_root = env::temp_dir().join("ki2-hermetic-empty-host-env");
    let mut cmd = Command::new(ki2_binary());
    cmd.env("KICAD_CONFIG_HOME", &empty_root)
        .env("KICAD_DOCUMENTS_HOME", &empty_root)
        .env_remove("KICAD10_SYMBOL_DIR")
        .env_remove("KICAD10_FOOTPRINT_DIR")
        .env_remove("KICAD10_3DMODEL_DIR")
        .env_remove("KICAD10_3RD_PARTY")
        .env_remove("KISYS3DMOD")
        .env_remove("SPICE_LIB_DIR");
    cmd
}

pub(crate) fn init_git_repo_with_head(dir: &Path) -> (String, String) {
    let run = |args: &[&str]| {
        let status = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .expect("run git");
        assert!(status.success(), "git {:?} must succeed", args);
    };

    run(&["init"]);
    run(&["config", "user.name", "ki2"]);
    run(&["config", "user.email", "ki2@example.com"]);
    run(&["add", "."]);
    run(&["commit", "-m", "fixture"]);

    let full_hash = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["rev-parse", "HEAD"])
        .stderr(Stdio::null())
        .output()
        .expect("read full hash");
    assert!(
        full_hash.status.success(),
        "git rev-parse HEAD must succeed"
    );
    let short_hash = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["rev-parse", "--short", "HEAD"])
        .stderr(Stdio::null())
        .output()
        .expect("read short hash");
    assert!(
        short_hash.status.success(),
        "git rev-parse --short HEAD must succeed"
    );

    (
        String::from_utf8(full_hash.stdout)
            .expect("utf8 full hash")
            .trim()
            .to_string(),
        String::from_utf8(short_hash.stdout)
            .expect("utf8 short hash")
            .trim()
            .to_string(),
    )
}

pub(crate) fn env_lock() -> MutexGuard<'static, ()> {
    static ENV_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    ENV_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|err| err.into_inner())
}

pub(crate) struct ScrubbedEnvVar {
    _lock: MutexGuard<'static, ()>,
    key: &'static str,
    previous: Option<std::ffi::OsString>,
}

impl Drop for ScrubbedEnvVar {
    fn drop(&mut self) {
        if let Some(prev) = &self.previous {
            unsafe { env::set_var(self.key, prev) };
        } else {
            unsafe { env::remove_var(self.key) };
        }
    }
}

pub(crate) fn without_env_var(key: &'static str) -> ScrubbedEnvVar {
    let lock = env_lock();
    let previous = env::var_os(key);
    unsafe { env::remove_var(key) };
    ScrubbedEnvVar {
        _lock: lock,
        key,
        previous,
    }
}

pub(crate) fn temp_dir_path(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    env::temp_dir().join(format!("{name}_{nanos}"))
}


pub(crate) fn bom_fixture() -> String {
    let symbol = |reference: &str, value: &str, uuid: &str, flags: &str, at: f64| {
        format!(
            r#"  (symbol
    (lib_id "Device:R")
    (uuid "{uuid}")
    (at {at} 50 0)
    {flags}
    (property "Reference" "{reference}" (at {at} 48 0) (effects (font (size 1 1))))
    (property "Value" "{value}" (at {at} 52 0) (effects (font (size 1 1))))
    (property "Footprint" "R_1206" (at {at} 54 0) (effects (font (size 1 1))))
    (property "Datasheet" "~" (at {at} 56 0) (effects (font (size 1 1)) hide)))
"#
        )
    };
    format!(
        r#"(kicad_sch
  (version 20260306)
  (generator "ki2")
  (uuid "73000000-0000-0000-0000-000000000001")
  (paper "A4")
  (lib_symbols
    (symbol "Device:R"
      (property "Reference" "R" (id 0) (at 0 0 0) (effects (font (size 1 1))))
      (property "Value" "R" (id 1) (at 0 0 0) (effects (font (size 1 1))))
      (symbol "R_1_1"
        (pin passive line (at 0 0 180) (length 2.54)
          (name "~" (effects (font (size 1 1))))
          (number "1" (effects (font (size 1 1))))))))
{}
{}
{}
{}
{}
{}
  (sheet_instances
    (path "/" (page "1"))))"#,
        symbol("R1", "10k", "73000000-0000-0000-0000-000000000010", "", 20.0),
        symbol("R2", "10k", "73000000-0000-0000-0000-000000000011", "", 30.0),
        symbol("R3", "10k", "73000000-0000-0000-0000-000000000012", "", 40.0),
        symbol(
            "R4",
            "10k",
            "73000000-0000-0000-0000-000000000013",
            "(dnp yes)",
            50.0
        ),
        symbol(
            "R5",
            "4k7",
            "73000000-0000-0000-0000-000000000014",
            "(in_bom no)",
            60.0
        ),
        symbol("U1", "IC", "73000000-0000-0000-0000-000000000015", "", 70.0),
    )
}

// upstream: determinism.md Strategy 2 semantic test oracles (none)
// parity_status: local-only
// local_kind: local-only-permanent
// divergence: none - this is the ki2-side test oracle for documented
//   upstream C++ non-determinism (see determinism.md), not a port
// local_only_reason: test-side oracle; upstream has no equivalent routine
// replaced_by: none
// remove_when: none

/// BOM equivalence-class comparator (determinism.md Strategy 2, BOM row).
///
/// `rows` are `(sort key, row payload)` pairs in exported order and
/// `compare_keys` is the BOM sort-key comparator (e.g. KiCad's
/// `ValueStringCompare`). Asserts:
/// 1. rows in one equal-sort-key equivalence class (`compare_keys` returns
///    `Equal`) are contiguous - the sort never interleaves two such groups,
/// 2. distinct sort keys appear in strict comparator order (every adjacent
///    class pair compares `Less`, so the whole key sequence is strictly
///    ordered) - strict order between distinct sort keys is part of the
///    semantic contract,
/// 3. for every representative key in `expected_row_groups`, the class's
///    payloads equal the expected list as a sorted multiset: rows within an
///    equal-sort-key equivalence class may appear in any order (upstream
///    orders them by unstable `std::sort` over `EE_RTREE` traversal input),
///    so only membership is asserted there.
pub(crate) fn assert_bom_equivalence_class_order(
    rows: &[(String, String)],
    compare_keys: impl Fn(&str, &str) -> std::cmp::Ordering,
    expected_row_groups: &[(&str, &[&str])],
) {
    use std::cmp::Ordering;

    let mut class_reps: Vec<String> = Vec::new();
    let mut class_payloads: Vec<Vec<&str>> = Vec::new();
    for (key, payload) in rows {
        match class_reps.last() {
            Some(rep) if compare_keys(rep, key) == Ordering::Equal => {
                class_payloads.last_mut().expect("class exists").push(payload);
            }
            _ => {
                assert!(
                    !class_reps
                        .iter()
                        .any(|rep| compare_keys(rep, key) == Ordering::Equal),
                    "equal-sort-key class not contiguous: {key:?} reappears"
                );
                class_reps.push(key.clone());
                class_payloads.push(vec![payload]);
            }
        }
    }

    for pair in class_reps.windows(2) {
        assert_eq!(
            compare_keys(&pair[0], &pair[1]),
            Ordering::Less,
            "distinct sort keys must be strictly ordered: {:?} vs {:?}",
            pair[0],
            pair[1]
        );
    }

    for (representative, expected_payloads) in expected_row_groups {
        let index = class_reps
            .iter()
            .position(|rep| compare_keys(rep, representative) == Ordering::Equal)
            .unwrap_or_else(|| panic!("expected sort key {representative:?} missing from output"));
        let mut payloads = class_payloads[index].clone();
        payloads.sort_unstable();
        let mut wanted: Vec<&str> = expected_payloads.to_vec();
        wanted.sort_unstable();
        assert_eq!(
            payloads, wanted,
            "row multiset within equal-sort-key class {representative:?}"
        );
    }
}

/// One expected ERC finding in the canonical
/// `(code, severity, sheet, position_iu)` space (determinism.md Strategy 2,
/// ERC row). `sheet` is the marker's file name; `None` skips the sheet check.
#[derive(Clone, Copy)]
pub(crate) struct ErcSemanticFinding<'a> {
    pub code: &'a str,
    pub severity: Severity,
    pub sheet: Option<&'a str>,
    pub position_iu: (i32, i32),
}

/// ERC canonical multiset comparator (determinism.md Strategy 2, ERC row).
///
/// Compares the `(code, severity, sheet file name, position_iu)` multiset of
/// `diagnostics` against `expected`:
/// - every actual finding must be expected (no unknown findings),
/// - every expected finding must be present, **except** findings whose sheet
///   and squared position length `x*x + y*y` match a `len2_collision_classes`
///   entry: those sit in a documented upstream `CompareMarkers`
///   non-strict-weak-ordering `std::set` collision class, where native
///   `kicad-cli` drops markers layout-dependently (upstream UB), so only
///   class membership is asserted there.
pub(crate) fn assert_erc_semantic_multiset(
    diagnostics: &[Diagnostic],
    expected: &[ErcSemanticFinding<'_>],
    len2_collision_classes: &[(&str, i64)],
) {
    fn sheet_name(diagnostic: &Diagnostic) -> Option<String> {
        diagnostic
            .path
            .as_ref()
            .and_then(|path| path.file_name().map(|name| name.to_string_lossy().into_owned()))
    }

    let finding_of = |diagnostic: &Diagnostic| -> (String, String, Option<String>, (i32, i32)) {
        (
            diagnostic.code.to_string(),
            format!("{:?}", diagnostic.severity),
            sheet_name(diagnostic),
            // Findings without a marker position carry nothing to compare in
            // the canonical (code, severity, sheet, position_iu) space.
            diagnostic.marker_position_iu.unwrap_or((0, 0)),
        )
    };
    let in_collision_class = |sheet: &Option<String>, position: (i32, i32)| -> bool {
        let len2 = position.0 as i64 * position.0 as i64 + position.1 as i64 * position.1 as i64;
        len2_collision_classes
            .iter()
            .any(|(annotated_sheet, annotated_len2)| {
                *annotated_len2 == len2 && sheet.as_deref() == Some(*annotated_sheet)
            })
    };
    let expected_key =
        |finding: &ErcSemanticFinding<'_>| -> (String, String, Option<String>, (i32, i32)) {
            (
                finding.code.to_string(),
                format!("{:?}", finding.severity),
                finding.sheet.map(str::to_string),
                finding.position_iu,
            )
        };

    let mut actual: Vec<(String, String, Option<String>, (i32, i32))> = diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.marker_position_iu.is_some())
        .map(&finding_of)
        .collect();
    actual.sort();

    let mut expected_keys: Vec<(String, String, Option<String>, (i32, i32))> =
        expected.iter().map(&expected_key).collect();
    expected_keys.sort();

    // No unknown findings outside documented collision classes.
    for actual_finding in &actual {
        if in_collision_class(&actual_finding.2, actual_finding.3) {
            let class_matches = expected.iter().any(|wanted| {
                let key = expected_key(wanted);
                key.0 == actual_finding.0
                    && key.1 == actual_finding.1
                    && key.2 == actual_finding.2
                    && in_collision_class(&actual_finding.2, actual_finding.3)
            });
            assert!(
                class_matches,
                "unexpected finding in CompareMarkers collision class: {actual_finding:?}"
            );
            continue;
        }
        assert!(
            expected_keys.contains(actual_finding),
            "unexpected ERC finding: {actual_finding:?}\nactual: {actual:?}\nexpected: {expected_keys:?}"
        );
    }

    // Every deterministic expected finding is present; collision-class
    // findings may be dropped by upstream UB and are only checked as a
    // class membership above.
    let mut remaining_actual = actual.clone();
    for expected_finding in expected {
        let key = expected_key(expected_finding);
        if in_collision_class(&key.2, key.3) {
            continue;
        }
        let position = remaining_actual
            .iter()
            .position(|actual_finding| actual_finding == &key)
            .unwrap_or_else(|| {
                panic!(
                    "missing ERC finding {key:?}\nactual: {actual:?}\nexpected: {expected_keys:?}"
                )
            });
        remaining_actual.remove(position);
    }
}
