use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::process::{Command, Stdio};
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
    let path = "/api/sessions/test/action";
    let read = Some(json!({"action":"read"}));
    let (base, worker) = mock_service([
        (path, read.clone(), true, 200, json!({"text":"visible"})),
        (path, read, true, 409, json!({"error":"lease expired"})),
    ]);
    let run = || {
        scoped_cli(&base)
            .args(["--json", "read", "test"])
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

fn mock_service(
    expectations: impl IntoIterator<Item = (&'static str, Option<Value>, bool, u16, Value)>
    + Send
    + 'static,
) -> (String, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let worker = thread::spawn(move || {
        for (path, body, leased, status, response) in expectations {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(&mut stream);
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let default_method = if body.is_some() { "POST" } else { "GET" };
            let (method, path) = path.split_once(' ').unwrap_or((default_method, path));
            assert_eq!(line.trim(), format!("{method} {path} HTTP/1.1"));
            let mut headers = String::new();
            loop {
                line.clear();
                assert_ne!(reader.read_line(&mut line).unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
                headers.push_str(&line.to_ascii_lowercase());
            }
            assert!(headers.contains("authorization: bearer scoped-test\r\n"));
            assert_eq!(headers.contains("x-session-lease: test-lease\r\n"), leased);
            if let Some(expected) = body {
                let len = headers
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length: "))
                    .unwrap()
                    .parse()
                    .unwrap();
                let mut data = vec![0; len];
                reader.read_exact(&mut data).unwrap();
                assert_eq!(serde_json::from_slice::<Value>(&data).unwrap(), expected);
            }
            let response = if status == 204 {
                String::new()
            } else {
                response.to_string()
            };
            write!(stream, "HTTP/1.1 {status} Test\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}", response.len()).unwrap();
        }
    });
    (base, worker)
}

fn scoped_cli(base: &str) -> Command {
    let mut command = cli();
    command
        .env("BROWSER_SESSIONS_URL", base)
        .env("BROWSER_SESSIONS_TOKEN", "scoped-test")
        .env("BROWSER_SESSIONS_LEASE", "test-lease")
        .env("NO_PROXY", "*");
    command
}

#[test]
fn cli_profiles_and_account_checks_preserve_the_service_contract() {
    const SITE: &str = "https://example.org/orders";
    const MARKER: &str = "#sign-out";
    const ID: &str = "orders";
    let profile = json!({"id":ID,"label":"Orders\nTest","status":"idle"});
    let (base, worker) = mock_service([
        ("/api/sessions", None, false, 200, json!([])),
        ("/api/sessions", None, false, 200, json!([profile])),
        ("/api/sessions/orders", None, false, 200, profile.clone()),
        (
            "/api/sessions",
            Some(
                json!({"id":ID,"label":"Orders","url":SITE,"refresh_seconds":900,"ready_selector":MARKER}),
            ),
            false,
            201,
            profile,
        ),
        (
            "/api/provision",
            Some(json!({"id":ID,"label":"Orders","url":SITE})),
            false,
            201,
            json!({"sign_in_url":"https://sessions.example.org/sign-in/orders"}),
        ),
        (
            "/api/sessions/orders/acquire",
            Some(json!({})),
            false,
            200,
            json!({"lease_id":"test-lease"}),
        ),
        (
            "/api/sessions/orders/renew",
            Some(json!({})),
            true,
            200,
            json!({"lease_id":"test-lease"}),
        ),
        (
            "/api/sessions/orders/action",
            Some(json!({"action":"navigate","url":SITE})),
            true,
            200,
            json!({"ok":true}),
        ),
        (
            "/api/sessions/orders/action",
            Some(json!({"action":"check_candidates"})),
            true,
            200,
            json!({"candidates":[MARKER]}),
        ),
        (
            "/api/sessions/orders/schedule",
            Some(json!({"url":SITE,"ready_selector":MARKER})),
            true,
            200,
            json!({"refresh_seconds":900}),
        ),
        (
            "/api/sessions/orders/action",
            Some(json!({"action":"click","selector":MARKER})),
            true,
            200,
            json!({"ok":true}),
        ),
        (
            "/api/sessions/orders/action",
            Some(json!({"action":"fill","selector":"#query","text":"  test\n"})),
            true,
            200,
            json!({"ok":true}),
        ),
        (
            "/api/sessions/orders/action",
            Some(json!({"action":"challenge"})),
            true,
            200,
            json!({"status":"needs_sign_in"}),
        ),
        (
            "/api/sessions/orders/release",
            Some(json!({})),
            true,
            204,
            Value::Null,
        ),
    ]);
    let run = |args: &[&str]| {
        let result = scoped_cli(&base).args(args).output().unwrap();
        assert!(result.status.success(), "{args:?}: {:?}", result.stderr);
        String::from_utf8(result.stdout).unwrap()
    };
    assert_eq!(run(&["list"]), "No sessions available.\n");
    let table = run(&["list"]);
    assert!(table.contains("Orders Test") && table.contains("Controller"));
    assert!(run(&["inspect", ID]).contains("\"status\": \"idle\""));
    assert!(
        run(&[
            "create",
            ID,
            "--label",
            "Orders",
            "--url",
            SITE,
            "--refresh-seconds",
            "900",
            "--ready-selector",
            MARKER
        ])
        .contains("\"id\": \"orders\"")
    );
    assert!(
        run(&["provision", ID, "--label", "Orders", "--url", SITE]).contains("/sign-in/orders")
    );
    assert!(run(&["acquire", ID]).contains("test-lease"));
    assert!(run(&["renew", ID]).contains("test-lease"));
    assert!(run(&["navigate", ID, SITE]).contains("\"ok\": true"));
    assert!(run(&["check-candidates", ID]).contains(MARKER));
    assert!(run(&["enable-checks", ID, SITE, MARKER]).contains("900"));
    assert!(run(&["click", ID, MARKER]).contains("\"ok\": true"));
    let mut fill = scoped_cli(&base)
        .args(["fill", ID, "#query"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    fill.stdin.take().unwrap().write_all(b"  test\n").unwrap();
    assert!(fill.wait_with_output().unwrap().status.success());
    assert!(run(&["challenge", ID]).contains("needs_sign_in"));
    assert!(run(&["release", ID]).contains("\"ok\": true"));
    worker.join().unwrap();
}

#[test]
fn browser_actions_preserve_wait_conditions_offsets_and_script_input() {
    let site = "https://example.org/orders";
    let actions = [
        json!({"action":"navigate","url":site,"wait_selector":"main","wait_text":"Orders","timeout_ms":4000}),
        json!({"action":"wait","selector":"h1","text":"Ready","timeout_ms":1250}),
        json!({"action":"scroll","selector":"main","x":-10,"y":350}),
        json!({"action":"eval","script":"return document.title;\n","timeout_ms":500}),
    ];
    let (base, worker) = mock_service(actions.into_iter().map(|body| {
        (
            "/api/sessions/orders/action",
            Some(body),
            true,
            200,
            json!({"ok":true}),
        )
    }));
    for args in [
        &[
            "navigate",
            "orders",
            site,
            "--wait-selector",
            "main",
            "--wait-text",
            "Orders",
            "--timeout-ms",
            "4000",
        ][..],
        &[
            "wait",
            "orders",
            "--selector",
            "h1",
            "--text",
            "Ready",
            "--timeout-ms",
            "1250",
        ],
        &[
            "scroll",
            "orders",
            "--selector",
            "main",
            "--x",
            "-10",
            "--y",
            "350",
        ],
    ] {
        let output = scoped_cli(&base).args(args).output().unwrap();
        assert!(output.status.success(), "{args:?}: {:?}", output.stderr);
    }
    let mut eval = scoped_cli(&base)
        .args(["eval", "orders", "--timeout-ms", "500"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    eval.stdin
        .take()
        .unwrap()
        .write_all(b"return document.title;\n")
        .unwrap();
    assert!(eval.wait_with_output().unwrap().status.success());
    worker.join().unwrap();
}

#[test]
fn gateway_failure_without_service_message_uses_http_reason() {
    let (base, worker) = mock_service([("/api/sessions/orders", None, false, 502, Value::Null)]);
    let result = scoped_cli(&base)
        .args(["inspect", "orders"])
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(result.stdout.is_empty());
    assert!(
        String::from_utf8(result.stderr)
            .unwrap()
            .contains("HTTP 502: Bad Gateway")
    );
    worker.join().unwrap();
}

#[test]
fn mcp_refuses_an_operator_token() {
    let (base, worker) =
        mock_service([("/api/whoami", None, false, 200, json!({"role":"operator"}))]);
    let result = scoped_cli(&base).arg("mcp").output().unwrap();
    assert!(!result.status.success());
    assert!(result.stdout.is_empty());
    assert!(
        String::from_utf8(result.stderr)
            .unwrap()
            .contains("requires a scoped agent credential")
    );
    worker.join().unwrap();
}

#[test]
fn http_mcp_authenticates_each_request_and_rejects_foreign_hosts_and_origins() {
    let (base, worker) = mock_service([
        ("/api/whoami", None, false, 200, json!({"role":"agent"})),
        ("/api/sessions", None, false, 200, json!([{"id":"orders"}])),
        (
            "/api/audit?session_id=orders&category=sign_in&before=20&limit=1",
            None,
            false,
            200,
            json!({"events":[{"id":19,"action":"release"}],"next_before":19}),
        ),
    ]);
    struct Child(std::process::Child);
    impl Drop for Child {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let mut child = Child(
        scoped_cli(&base)
            .args(["mcp", "--listen", "127.0.0.1:0", "--host", "sessions-mcp"])
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut line = String::new();
    let mut log = BufReader::new(child.0.stderr.take().unwrap());
    log.read_line(&mut line).unwrap();
    let address = line
        .trim()
        .strip_prefix("Sessions MCP listening on ")
        .unwrap();
    let endpoint = format!("http://{address}/mcp");
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(std::time::Duration::from_secs(5)))
        .build()
        .into();
    assert_eq!(
        agent
            .get(format!("http://{address}/health"))
            .call()
            .unwrap()
            .status(),
        204
    );
    let initialize = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
        "protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"1"}
    }});
    let post = || {
        agent
            .post(&endpoint)
            .header("Accept", "application/json, text/event-stream")
    };
    let authenticated = || post().header("Authorization", "Bearer scoped-test");
    assert_eq!(post().send_json(&initialize).unwrap().status(), 401);
    assert_eq!(
        post()
            .header("Authorization", "Bearer incorrect")
            .send_json(&initialize)
            .unwrap()
            .status(),
        401
    );
    assert_eq!(
        authenticated()
            .header("Host", "other.example")
            .send_json(&initialize)
            .unwrap()
            .status(),
        403
    );
    assert_eq!(
        authenticated()
            .header("Origin", "https://other.example")
            .send_json(&initialize)
            .unwrap()
            .status(),
        403
    );
    let mut ready = authenticated()
        .header("Host", "sessions-mcp")
        .send_json(&initialize)
        .unwrap();
    assert_eq!(ready.status(), 200);
    let server: Value = ready.body_mut().read_json().unwrap();
    assert_eq!(
        server["result"]["serverInfo"]["name"],
        "agent-browser-sessions"
    );
    let list = json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{
        "name":"list_sessions","arguments":{}
    }});
    assert_eq!(post().send_json(&list).unwrap().status(), 401);
    let mut response = authenticated()
        .header("MCP-Protocol-Version", "2025-06-18")
        .send_json(&list)
        .unwrap();
    assert_eq!(response.status(), 200);
    let response: Value = response.body_mut().read_json().unwrap();
    assert_eq!(
        response["result"]["structuredContent"]["sessions"],
        json!([{"id":"orders"}])
    );
    let mut audit = authenticated()
        .header("MCP-Protocol-Version", "2025-06-18")
        .send_json(json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{
            "name":"list_session_events","arguments":{"session_id":"orders","category":"sign_in","before":20,"limit":1}
        }}))
        .unwrap();
    assert_eq!(audit.status(), 200);
    let audit: Value = audit.body_mut().read_json().unwrap();
    assert_eq!(
        audit["result"]["structuredContent"]["events"][0]["action"],
        "release"
    );
    assert_eq!(audit["result"]["structuredContent"]["next_before"], 19);
    #[cfg(unix)]
    {
        assert!(
            Command::new("kill")
                .args(["-TERM", &child.0.id().to_string()])
                .status()
                .unwrap()
                .success()
        );
        assert!(child.0.wait().unwrap().success());
    }
    worker.join().unwrap();
}

#[test]
fn mcp_provisions_a_profile_and_finishes_setup_with_scoped_leases() {
    let sign_in_url = "https://sessions.example.org/sign-in/orders";
    let site = "https://example.org/orders";
    let marker = "#sign-out";
    let (base, worker) = mock_service([
        ("/api/whoami", None, false, 200, json!({"role":"agent"})),
        ("/api/sessions", None, false, 200, json!([])),
        (
            "/api/provision",
            Some(json!({"id":"orders","label":"Orders","url":site})),
            false,
            200,
            json!({"id":"orders","status":"needs_sign_in","sign_in_url":sign_in_url}),
        ),
        (
            "/api/sessions/orders",
            None,
            false,
            200,
            json!({"id":"orders","status":"idle"}),
        ),
        (
            "/api/sessions/orders/acquire",
            Some(json!({})),
            false,
            200,
            json!({"lease_id":"test-lease"}),
        ),
        (
            "/api/sessions/orders/action",
            Some(json!({"action":"navigate","url":site})),
            true,
            200,
            json!({"ok":true}),
        ),
        (
            "/api/sessions/orders/action",
            Some(json!({"action":"read"})),
            true,
            200,
            json!({"text":"   "}),
        ),
        (
            "/api/sessions/orders/action",
            Some(json!({"action":"read"})),
            true,
            200,
            json!({"text":"Orders"}),
        ),
        (
            "/api/sessions/orders/action",
            Some(json!({"action":"check_candidates"})),
            true,
            200,
            json!({"candidates":[marker]}),
        ),
        (
            "/api/sessions/orders/release",
            Some(json!({})),
            true,
            200,
            json!({"ok":true}),
        ),
        (
            "/api/sessions/orders/acquire",
            Some(json!({})),
            false,
            200,
            json!({"lease_id":"test-lease"}),
        ),
        (
            "/api/sessions/orders/schedule",
            Some(json!({"url":site,"ready_selector":marker})),
            true,
            400,
            json!({"error":"selector is missing"}),
        ),
        (
            "/api/sessions/orders/release",
            Some(json!({})),
            true,
            200,
            json!({"ok":true}),
        ),
        (
            "/api/sessions/orders/acquire",
            Some(json!({})),
            false,
            200,
            json!({"lease_id":"test-lease"}),
        ),
        (
            "/api/sessions/orders/schedule",
            Some(json!({"url":site,"ready_selector":marker})),
            true,
            200,
            json!({"refresh_seconds":900,"control_mode":"agent"}),
        ),
        (
            "/api/sessions/orders/release",
            Some(json!({})),
            true,
            200,
            json!({"refresh_seconds":900,"control_mode":"none"}),
        ),
        (
            "/api/sessions/orders/schedule/disable",
            Some(json!({})),
            false,
            200,
            json!({"refresh_seconds":0}),
        ),
        (
            "/api/sessions/orders/acquire",
            Some(json!({})),
            false,
            200,
            json!({"lease_id":"test-lease"}),
        ),
        (
            "/api/sessions/orders/renew",
            Some(json!({})),
            true,
            200,
            json!({"expires_at":123}),
        ),
        (
            "/api/sessions/orders/action",
            Some(json!({"action":"fill","selector":"#filter","text":"march"})),
            true,
            200,
            json!({"ok":true}),
        ),
        (
            "/api/sessions/orders/action",
            Some(json!({"action":"wait","selector":"main","timeout_ms":5000})),
            true,
            200,
            json!({"ok":true,"url":"https://example.org/orders"}),
        ),
        (
            "/api/sessions/orders/action",
            Some(json!({"action":"eval","script":"return document.title"})),
            true,
            200,
            json!({"value":"Orders"}),
        ),
        (
            "/api/sessions/orders/visual",
            Some(json!({"kind":"click","x":100,"y":120})),
            true,
            200,
            json!({"png":"iVBORw0KGgo="}),
        ),
        (
            "/api/sessions/orders/programmatic",
            Some(json!({"kind":"snapshot","selector":"main","compact":true,"depth":4})),
            true,
            200,
            json!({"snapshot":"- button Apply [ref=e1]"}),
        ),
        (
            "/api/sessions/orders/programmatic",
            Some(json!({"kind":"scroll","direction":"down","amount":500})),
            true,
            200,
            json!({"ok":true}),
        ),
        (
            "/api/sessions/orders/release",
            Some(json!({})),
            true,
            200,
            json!({"ok":true}),
        ),
        (
            "/api/sessions/orders/acquire",
            Some(json!({"force":true})),
            false,
            200,
            json!({"lease_id":"test-lease"}),
        ),
        (
            "/api/sessions/orders/action",
            Some(json!({"action":"challenge"})),
            true,
            200,
            json!({"ok":true}),
        ),
        (
            "/api/sessions/orders",
            None,
            false,
            200,
            json!({"id":"orders","status":"needs_sign_in","sign_in_url":sign_in_url}),
        ),
        (
            "/api/audit?category=session",
            None,
            false,
            200,
            json!({"events":[{"id":1,"summary":"Create session"}],"next_before":null}),
        ),
        (
            "/api/audit?category=sign_in",
            None,
            false,
            200,
            json!({"events":[{"action":"sign_in_check"}]}),
        ),
    ]);
    let mut child = scoped_cli(&base)
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let mut exchange = |request: Value| -> Value {
        writeln!(input, "{request}").unwrap();
        let mut line = String::new();
        if request.get("id").is_none() {
            return Value::Null;
        }
        assert_ne!(output.read_line(&mut line).unwrap(), 0, "MCP server closed");
        let response: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(response["id"], request["id"]);
        assert!(response.get("error").is_none(), "{response}");
        response["result"].clone()
    };
    let server = exchange(
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
            "protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"1"}
        }}),
    );
    assert!(server["capabilities"]["tools"].is_object());
    assert_eq!(server["serverInfo"]["name"], "agent-browser-sessions");
    exchange(json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
    let tools = exchange(json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}));
    assert!(tools["tools"].as_array().unwrap().iter().any(|tool| {
        tool["name"] == "provision_session" && tool["inputSchema"]["properties"]["url"].is_object()
    }));
    let sessions = exchange(
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{
            "name":"list_sessions","arguments":{}
        }}),
    );
    assert_eq!(sessions["structuredContent"]["sessions"], json!([]));
    let profile = exchange(
        json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{
            "name":"provision_session","arguments":{"id":"orders","label":"Orders","url":"https://example.org/orders"}
        }}),
    );
    assert_eq!(profile["structuredContent"]["sign_in_url"], sign_in_url);
    assert!(!profile.to_string().contains("scoped-test"));
    let mut call = |id, name, arguments| {
        exchange(
            json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":arguments}}),
        )
    };
    let profile = call(5, "get_session", json!({"id":"orders"}));
    assert_eq!(profile["structuredContent"]["status"], "idle");
    let page = call(6, "read_account_page", json!({"id":"orders","url":site}));
    assert_eq!(page["structuredContent"]["page"]["text"], "Orders");
    assert_eq!(
        page["structuredContent"]["check_candidates"],
        json!([marker])
    );
    let args = json!({"id":"orders","url":site,"selector":marker});
    let rejected = call(7, "enable_login_checks", args.clone());
    assert_eq!(rejected["isError"], true);
    assert!(
        rejected["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("selector is missing")
    );
    let schedule = call(8, "enable_login_checks", args);
    assert_eq!(schedule["structuredContent"]["refresh_seconds"], 900);
    assert_eq!(schedule["structuredContent"]["control_mode"], "none");
    let session = json!({"id":"orders"});
    let lease = json!({"id":"orders","lease_id":"test-lease"});
    let paused = call(9, "disable_login_checks", session.clone());
    assert_eq!(paused["structuredContent"]["refresh_seconds"], 0);
    let acquired = call(10, "acquire_session", session.clone());
    assert_eq!(acquired["structuredContent"]["lease_id"], "test-lease");
    let renewed = call(11, "renew_session", lease.clone());
    assert_eq!(renewed["structuredContent"]["expires_at"], 123);
    let filled = call(
        12,
        "browser_action",
        json!({
            "id":"orders","lease_id":"test-lease",
            "action":{"kind":"fill","selector":"#filter","text":"march"}
        }),
    );
    assert_eq!(filled["structuredContent"]["ok"], true);
    let waited = call(
        18,
        "browser_action",
        json!({
            "id":"orders","lease_id":"test-lease",
            "action":{"kind":"wait","selector":"main","timeout_ms":5000}
        }),
    );
    assert_eq!(waited["structuredContent"]["ok"], true);
    let evaluated = call(
        19,
        "browser_action",
        json!({
            "id":"orders","lease_id":"test-lease",
            "action":{"kind":"eval","script":"return document.title"}
        }),
    );
    assert_eq!(evaluated["structuredContent"]["value"], "Orders");
    let clicked = call(
        16,
        "visual_browser_action",
        json!({
            "id":"orders","lease_id":"test-lease","action":{"kind":"click","x":100,"y":120}
        }),
    );
    assert_eq!(clicked["structuredContent"]["ok"], true);
    let dom = call(
        17,
        "programmatic_browser_action",
        json!({
            "id":"orders","lease_id":"test-lease",
            "action":{"kind":"snapshot","selector":"main","compact":true,"depth":4}
        }),
    );
    assert_eq!(
        dom["structuredContent"]["snapshot"],
        "- button Apply [ref=e1]"
    );
    let scrolled = call(
        20,
        "programmatic_browser_action",
        json!({
            "id":"orders","lease_id":"test-lease",
            "action":{"kind":"scroll","direction":"down","amount":500}
        }),
    );
    assert_eq!(scrolled["structuredContent"]["ok"], true);
    let released = call(13, "release_session", lease.clone());
    assert_eq!(released["structuredContent"]["ok"], true);
    let acquired = call(14, "acquire_session", json!({"id":"orders","force":true}));
    assert_eq!(acquired["structuredContent"]["lease_id"], "test-lease");
    let handoff = call(15, "request_sign_in", lease);
    assert_eq!(handoff["structuredContent"]["sign_in_url"], sign_in_url);
    assert!(tools["tools"].as_array().unwrap().iter().any(|tool| {
        tool["name"] == "list_session_events" && tool["annotations"]["readOnlyHint"] == true
    }));
    let audit = call(22, "list_session_events", json!({"category":"session"}));
    assert_eq!(
        audit["structuredContent"]["events"][0]["summary"],
        "Create session"
    );
    let checks = call(23, "list_session_events", json!({"category":"sign_in"}));
    assert_eq!(
        checks["structuredContent"]["events"][0]["action"],
        "sign_in_check"
    );
    drop(input);
    assert!(child.wait().unwrap().success());
    worker.join().unwrap();
}

