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
