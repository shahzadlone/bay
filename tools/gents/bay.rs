//! Dedicated Process Trials. Only the host helper owns the Bay pipes and binding.
use super::{ClusterError, NodeControl};
use async_trait::async_trait;
use futures::channel::{mpsc, oneshot};
use futures::future::{FutureExt, Shared};
use futures::lock::Mutex as AsyncMutex;
use futures::StreamExt;
use serde::Deserialize;
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Mutex;
use std::time::Duration;

#[derive(Deserialize)]
struct Ready {
    node_did: String,
    port: u16,
    project: PathBuf,
    event_sources_reconciled: bool,
    event_sources_error: Option<String>,
}

struct Generation {
    ready: Ready,
    exited: Shared<oneshot::Receiver<()>>,
}

struct Controller {
    input: ChildStdin,
    events: mpsc::UnboundedReceiver<io::Result<Generation>>,
    starting: bool,
}

// stdout is the trusted helper's event stream, never the node's stdout. Drain
// it independently so wait_exited and cancellation never need the command lock.
fn observe(
    child: &mut Child,
    events: &mpsc::UnboundedSender<io::Result<Generation>>,
) -> io::Result<()> {
    let output = child.stdout.take().expect("piped stdout");
    let mut lines = BufReader::new(output).lines();
    while let Some(line) = lines.next().transpose()? {
        let ready = serde_json::from_str(&line)?;
        let (exit, receiver) = oneshot::channel();
        let generation = Generation {
            ready,
            exited: receiver.shared(),
        };
        if events.unbounded_send(Ok(generation)).is_err() {
            break;
        }
        if lines.next().transpose()?.as_deref() != Some("stopped") {
            return Err(io::Error::other("Bay did not confirm node cleanup"));
        }
        let _ = exit.send(());
    }
    Ok(())
}

fn controller(spec: &Path, home: &Path, workspace: &Path, did: &str) -> io::Result<Controller> {
    let mut child = Command::new("/usr/bin/python3")
        .args(["-I", "-B", "-c", include_str!("node.py")])
        .arg(spec)
        .arg(home)
        .arg(workspace)
        .arg(did)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let input = child.stdin.take().expect("piped stdin");
    let (tx, events) = mpsc::unbounded();
    std::thread::spawn(move || {
        if let Err(error) = observe(&mut child, &tx) {
            let _ = tx.unbounded_send(Err(error));
        }
        drop(tx);
        if !matches!(child.wait(), Ok(status) if status.success()) {
            eprintln!("Gents: Bay helper failed; inspect the private Trial registry");
        }
    });
    Ok(Controller {
        input,
        events,
        starting: false,
    })
}

pub(crate) struct BayNodeControl {
    did: String,
    commands: AsyncMutex<Controller>,
    current: Mutex<Generation>,
}

impl Controller {
    async fn start(&mut self, did: &str) -> Result<Generation, ClusterError> {
        // Resume a cancelled restart without sending a second launch.
        if !self.starting {
            self.input.write_all(b"R")?;
            self.starting = true;
        }
        let generation = self
            .events
            .next()
            .await
            .ok_or_else(|| ClusterError::Control {
                node_did: did.to_owned(),
                detail: "Bay helper exited before readiness".to_owned(),
            })??;
        if generation.ready.node_did != did {
            return Err(ClusterError::Authentication {
                detail: "Bay node identity changed".to_owned(),
            });
        }
        self.starting = false;
        Ok(generation)
    }
}

impl BayNodeControl {
    pub(crate) async fn spawn(
        spec: &Path,
        home: &Path,
        workspace: &Path,
        did: String,
    ) -> Result<Self, ClusterError> {
        let mut commands = controller(spec, home, workspace, &did)?;
        let current = commands.start(&did).await?;
        Ok(Self {
            did,
            commands: AsyncMutex::new(commands),
            current: Mutex::new(current),
        })
    }

    fn current(&self) -> std::sync::MutexGuard<'_, Generation> {
        self.current
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn project(&self) -> PathBuf {
        self.current().ready.project.clone()
    }

    async fn stop(&self, controller: &mut Controller, command: u8) -> Result<(), ClusterError> {
        if controller.starting {
            let next = controller.start(&self.did).await?;
            *self.current() = next;
        }
        let exited = self.current().exited.clone();
        if exited.clone().now_or_never().is_none() {
            controller.input.write_all(&[command])?;
        }
        exited.await.map_err(|_| ClusterError::Control {
            node_did: self.did.clone(),
            detail: "Bay lost the node receipt".to_owned(),
        })
    }
}

#[async_trait]
impl NodeControl for BayNodeControl {
    fn graphql_url(&self) -> String {
        format!(
            "http://127.0.0.1:{}/api/v0/graphql",
            self.current().ready.port
        )
    }

    fn node_did(&self) -> &str {
        &self.did
    }

    fn is_running(&self) -> bool {
        self.current().exited.clone().now_or_never().is_none()
    }

    async fn wait_exited(&self) {
        let exited = self.current().exited.clone();
        let _ = exited.await;
    }

    async fn wait_event_sources_ready(&self, _timeout: Duration) -> Result<(), ClusterError> {
        let running = self.is_running();
        let current = self.current();
        let ready = &current.ready;
        if running && ready.event_sources_reconciled && ready.event_sources_error.is_none() {
            return Ok(());
        }
        Err(ClusterError::EventSources {
            node_did: self.did.clone(),
            detail: ready
                .event_sources_error
                .clone()
                .unwrap_or_else(|| "node not ready".into()),
        })
    }

    async fn kill(&self) -> Result<(), ClusterError> {
        let mut commands = self.commands.lock().await;
        self.stop(&mut commands, b'K').await
    }

    async fn restart(&self) -> Result<String, ClusterError> {
        let mut commands = self.commands.lock().await;
        self.stop(&mut commands, b'K').await?;
        let next = commands.start(&self.did).await?;
        *self.current() = next;
        Ok(self.graphql_url())
    }

    async fn shutdown(&self) -> Result<(), ClusterError> {
        let mut commands = self.commands.lock().await;
        self.stop(&mut commands, b'S').await
    }
}