#[test]
fn edits_send_only_selected_settings_and_can_clear_check_fields() {
    let empty = cli().args(["edit", "orders"]).output().unwrap();
    assert_eq!(empty.status.code(), Some(2));
    let expected = [
        (vec!["--label", "My orders"], json!({"label":"My orders"})),
        (
            vec![
                "--url",
                "https://example.org/",
                "--check-url",
                "https://example.org/me",
                "--ready-selector",
                ".account",
                "--refresh-seconds",
                "900",
            ],
            json!({"url":"https://example.org/","check_url":"https://example.org/me",
                   "ready_selector":".account","refresh_seconds":900}),
        ),
        (
            vec![
                "--check-url",
                "",
                "--ready-selector",
                "",
                "--refresh-seconds",
                "0",
            ],
            json!({"check_url":null,"ready_selector":"","refresh_seconds":0}),
        ),
    ];
    let (base, worker) = mock_service(expected.clone().into_iter().map(|(_, body)| {
        (
            "PATCH /api/sessions/orders",
            Some(body),
            false,
            200,
            json!({"id":"orders"}),
        )
    }));
    for (args, _) in expected {
        let output = scoped_cli(&base)
            .args(["edit", "orders"])
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            serde_json::from_slice::<Value>(&output.stdout).unwrap()["id"],
            "orders"
        );
    }
    worker.join().unwrap();
}

