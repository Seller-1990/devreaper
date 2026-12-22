//! Exercise the actual CLI and MCP boundary without accessing the user's cache directories.
use devreaper::domain::CacheEntry;
#[cfg(unix)]
use devreaper::scanner::dev_cache::resolve_cache;
#[cfg(unix)]
use serde_json::{Value, json};
use std::fs;
#[cfg(unix)]
use std::io::Write;
use std::path::Path;
use std::process::Command;
#[cfg(unix)]
use std::process::Stdio;
use tempfile::TempDir;

const MIB: usize = 1024 * 1024;

fn fixture(home: &Path, file: &str, mib: usize) {
    let path = home.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, vec![42; mib * MIB]).unwrap();
}

fn binary(home: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_devreaper"));
    for key in [
        "CONDA_EXE",
        "CONDA_PKGS_DIRS",
        "GOMODCACHE",
        "GOPATH",
        "UV_CACHE_DIR",
        "OLLAMA_MODELS",
        "HF_HUB_CACHE",
        "HUGGINGFACE_HUB_CACHE",
        "HF_HOME",
        "MODELSCOPE_CACHE",
        "TORCH_HOME",
        "COLIMA_HOME",
        "PLAYWRIGHT_BROWSERS_PATH",
        "PNPM_HOME",
        "MAVEN_USER_HOME",
        "GRADLE_USER_HOME",
    ] {
        cmd.env_remove(key);
    }
    cmd.env("HOME", home)
        .env("USERPROFILE", home)
        .env("LOCALAPPDATA", home.join("local"))
        .env("APPDATA", home.join("roaming"))
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("XDG_CACHE_HOME", home.join(".cache"))
        .env("CARGO_HOME", home.join(".cargo"))
        .env("GOCACHE", home.join("custom-go"))
        .arg("--lang")
        .arg("en");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let bin = home.join("bin");
        fs::create_dir_all(&bin).unwrap();
        for name in ["go", "conda", "docker", "uv"] {
            let path = bin.join(name);
            fs::write(
                &path,
                r#"#!/bin/sh
case "$*" in
    "env GOCACHE") echo "$GOCACHE"; exit 0 ;;
    "env GOMODCACHE") echo "$HOME/go/pkg/mod"; exit 0 ;;
    "cache dir") echo "$HOME/.cache/uv"; exit 0 ;;
esac
if [ "$1" = system ]; then
    echo "docker probe" >> "$HOME/commands"
    echo '{"Type":"Build Cache","Reclaimable":"90MB","TotalCount":"2"}'
    exit 0
fi
echo "$*|$GOCACHE|$CONDA_PKGS_DIRS" >> "$HOME/commands"
"#,
            )
            .unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
        }
        cmd.env("PATH", bin);
    }
    cmd
}

