use chrono::Utc;
use devreaper::cleaner::{ArchiveCreateOptions, ArchiveStore};
use std::{fs, path::PathBuf};
use tempfile::tempdir;

fn options(source: PathBuf, output: PathBuf) -> ArchiveCreateOptions {
    ArchiveCreateOptions {
        name: "run".to_string(),
        sources: vec![source],
        out_dir: Some(output),
        summary_markdown: None,
        note: String::new(),
        max_copy_bytes: 64,
        max_total_copy_bytes: 64,
        extra_extensions: vec![],
    }
}

#[test]
fn archive_cannot_be_reaped_alongside_its_source() {
    let dir = tempdir().unwrap();
    let store = ArchiveStore::new(dir.path().join("archives"));
    let src = dir.path().join("run");
    fs::create_dir(&src).unwrap();
    fs::write(src.join("data.csv"), b"keep me").unwrap();
    let nested = src.join("folder").join("backup");
    assert!(
        store
            .create_archive(options(src.clone(), nested.clone()), Utc::now())
            .is_err()
    );
    assert!(!nested.exists());
    let mut overlapping = options(src.clone(), dir.path().join("outside"));
    overlapping.sources.push(src.join("data.csv"));
    assert!(store.create_archive(overlapping, Utc::now()).is_err());
    assert_eq!(fs::read(src.join("data.csv")).unwrap(), b"keep me");
}

#[test]
fn index_write_failure_stops_archive_before_reap() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("archives");
    fs::create_dir(&root).unwrap();
    fs::write(root.join(".index"), b"not a directory").unwrap();
    let store = ArchiveStore::new(root);
    let source = dir.path().join("metrics.csv");
    fs::write(&source, b"original").unwrap();
    assert!(
        store
            .create_archive(options(source.clone(), dir.path().join("out")), Utc::now())
            .is_err()
    );
    assert_eq!(fs::read(source).unwrap(), b"original");
}

#[test]
fn console_archive_keeps_sources_and_includes_older_records_in_search() {
    use devreaper::{cleaner::QuarantineStore, mcp::McpServer, session::SessionStore};
    use serde_json::json;

    let dir = tempdir().unwrap();
    let archives = dir.path().join("archives");
    let src = dir.path().join("experiment");
    fs::create_dir(&src).unwrap();
    fs::write(src.join("data.csv"), b"123").unwrap();
    fs::write(src.join("raw.bin"), b"raw").unwrap();
    let mut server = McpServer::new(
        SessionStore::new(dir.path().join("sessions")),
        QuarantineStore::new(dir.path().join("vault")),
    )
    .with_archive_store(ArchiveStore::new(archives.clone()));

    let created = server.call_tool(
        "archive_create",
        &json!({"name":"sample", "from":[src], "preview_reap":false}),
    );
    let saved = &created["structuredContent"];
    assert_eq!(saved["preserved_count"], 1);
    assert_eq!(saved["source_file_count"], 2);
    assert_eq!(saved["reap_preview_count"], 0);
    assert!(saved["confirm_token"].is_null());
    assert_eq!(fs::read(src.join("data.csv")).unwrap(), b"123");
    assert_eq!(fs::read(src.join("raw.bin")).unwrap(), b"raw");
    let result = server.call_tool("archive_search", &json!({"id":saved["id"]}));
    let mut manifest = result["structuredContent"]["manifest"].clone();
    assert_eq!(manifest["preserved_files"].as_array().unwrap().len(), 1);

    // A long archive history used to lose entries past the first 30.
    for n in 0..30 {
        let path = archives.join(format!("archive-{n}"));
        fs::create_dir(&path).unwrap();
        manifest["id"] = json!(format!("archive-{n}"));
        manifest["archive_dir"] = json!(path);
        fs::write(
            path.join("manifest.json"),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
    }
    let view = server.call_tool("get_live_state", &json!({"include_sessions":false}));
    let rows = view["structuredContent"]["archives"].as_array().unwrap();
    assert_eq!(rows.len(), 31);
    let original = rows.iter().find(|a| a["id"] == saved["id"]).unwrap();
    assert_eq!(
        original["source_paths"],
        json!([src.canonicalize().unwrap()])
    );
    assert_eq!(original["preserved_count"], 1);
    assert_eq!(original["source_file_count"], 2);
}
