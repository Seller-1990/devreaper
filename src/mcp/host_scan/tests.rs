use super::*;

#[test]
fn monitor_snapshot_checks_age_locale_settings_and_writes() {
    let mut server = McpServer::default_server();
    let mut cfg = Config::load();
    server.monitor_scan = Some(MonitorScan {
        finished: Instant::now(),
        lang: Lang::En,
        scan: cfg.scan.clone(),
        tmp: cfg.tmp.clone(),
        view: HostScanView {
            volumes: mounted_volumes(),
            scanned_at: "original".to_string(),
            ..Default::default()
        },
    });
    let args = json!({ "prefer_snapshot": true, "locale": "en" });
    let first = server.call_tool("get_host_scan", &args);
    assert_eq!(first["structuredContent"]["scanned_at"], "original");
    assert!(first["structuredContent"].get("refresh_required").is_none());

    let snapshot = server.monitor_scan.as_mut().unwrap();
    let mounted = snapshot.view.volumes.clone();
    snapshot
        .view
        .volumes
        .insert(PathBuf::from("/test-offline-volume"), "disconnected".into());
    assert!(snapshot.preview(&cfg, Lang::En).is_none());
    snapshot.view.volumes = mounted;
    assert!(snapshot.preview(&cfg, Lang::ZhCn).is_none());
    cfg.scan.scan_home_wide = !cfg.scan.scan_home_wide;
    assert!(snapshot.preview(&cfg, Lang::En).is_none());
    cfg.scan = snapshot.scan.clone();
    cfg.tmp.watch_private_tmp = !cfg.tmp.watch_private_tmp;
    assert!(snapshot.preview(&cfg, Lang::En).is_none());

    snapshot.finished -= MonitorScan::REUSE_FOR;
    let preview = server.call_tool("get_host_scan", &args);
    assert_eq!(preview["structuredContent"]["refresh_required"], true);
    assert_eq!(preview["structuredContent"]["scanned_at"], "original");
    // Missing path rejects the request before touching any files.
    server.call_tool("quarantine_env", &json!({}));
    assert!(server.monitor_scan.is_none());
}

#[test]
fn scan_processes_expose_only_pid_and_name() {
    let hit = ProcessHit {
        pid: 123,
        name: "cargo".into(),
        cmd: "cargo --token secret".into(),
        paused: false,
        rss_bytes: 4096,
    };
    assert_eq!(
        json!(scan_processes(&[hit])),
        json!([{"pid":123,"name":"cargo"}])
    );
}
