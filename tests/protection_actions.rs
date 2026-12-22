use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};
use tempfile::tempdir;

#[test]
fn repeated_protection_requests_never_reverse_a_rule() {
    let tmp = tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    fs::create_dir(home.join("env")).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_devreaper"))
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    for (id, args) in [
        json!({"kind":"env","target":"~/env","action":"add"}),
        json!({"kind":"env","target":home.join("env"),"action":"add"}),
        json!({"kind":"env","target":"~/env","action":false}),
        json!({"kind":"env","target":"~/env","action":"remove"}),
        json!({"kind":"env","target":"~/env","action":"remove"}),
        json!({"kind":"tmp","target":"com.apple.*","action":"remove"}),
        json!({"kind":"env","target":"~/env"}),
    ]
    .iter()
    .enumerate()
    {
        let request = json!({"jsonrpc":"2.0","id":id,"method":"tools/call",
            "params":{"name":"toggle_protect","arguments":args}});
        writeln!(input, "{request}").unwrap();
    }
    drop(input);
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    let replies: Vec<Value> = std::str::from_utf8(&out.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap()["result"].clone())
        .collect();
    assert_eq!(replies.len(), 7);
    for index in [1, 2, 4, 5] {
        assert_eq!(replies[index]["isError"], true, "case {index}");
    }
    assert_eq!(replies[0]["structuredContent"]["protected"], true);
    assert_eq!(replies[3]["structuredContent"]["protected"], false);
    assert_eq!(replies[6]["structuredContent"]["protected"], true);
}
