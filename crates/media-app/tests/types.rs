//! Writes the interface's TypeScript types.

use std::{fs, path::Path};

use media_app::api::{AppError, AppEvent, Command, Reply};
use tempfile::TempDir;
use ts_rs::{Config, TS};

#[test]
fn generated_types_have_no_bigint() {
    let config = Config::from_env();
    let folder = Path::new(config.out_dir());
    assert!(
        folder.ends_with("generated"),
        ".cargo/config.toml sets this"
    );
    // Written elsewhere first, because an old file would be added to, not replaced.
    let fresh = TempDir::new().unwrap();
    let config = Config::from_env().with_out_dir(fresh.path());
    Command::export_all(&config).unwrap();
    Reply::export_all(&config).unwrap();
    AppEvent::export_all(&config).unwrap();
    AppError::export_all(&config).unwrap();
    let files: Vec<_> = fs::read_dir(fresh.path()).unwrap().flatten().collect();
    assert_eq!(files.len(), 1, "every type belongs in api.ts: {files:?}");
    let types = fs::read_to_string(fresh.path().join("api.ts")).unwrap();
    assert!(!types.contains("bigint") && types.contains("export type Command"));
    fs::create_dir_all(folder).unwrap();
    fs::write(folder.join("api.ts"), types).unwrap();
}