fn list(home: &Path, filter: &str) -> Vec<CacheEntry> {
    let output = binary(home)
        .args(["cache", "list", "--filter", filter, "--json"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn shared_repositories_are_measured_without_offering_a_clean_command() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    for relative in [
        ".cargo/registry/cache/index/sample.crate",
        ".cargo/registry/src/index/pkg/lib.rs",
        ".cargo/registry/index/index/config.json",
        ".cargo/git/db/lib/objects/pack/data.pack",
        ".cargo/git/checkouts/lib/raw/source.rs",
        ".m2/repository/group/lib.jar",
        ".gradle/caches/modules-2/data.bin",
    ] {
        fixture(home, relative, 11);
    }
    let rows = list(home, "read-only");
    assert_eq!(rows.len(), 7, "{rows:?}");
    assert!(rows.iter().all(|c| c.in_inventory()
        && !c.is_cleanable()
        && c.clean_cmd.is_none()
        && c.cleanable_bytes == 0
        && c.size_bytes > 0));
    assert!(list(home, "cleanable").is_empty());
    assert_eq!(list(home, "all").len(), rows.len());
    let run = binary(home)
        .args(["cache", "clean", &rows[0].id])
        .output()
        .unwrap();
    assert!(!run.status.success());
    assert!(!home.join("commands").exists());
    assert!(rows.iter().all(|c| c.path.exists()));
}

#[test]
fn models_runtimes_and_container_disks_are_excluded_without_docker_probe() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    for dir in [
        ".ollama/models",
        ".lmstudio/models",
        ".cache/modelscope/hub",
        ".cache/torch",
        ".cache/codex-runtimes",
        ".colima/_lima/default",
        ".cache/huggingface/hub",
        ".cargo/registry/src",
        ".cargo/git",
        "Downloads",
        ".Trash",
        ".cache/unrelated-app",
    ] {
        fixture(home, &format!("{dir}/data"), 11);
    }
    fixture(home, ".cargo/registry/cache/small", 1);
    for filter in ["all", "cleanable", "read-only", "ai-container"] {
        let rows = list(home, filter);
        assert!(rows.iter().all(|c| !c.path.starts_with(home)), "{rows:?}");
        assert!(rows.iter().all(|c| c.is_cleanable()));
    }
    assert!(!home.join("commands").exists());
}

#[cfg(unix)]
#[test]
fn locked_uv_and_ineligible_conda_packages_are_excluded() {
    use std::os::fd::AsRawFd;
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    fixture(home, ".cache/uv/blob", 11);
    fixture(home, "miniconda3/pkgs/unpacked/lib", 12);
    fixture(home, "miniconda3/pkgs/small.conda", 1);
    let lock = fs::File::create(home.join(".cache/uv/.lock")).unwrap();
    // SAFETY: the file remains open until the lock is released below.
    assert_eq!(unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_SH) }, 0);
    assert!(!list(home, "all").iter().any(|c| c.path.starts_with(home)));
    drop(lock);
    let caches = list(home, "all");
    assert!(caches.iter().any(|c| c.path == home.join(".cache/uv")));
    assert!(!home.join("commands").exists());
}

#[cfg(unix)]
#[test]
fn official_commands_are_scoped_and_ambiguous_go_never_runs() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    fixture(home, "custom-go/ab/build", 11);
    fixture(home, "go/pkg/mod/cache/zip", 11);
    fixture(home, "miniconda3/pkgs/unpacked/lib", 11);
    fixture(home, "miniconda3/pkgs/test.conda", 10);
    fixture(home, "miniconda3/pkgs/test.tar.bz2", 1);
    let caches = list(home, "cleanable");
    let conda = caches
        .iter()
        .find(|c| c.path == home.join("miniconda3/pkgs"))
        .unwrap();
    assert_eq!(conda.cleanable_bytes, 11 * MIB as u64);
    assert_eq!(conda.size_bytes, conda.cleanable_bytes);
    assert_eq!(conda.file_count, 2);
    assert_eq!(
        resolve_cache(&caches, "go-mod").unwrap().clean_hint,
        "go clean -modcache"
    );
    let run = |key| binary(home).args(["cache", "clean", key]).output().unwrap();
    assert!(!run("go").status.success());
    assert!(!run("docker build").status.success());
    assert!(!run("docker images").status.success());
    assert!(!home.join("commands").exists());
    assert!(run("go-build").status.success());
    assert!(run(&conda.id).status.success());
    let calls = fs::read_to_string(home.join("commands")).unwrap();
    let build = home.join("custom-go");
    let pkgs = home.join("miniconda3/pkgs");
    assert_eq!(
        calls,
        format!(
            "clean -cache|{}|\nclean --tarballs --yes|{}|{}\n",
            build.display(),
            build.display(),
            pkgs.display()
        )
    );
}

