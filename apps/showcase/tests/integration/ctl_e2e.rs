//! `<showcase> ctl` 单二进制自托管与 `mcp` stdio 桥接端到端集成测试。

use std::io::Write;
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;

fn showcase_bin() -> &'static str {
    env!("CARGO_BIN_EXE_showcase")
}

#[test]
fn showcase_ctl_help_exits_without_window_or_gpu() {
    let output = Command::new(showcase_bin())
        .args(["ctl", "--help"])
        .output()
        .expect("run showcase ctl --help");
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("usage: <app> ctl"));
}

#[test]
fn showcase_headless_smoke_exits_zero() {
    let output = Command::new(showcase_bin())
        .args(["--headless-smoke"])
        .output()
        .expect("run showcase --headless-smoke");
    assert!(
        output.status.success(),
        "showcase --headless-smoke failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn showcase_headless_ctl_and_stdio_mcp_end_to_end() {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let runtime_dir =
        std::env::temp_dir().join(format!("showcase-ctl-e2e-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&runtime_dir).expect("create temp runtime dir");

    let mut child = Command::new(showcase_bin())
        .args(["--headless", "--ctl"])
        .env("UNBOUND_RUNTIME_DIR", &runtime_dir)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn showcase --headless --ctl");

    let instances_dir = runtime_dir.join("instances");
    let manifest_found = (0..100).any(|_| {
        if let Ok(entries) = std::fs::read_dir(&instances_dir) {
            if entries.flatten().any(|e| {
                e.path()
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("showcase-") && n.ends_with(".json"))
            }) {
                return true;
            }
        }
        std::thread::sleep(Duration::from_millis(50));
        false
    });

    if !manifest_found {
        let _ = child.kill();
        let _ = child.wait();
        let _ = std::fs::remove_dir_all(&runtime_dir);
        panic!("showcase --headless --ctl did not write discovery manifest");
    }

    let pid_str = child.id().to_string();

    // 1. <showcase> ctl status --json
    let st_out = Command::new(showcase_bin())
        .args(["ctl", "--pid", &pid_str, "--json", "status"])
        .env("UNBOUND_RUNTIME_DIR", &runtime_dir)
        .output()
        .expect("run showcase ctl status");
    assert!(
        st_out.status.success(),
        "ctl status failed: {}",
        String::from_utf8_lossy(&st_out.stderr)
    );
    let st_json: Value = serde_json::from_slice(&st_out.stdout).expect("parse status json");
    assert_eq!(st_json["appName"], "showcase");
    assert_eq!(st_json["headless"], true);

    // 2. <showcase> ctl tree --json
    let tree_out = Command::new(showcase_bin())
        .args(["ctl", "--pid", &pid_str, "--json", "tree"])
        .env("UNBOUND_RUNTIME_DIR", &runtime_dir)
        .output()
        .expect("run showcase ctl tree");
    assert!(tree_out.status.success());
    let tree_json: Value = serde_json::from_slice(&tree_out.stdout).expect("parse tree json");
    assert!(tree_json["nodes"].as_array().is_some_and(|n| !n.is_empty()));

    // 3. <showcase> ctl cmd list
    let cmd_out = Command::new(showcase_bin())
        .args(["ctl", "--pid", &pid_str, "--json", "cmd", "list"])
        .env("UNBOUND_RUNTIME_DIR", &runtime_dir)
        .output()
        .expect("run showcase ctl cmd list");
    assert!(cmd_out.status.success());

    // 4. <showcase> ctl ext app.info
    let ext_out = Command::new(showcase_bin())
        .args(["ctl", "--pid", &pid_str, "ext", "app.info"])
        .env("UNBOUND_RUNTIME_DIR", &runtime_dir)
        .output()
        .expect("run showcase ctl ext app.info");
    assert!(ext_out.status.success());
    let ext_json: Value = serde_json::from_slice(&ext_out.stdout).expect("parse ext json");
    assert_eq!(ext_json["result"]["app"], "showcase");

    // 5. <showcase> ctl mcp (stdio JSON-RPC 桥接端到端)
    let mut mcp = Command::new(showcase_bin())
        .args(["ctl", "--pid", &pid_str, "mcp"])
        .env("UNBOUND_RUNTIME_DIR", &runtime_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn showcase ctl mcp");

    {
        let stdin = mcp.stdin.as_mut().expect("mcp stdin");
        writeln!(
            stdin,
            r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{}}}}"#
        )
        .expect("write init");
        writeln!(
            stdin,
            r#"{{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{{"name":"get_tree","arguments":{{}}}}}}"#
        )
        .expect("write get_tree");
    }
    let mcp_out = mcp.wait_with_output().expect("wait mcp");
    assert!(
        mcp_out.status.success(),
        "ctl mcp failed: {}",
        String::from_utf8_lossy(&mcp_out.stderr)
    );
    let mcp_stdout = String::from_utf8_lossy(&mcp_out.stdout);
    let lines: Vec<&str> = mcp_stdout
        .lines()
        .filter(|l| !l.trim().is_empty())
        .collect();
    assert_eq!(lines.len(), 2);
    let init_resp: Value = serde_json::from_str(lines[0]).expect("init resp");
    assert!(init_resp["result"]["protocolVersion"].is_string());
    let call_resp: Value = serde_json::from_str(lines[1]).expect("call resp");
    assert!(call_resp["result"]["content"][0]["text"].is_string());

    let _ = child.kill();
    let _ = child.wait();
    let _ = std::fs::remove_dir_all(&runtime_dir);
}