#[test]
fn operator_can_change_session_status_without_a_lease() {
    let changes = [
        ("pause", "paused"),
        ("archive", "archived"),
        ("restore", "paused"),
        ("resume", "idle"),
    ];
    let (base, worker) = mock_service(changes.into_iter().map(|(action, status)| {
        (
            "/api/sessions/orders/lifecycle",
            Some(json!({"action":action})),
            false,
            200,
            json!({"status":status}),
        )
    }));
    for (action, status) in changes {
        let output = scoped_cli(&base).args([action, "orders"]).output().unwrap();
        assert!(output.status.success());
        let session: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(session["status"], status);
    }
    worker.join().unwrap();
}

#[test]
fn logs_filter_sign_in_history_and_page_through_access_events() {
    let (base, worker) = mock_service([
        (
            "/api/audit?session_id=orders&category=sign_in&limit=1",
            None,
            false,
            200,
            json!({"events":[{"outcome":"needs_sign_in","status":null}],"next_before":42}),
        ),
        (
            "/api/audit?session_id=orders&category=access&before=42",
            None,
            false,
            200,
            json!({"events":[],"next_before":null}),
        ),
    ]);
    for (category, option, value) in [("sign-in", "--limit", "1"), ("access", "--before", "42")] {
        let output = scoped_cli(&base)
            .args(["logs", "orders", "--category", category, option, value])
            .output()
            .unwrap();
        assert!(output.status.success());
        let page: Value = serde_json::from_slice(&output.stdout).unwrap();
        if category == "sign-in" {
            assert_eq!(page["events"][0]["outcome"], "needs_sign_in");
            assert_eq!(page["next_before"], 42);
        } else {
            assert_eq!(page["events"], json!([]));
        }
    }
    worker.join().unwrap();
}
