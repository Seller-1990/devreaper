use chrono::Utc;
use devreaper::cleaner::QuarantineStore;
use devreaper::domain::{CleanItem, CleanTargetKind};
use std::{fs, path::Path};
use tempfile::tempdir;

fn sample(dir: &Path, name: &str) -> CleanItem {
    let path = dir.join(name);
    fs::write(&path, name).unwrap();
    CleanItem {
        id: "id123456".into(),
        name: name.into(),
        kind: CleanTargetKind::Tmp,
        path,
        reason: "test".into(),
        needs_dep_backup: false,
        size_bytes: name.len() as u64,
    }
}

#[test]
fn offline_payload_is_recoverable_and_never_counted_as_freed() {
    let home = tempdir().unwrap();
    let store = QuarantineStore::new(home.path().join("vault"));
    let item = sample(home.path(), "original");
    let q = store.quarantine_item(&item, 12, Utc::now()).unwrap();
    let offline = home.path().join("offline");
    fs::rename(&q.payload_path, &offline).unwrap();
    assert!(store.list_items().is_empty());
    assert!(store.restore_item(&q.id, false).is_err());
    assert!(store.purge_one(&q.id, "test", false).is_err());
    assert_eq!(store.purge_all(false).freed_bytes, 0);
    fs::rename(offline, &q.payload_path).unwrap();
    assert_eq!(store.list_items().len(), 1);
    store.restore_item(&q.id, false).unwrap();
    assert_eq!(fs::read_to_string(&item.path).unwrap(), "original");
}

#[test]
fn resolving_quarantine_records_requires_a_unique_nonempty_match() {
    let dir = tempdir().unwrap();
    let store = QuarantineStore::new(dir.path().join("vault"));
    let now = Utc::now();
    let first = store
        .quarantine_item(&sample(dir.path(), "one"), 12, now)
        .unwrap();
    assert!(store.resolve_item("").is_err());
    assert_eq!(store.resolve_item(&first.id[..10]).unwrap().id, first.id);
    store
        .quarantine_item(&sample(dir.path(), "two"), 12, now)
        .unwrap();
    assert!(store.resolve_item(&first.id[..10]).is_err());
    assert_eq!(store.resolve_item(&first.id).unwrap().name, "one");
    assert_eq!(store.list_items().len(), 2);
}

#[test]
fn invalid_expiry_cannot_move_a_file_without_a_record() {
    let dir = tempdir().unwrap();
    let store = QuarantineStore::new(dir.path().join("vault"));
    let item = sample(dir.path(), "original");
    assert!(store.quarantine_item(&item, u64::MAX, Utc::now()).is_err());
    assert_eq!(fs::read_to_string(&item.path).unwrap(), "original");
    assert!(store.list_items().is_empty());
}

#[test]
fn purge_refuses_inventory_changes_and_removes_only_the_confirmed_list() {
    let home = tempdir().unwrap();
    let store = QuarantineStore::new(home.path().join("vault"));
    let now = Utc::now();
    let a = store
        .quarantine_item(&sample(home.path(), "one"), 12, now)
        .unwrap();
    let b = store
        .quarantine_item(&sample(home.path(), "two"), 12, now)
        .unwrap();
    let refused = store.purge_confirmed(std::slice::from_ref(&a.id), false);
    assert_eq!(refused.errors.len(), 1);
    assert_eq!(refused.freed_bytes, 0);
    assert!(a.payload_path.exists() && b.payload_path.exists());
    let result = store.purge_confirmed(&[b.id, a.id], false);
    assert_eq!(result.purged_count, 2);
    assert_eq!(result.freed_bytes, 6);
}

