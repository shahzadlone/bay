use std::path::Path;
use std::process::Command;

fn signed_query(node: &dyn NodeControl, cli: &Path, client: &Path) {
    let output = Command::new(cli)
        .args(["config", "agent", "list", "--output", "json", "--home"])
        .arg(client)
        .arg("--graphql")
        .arg(node.graphql_url())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let agents: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(agents
        .to_string()
        .contains(&std::env::var("AGENT_DID").unwrap()));
}

fn infer(node: &dyn NodeControl, cli: &Path, client: &Path, prompt: &str) {
    let request = |args: &[&str]| {
        let result = Command::new(cli)
            .args(["utils", "debug"])
            .args(args)
            .arg("--home")
            .arg(client)
            .arg("--graphql")
            .arg(node.graphql_url())
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        serde_json::from_slice::<serde_json::Value>(&result.stdout).unwrap()
    };
    let start = std::time::Instant::now();
    let id = request(&["request", "submit", "--content", prompt, "--no-wait"]);
    let reply = request(&[
        "response",
        "wait",
        id["request_id"].as_str().unwrap(),
        "--timeout-secs",
        "45",
    ]);
    let output = &reply["output"];
    assert!(matches!(
        output["kind"].as_str(),
        Some("terminal_message" | "published")
    ));
    let answer = output["presentation"]["body_markdown"]
        .as_str()
        .unwrap()
        .trim();
    assert!(!answer.is_empty());
    let report = serde_json::json!({
        "correct": answer == "42", "turn_ms": start.elapsed().as_millis(), "kind": output["kind"]
    });
    std::fs::write("turn.json", report.to_string()).unwrap();
}

async fn exercise() -> Result<(), ClusterError> {
    let args: Vec<_> = std::env::args().collect();
    let spec = Path::new(&args[1]);
    let cli = Path::new(&args[2]);
    let did = &args[3];
    let home = Path::new("home");
    let workspace = Path::new("workspace");
    let client = Path::new("client");
    let control = bay::BayNodeControl::spawn(spec, home, workspace, did.clone()).await?;
    let project = control.project();
    assert_eq!(std::fs::read(project.join("fixture"))?, b"synthetic");
    let node: Box<dyn NodeControl> = Box::new(control);
    if std::env::var_os("UNSAFE_OUTPUT").is_some() {
        std::os::unix::fs::symlink("fixture", project.join("alias")).unwrap();
        assert!(node.shutdown().await.is_err());
        println!("{}", project.parent().unwrap().display());
        return Ok(());
    }
    assert!(node.is_running() && node.p2p_peer_id().is_none());
    node.wait_event_sources_ready(Duration::from_secs(2))
        .await?;
    let first = node.graphql_url();
    signed_query(node.as_ref(), cli, client);
    node.kill().await?;
    node.wait_exited().await;
    assert!(!node.is_running());
    assert_eq!(std::fs::read(project.join("fixture"))?, b"synthetic");
    assert!(node
        .wait_event_sources_ready(Duration::from_secs(2))
        .await
        .is_err());
    let next = node.restart().await?;
    assert_ne!(next, first);
    assert_eq!(node.node_did(), did);
    signed_query(node.as_ref(), cli, client);
    if let Some(prompt) = args.get(4) {
        infer(node.as_ref(), cli, client, prompt);
    }
    node.shutdown().await?;
    assert!(!node.is_running());
    assert!(home.join("data").is_dir() && workspace.join("fixture").is_file());
    assert_eq!(node.restart().await?, node.graphql_url());
    signed_query(node.as_ref(), cli, client);
    // Dropping a live control must cancel the operation, not orphan the node.
    drop(node);
    println!("{}", project.parent().unwrap().display());
    Ok(())
}

fn main() -> Result<(), ClusterError> {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(exercise())
}
