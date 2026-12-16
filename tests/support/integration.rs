#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};
use std::{env, fs};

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
        .expect("env lock")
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
