use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::process::Command;
use std::thread;

fn cli() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_agent-browser-sessions"));
    command.env_remove("AGENT");
    command
}

#[test]
fn local_operations_work_without_credentials() {
    let skill = cli()
        .arg("skill")
        .env_remove("BROWSER_SESSIONS_TOKEN")
        .output()
        .unwrap();
    assert!(skill.status.success());
    let compact = cli().arg("skill").env("AGENT", " yes ").output().unwrap();
    assert_eq!(skill.stdout, compact.stdout);
    assert!(
        String::from_utf8(skill.stdout)
            .unwrap()
            .contains("npx skills add")
    );
    assert!(
        !cli()
            .args(["skill", "extra"])
            .output()
            .unwrap()
            .status
            .success()
    );
    let watch = cli()
        .args(["watch", "orders"])
        .env("BROWSER_SESSIONS_URL", "https://example.org")
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8(watch.stdout).unwrap().trim(),
        "https://example.org/#/sessions/orders"
    );
    let bad = cli().args(["watch", "../a"]).output().unwrap();
    assert!(!bad.status.success());
    for args in [
        &["--help"][..],
        &["help", "list"][..],
        &["acquire", "-h"][..],
    ] {
        let help = cli().args(args).env("AGENT", "1").output().unwrap();
        assert!(help.status.success());
        assert!(help.stdout.starts_with(b"ALERT: Agents must read"));
    }
}

#[cfg(target_os = "linux")]
#[test]
fn skill_reports_output_failure() {
    use std::fs::OpenOptions;
    let full = OpenOptions::new().write(true).open("/dev/full").unwrap();
    let failed = cli().arg("skill").stdout(full).output().unwrap();
    assert!(!failed.status.success());
}

#[test]
fn lease_actions_send_scoped_headers_and_preserve_server_failures() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let worker = thread::spawn(move || {
        for status in ["200 OK", "409 Conflict"] {
            let (mut socket, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(&mut socket);
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            assert_eq!(line.trim(), "POST /api/sessions/test/action HTTP/1.1");
            let mut headers = String::new();
            loop {
                line.clear();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" {
                    break;
                }
                headers.push_str(&line.to_lowercase());
            }
            assert!(headers.contains("authorization: bearer test-api"));
            assert!(headers.contains("x-session-lease: test-lease"));
            let len: usize = headers
                .lines()
                .find_map(|s| s.strip_prefix("content-length: "))
                .unwrap()
                .parse()
                .unwrap();
            let mut data = vec![0; len];
            reader.read_exact(&mut data).unwrap();
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&data).unwrap(),
                serde_json::json!({"action":"read"})
            );
            let result = if status.starts_with("200") {
                r#"{"text":"visible"}"#
            } else {
                r#"{"error":"lease expired"}"#
            };
            write!(socket, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{result}", result.len()).unwrap();
        }
    });
    let run = || {
        cli()
            .args(["--json", "read", "test"])
            .env("BROWSER_SESSIONS_URL", &base)
            .env("BROWSER_SESSIONS_TOKEN", "test-api")
            .env("BROWSER_SESSIONS_LEASE", "test-lease")
            .env("NO_PROXY", "*")
            .output()
            .unwrap()
    };
    let success = run();
    assert!(success.status.success());
    assert_eq!(success.stdout, b"{\"text\":\"visible\"}\n");
    let conflict = run();
    assert!(!conflict.status.success());
    assert!(
        String::from_utf8(conflict.stderr)
            .unwrap()
            .contains("HTTP 409: lease expired")
    );
    worker.join().unwrap();
}