#[cfg(unix)]
#[test]
fn mcp_counts_only_cleanable_caches_and_refuses_old_model_and_docker_targets() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    fixture(home, ".ollama/models/blob", 11);
    fixture(home, ".colima/default/disk", 12);
    fixture(home, "custom-go/ff/obj", 11);
    let id = devreaper::domain::stable_path_id(&home.join(".ollama/models"));
    let old_docker_id = devreaper::domain::stable_path_id(Path::new("docker://build-cache"));
    let mut child = binary(home)
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    for (name, args) in [
        ("scan_host", json!({"scope":"caches", "limit":50})),
        ("clean_cache_safe", json!({"name":"ollama"})),
        ("clean_cache", json!({"id":id})),
        ("clean_cache", json!({"id":old_docker_id})),
        ("clean_cache_safe", json!({"name":"Docker build"})),
        (
            "scan_host",
            json!({"scope":"caches", "cache_filter":"read-only", "limit":1}),
        ),
    ] {
        writeln!(
            input,
            "{}",
            json!({"jsonrpc":"2.0","id":name,"method":"tools/call",
            "params":{"name":name,"arguments":args}})
        )
        .unwrap();
    }
    drop(input);
    let result = child.wait_with_output().unwrap();
    let replies: Vec<Value> = std::str::from_utf8(&result.stdout)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    let data = &replies[0]["result"]["structuredContent"];
    let caches = data["caches"].as_array().unwrap();
    assert_eq!(caches.len(), 1);
    assert_eq!(caches[0]["category"], "development");
    assert_eq!(caches[0]["cleanable"], true);
    assert_eq!(caches[0]["clean_hint"], "go clean -cache");
    assert_eq!(data["cache_total_bytes"], caches[0]["cleanable_bytes"]);
    assert_eq!(data["cache_cleanable_bytes"], data["cache_total_bytes"]);
    let filtered = &replies[5]["result"]["structuredContent"];
    assert_eq!(filtered["caches"], json!([]));
    assert_eq!(filtered["cache_total_bytes"], 0);
    for reply in &replies[1..5] {
        assert_eq!(reply["result"]["isError"], true);
    }
    assert!(home.join(".ollama/models/blob").is_file());
    assert!(!home.join("commands").exists());
}

#[cfg(unix)]
#[test]
fn aliases_sparse_images_and_overlapping_roots_do_not_inflate_usage() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    fixture(home, ".colima/profile/disk", 12);
    fs::File::create(home.join(".colima/profile/sparse"))
        .unwrap()
        .set_len(1 << 38)
        .unwrap();
    fixture(home, "private/models/blob", 14);
    std::os::unix::fs::symlink(home.join("private/models"), home.join(".cache-models")).unwrap();
    let output = binary(home)
        .env("GOCACHE", home.join(".colima/profile"))
        .env("TORCH_HOME", home.join(".cache-models"))
        .env("OLLAMA_MODELS", home.join(".colima"))
        .args(["cache", "list", "--json"])
        .output()
        .unwrap();
    let caches: Vec<CacheEntry> = serde_json::from_slice(&output.stdout).unwrap();
    let local: Vec<_> = caches.iter().filter(|c| c.path.starts_with(home)).collect();
    assert!(local.is_empty());
    assert!(!home.join("commands").exists());
}

#[cfg(target_os = "macos")]
#[test]
fn macos_omits_orbstack_docker_and_read_only_caches() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    let dirs = [
        "Library/Group Containers/HUAQ24HBR6.dev.orbstack/data",
        "Library/Containers/com.docker.docker/Data/vms",
        "Library/Developer/Xcode/DerivedData",
        "Library/Caches/org.swift.swiftpm",
        "Library/Caches/ms-playwright",
        "Library/Caches/Codex",
        "Library/Caches/@deepseek-aidsh-desktop-updater",
    ];
    for dir in dirs {
        fixture(home, &format!("{dir}/test"), 11);
    }
    fixture(home, "Library/Group Containers/other/private", 12);
    fixture(home, "Library/Caches/other/private", 12);
    let caches = list(home, "all");
    assert!(!caches.iter().any(|c| c.path.starts_with(home)));
    let result = binary(home)
        .env("GOCACHE", home.join(dirs[0]))
        .args(["cache", "list", "--json"])
        .output()
        .unwrap();
    let caches: Vec<CacheEntry> = serde_json::from_slice(&result.stdout).unwrap();
    assert!(!caches.iter().any(|c| c.path.starts_with(home)));
    assert!(!home.join("commands").exists());
}

