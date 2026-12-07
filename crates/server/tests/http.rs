use std::process::Command;

#[test]
fn scoped_browser_session_lifecycle() {
    let status = Command::new("python3")
        .args([
            concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/broker.py"),
            env!("CARGO_BIN_EXE_agent-browser-sessions-server"),
        ])
        .status()
        .expect("Python 3 is required for the WebDriver integration fixture");
    assert!(status.success());
}