#[test]
fn vault_api_lists_every_item_and_rejects_unreviewed_purge_requests() {
    use devreaper::{mcp::McpServer, session::SessionStore};
    use serde_json::json;
    let home = tempdir().unwrap();
    let store = QuarantineStore::new(home.path().join("vault"));
    let now = Utc::now();
    for n in 0..101 {
        store
            .quarantine_item(&sample(home.path(), &format!("item-{n}")), 12, now)
            .unwrap();
    }
    let sessions = SessionStore::new(home.path().join("sessions"));
    let mut server = McpServer::new(sessions, store.clone());
    let view = server.call_tool("get_live_state", &json!({"include_sessions":false}));
    let items = view["structuredContent"]["quarantine_items"]
        .as_array()
        .unwrap();
    assert_eq!(items.len(), 101);
    let ids: Vec<_> = items.iter().map(|item| &item["id"]).collect();
    let entry = json!({"id": ids[0], "volume_key": "wrong-volume"});
    for args in [
        json!({"items":[]}),
        json!({"items":[{"id":ids[0]}]}),
        json!({"items":[entry, entry]}),
        json!({"items":[entry], "id":ids[0]}),
        json!({"items":[entry], "volume_key":"other"}),
        json!({"items":[entry]}),
    ] {
        assert_eq!(
            server.call_tool("restore_quarantine", &args)["isError"],
            true
        );
    }
    for args in [
        json!({"all":true, "confirm_permanent":true}),
        json!({"all":true, "confirm_permanent":true,"expected_ids": &ids[1..]}),
        json!({"id":"", "confirm_permanent":true}),
        json!({"id": &ids[0].as_str().unwrap()[..10], "confirm_permanent":true}),
    ] {
        assert_eq!(server.call_tool("purge_quarantine", &args)["isError"], true);
    }
    assert_eq!(store.list_items().len(), 101);
}

#[test]
fn vault_view_reports_new_occupants_without_overwriting_either_version() {
    use devreaper::{mcp::McpServer, session::SessionStore};
    use serde_json::json;

    let home = tempdir().unwrap();
    let store = QuarantineStore::new(home.path().join("vault"));
    let item = sample(home.path(), "rebuilt");
    let q = store.quarantine_item(&item, 12, Utc::now()).unwrap();
    let mut server = McpServer::new(SessionStore::new(home.path().join("sessions")), store);
    let occupied = |server: &mut McpServer| {
        let view = server.call_tool("get_live_state", &json!({"include_sessions":false}));
        view["structuredContent"]["quarantine_items"][0]["original_occupied"]
            .as_bool()
            .unwrap()
    };
    fs::write(&item.path, b"new").unwrap();
    assert!(occupied(&mut server));
    let blocked = server.call_tool("restore_quarantine", &json!({"id":q.id}));
    assert_eq!(blocked["isError"], true);
    assert_eq!(fs::read(&item.path).unwrap(), b"new");
    assert_eq!(fs::read(&q.payload_path).unwrap(), b"rebuilt");
    fs::rename(&item.path, home.path().join("moved")).unwrap();
    assert!(!occupied(&mut server));
}

#[test]
fn legacy_record_tracks_current_payload_device_and_ignores_reused_id() {
    let home = tempdir().unwrap();
    let root = home.path().join("vault");
    let store = QuarantineStore::new(root.clone());
    let item = sample(home.path(), "remounted");
    let q = store.quarantine_item(&item, 12, Utc::now()).unwrap();
    let old = q.dev_id.wrapping_add(1);
    let mut legacy = q.clone();
    legacy.dev_id = old;
    let record = root.join("records").join(format!("{}.json", q.id));
    fs::write(&record, serde_json::to_vec(&legacy).unwrap()).unwrap();
    assert_eq!(store.list_items()[0].dev_id, q.dev_id);
    assert_eq!(store.purge_emergency(Some(old), 1, false).purged_count, 0);
    assert!(q.payload_path.is_file());

    let mut wrong = serde_json::to_value(&legacy).unwrap();
    wrong["volume_uuid"] = serde_json::json!("other-drive");
    fs::write(&record, serde_json::to_vec(&wrong).unwrap()).unwrap();
    assert!(store.list_items().is_empty());
    assert!(store.purge_one(&q.id, "test", false).is_err());
    assert!(store.restore_item(&q.id, false).is_err());
    assert!(q.payload_path.is_file() && record.is_file());

    fs::write(record, serde_json::to_vec(&legacy).unwrap()).unwrap();
    store.restore_item(&q.id, false).unwrap();
    assert_eq!(fs::read_to_string(&item.path).unwrap(), "remounted");
}