#[cfg(unix)]
fn fake_tool(home: &Path, tool: &str, script: &str) {
    use std::os::unix::fs::PermissionsExt;
    let bin = home.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let path = bin.join(tool);
    fs::write(&path, format!("#!/bin/sh\nset -eu\n{script}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

#[cfg(unix)]
#[test]
fn pnpm_uses_only_the_active_version_and_reports_net_change() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    fixture(home, "Library/pnpm/store/v11/other", 12);
    fake_tool(
        home,
        "pnpm",
        r#"
case "$*" in
    "store path") echo "$HOME/alternate/v3" ;;
    "store prune")
        if [ -f "$HOME/remove-fixture" ]; then
            : > "$HOME/alternate/v3/unused"
        fi ;;
    *) exit 42 ;;
esac"#,
    );
    assert!(
        !list(home, "all")
            .iter()
            .any(|c| c.clean_hint == "pnpm store prune")
    );
    fixture(home, "alternate/v3/used", 11);
    fixture(home, "alternate/v3/unused", 2);
    let rows = list(home, "all");
    let cache = resolve_cache(&rows, "pnpm").unwrap();
    assert_eq!(cache.path, home.join("alternate/v3"));
    assert_eq!(cache.size_bytes, 13 * MIB as u64);
    assert_eq!(cache.cleanable_bytes, 0);
    assert_eq!(cache.disk_bytes(), 0);
    let clean = || {
        let out = binary(home)
            .args(["cache", "clean", "pnpm", "--json"])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    let zero = clean();
    assert_eq!(zero["freed_bytes"], 0);
    assert_eq!(zero["before_bytes"], zero["after_bytes"]);
    assert!(zero["message"].as_str().unwrap().contains("unreferenced"));
    fs::write(home.join("remove-fixture"), "").unwrap();
    let partial = clean();
    assert_eq!(partial["before_bytes"], 13 * MIB);
    assert_eq!(partial["after_bytes"], 11 * MIB);
    assert_eq!(partial["freed_bytes"], 2 * MIB);
    assert_eq!(
        fs::metadata(home.join("Library/pnpm/store/v11/other"))
            .unwrap()
            .len(),
        12 * MIB as u64
    );
}

#[cfg(unix)]
#[test]
fn pnpm_fails_closed_on_bad_output_and_store_changes() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    fixture(home, "Library/pnpm/store/v3/file", 11);
    for query in [
        "exit 1",
        "echo relative/v3",
        "echo $HOME/Library/pnpm/store",
        "echo warning; echo $HOME/Library/pnpm/store/v3",
    ] {
        fake_tool(home, "pnpm", query);
        assert!(
            !list(home, "all")
                .iter()
                .any(|c| c.clean_hint == "pnpm store prune")
        );
    }
    fake_tool(
        home,
        "pnpm",
        r#"
if [ "$*" = "store path" ]; then
    if [ -f "$HOME/seen" ]; then echo "$HOME/Library/pnpm/store/v11"
    else echo "$HOME/Library/pnpm/store/v3"; echo yes > "$HOME/seen"; fi
else echo unsafe > "$HOME/pruned"; fi"#,
    );
    let out = binary(home)
        .args(["cache", "clean", "pnpm"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(home.join("seen").exists());
    assert!(!home.join("pruned").exists());
}

#[cfg(unix)]
#[test]
fn scoped_inventory_excludes_unrelated_data_and_separates_manual_prunes() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    for (tool, args, path) in [
        ("npm", "config get cache", "node"),
        ("pip3", "cache dir", "pip"),
        ("yarn", "cache dir", "yarn/v6"),
        ("bun", "pm cache", "bun"),
        ("brew", "--cache", "brew"),
    ] {
        fake_tool(
            home,
            tool,
            &format!(
                r#"[ "$*" = "{args}" ] || exit 42
echo "$HOME/{path}""#
            ),
        );
    }
    for f in [
        "node/_logs/log",
        "node/_npx/bin",
        ".npm/_cacache/inactive",
        "pip/selfcheck/info",
        "pip/wheels/a/info.json",
        "custom-go/fuzz/data",
        "yarn/v5/old",
    ] {
        fixture(home, f, 12);
    }
    assert!(list(home, "all").is_empty());
    for f in [
        "node/_cacache/blob",
        "pip/http/blob",
        "yarn/v6/blob",
        "bun/blob",
        "brew/download",
        ".cache/uv/blob",
        "custom-go/ab/object",
        "go/pkg/mod/expanded/file",
    ] {
        fixture(home, f, 11);
    }
    fixture(home, "go/pkg/mod/cache/download/file", 1);
    fixture(home, "pip/wheels/a/app-1.whl", 1);
    let rows = list(home, "all");
    assert_eq!(rows.len(), 8, "{rows:?}");
    for (key, mib) in [
        ("npm", 11),
        ("pip", 12),
        ("go-build", 11),
        ("go-mod", 12),
        ("uv", 0),
        ("brew", 0),
        ("yarn", 11),
        ("bun", 11),
    ] {
        let entry = resolve_cache(&rows, key).unwrap();
        assert_eq!(entry.disk_bytes(), (mib * MIB) as u64, "{key}");
    }
    assert_eq!(
        resolve_cache(&rows, "npm").unwrap().path,
        home.join("node/_cacache")
    );
    assert_eq!(
        resolve_cache(&rows, "go-mod").unwrap().path,
        home.join("go/pkg/mod")
    );
}

#[cfg(unix)]
#[test]
fn legacy_pip_and_external_hardlinks_cannot_inflate_the_estimate() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    fixture(home, "pip/http-v2/blob", 15);
    fixture(home, "pip/http/linked", 12);
    fixture(home, "pip/http/in-cache", 11);
    fs::hard_link(home.join("pip/http/linked"), home.join("still-in-use")).unwrap();
    fs::hard_link(
        home.join("pip/http/in-cache"),
        home.join("pip/http/duplicate"),
    )
    .unwrap();
    fake_tool(
        home,
        "pip3",
        r#"
case "$*" in
    "cache dir") echo "$HOME/pip";;
    "cache info") if [ -f "$HOME/new" ]; then echo "$HOME/pip/http-v2"; else echo "$HOME/pip/http"; fi;;
    *) exit 1;;
esac"#,
    );
    let estimate = || {
        resolve_cache(&list(home, "all"), "pip")
            .unwrap()
            .disk_bytes()
    };
    assert_eq!(estimate(), 11 * MIB as u64);
    fs::write(home.join("new"), "").unwrap();
    assert_eq!(estimate(), 26 * MIB as u64);
}

#[cfg(unix)]
#[test]
fn app_and_model_measure_the_same_scope_and_do_not_reuse_stale_previews() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    fixture(home, "node/_cacache/content/keep", 11);
    fixture(home, "node/_cacache/content/remove", 2);
    fixture(home, "node/_npx/data", 12);
    fixture(home, ".cache/uv/data", 17);
    fake_tool(
        home,
        "npm",
        r#"
case "$*" in
    "config get cache") echo "$HOME/node";;
    "cache clean --force")
        [ "$npm_config_cache" = "$HOME/node" ] || exit 42
        : > "$HOME/node/_cacache/content/remove";;
    *) exit 1;;
esac"#,
    );
    let mut child = binary(home)
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let id = devreaper::domain::stable_path_id(&home.join("node/_cacache"));
    for (name, args) in [
        ("scan_host", json!({"scope":"caches"})),
        ("clean_cache", json!({"id":id})),
        ("scan_host", json!({"scope":"caches"})),
        ("clean_cache_safe", json!({"name":"npm"})),
    ] {
        writeln!(
            input,
            "{}",
            json!({"jsonrpc":"2.0","id":name,"method":"tools/call",
            "params":{"name":name,"arguments":args}})
        )
        .unwrap();
    }
    drop(input);
    let result = child.wait_with_output().unwrap();
    let data: Vec<Value> = std::str::from_utf8(&result.stdout)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str::<Value>(s).unwrap()["result"]["structuredContent"].take())
        .collect();
    assert_eq!(data[0]["cache_total_bytes"], 13 * MIB);
    // The 17 MiB uv cache is included in occupancy, but has no reliable estimate.
    assert_eq!(data[0]["cache_occupied_bytes"], 30 * MIB);
    assert_eq!(data[0]["cache_cleanable_bytes"], 13 * MIB);
    assert_eq!(data[1]["before_bytes"], 13 * MIB);
    assert_eq!(data[1]["after_bytes"], 11 * MIB);
    assert_eq!(data[1]["freed_bytes"], 2 * MIB);
    assert_eq!(data[2]["cache_total_bytes"], 11 * MIB);
    assert_eq!(data[2]["cache_occupied_bytes"], 28 * MIB);
    assert_eq!(data[2]["cache_cleanable_bytes"], 11 * MIB);
    assert_eq!(data[3]["before_bytes"], 11 * MIB);
    assert_eq!(data[3]["after_bytes"], 11 * MIB);
    assert_eq!(data[3]["freed_bytes"], 0);
    assert!(data[3]["message"].as_str().unwrap().contains("0 B"));
    assert_eq!(
        fs::metadata(home.join("node/_npx/data")).unwrap().len(),
        12 * MIB as u64
    );
}
