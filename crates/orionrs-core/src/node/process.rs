//! The Orionjs (Node) process: started, watched and stopped by the host.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::time::Duration;

use tokio::net::UnixStream;
use tokio::process::{Child, Command};
use tokio::sync::{oneshot, watch};
use tokio::task::JoinHandle;

use super::NodeClient;

const PROBE_INTERVAL: Duration = Duration::from_millis(100);
const TERMINATE_TIMEOUT: Duration = Duration::from_secs(10);

/// How to start the Orionjs app. `ORION_NODE_COMMAND` overrides it, so the same binary runs
/// `orion dev` locally and the built bundle in production.
#[derive(Clone, Debug)]
pub struct Node {
    command: String,
}

impl Node {
    /// A shell command, for example `node .orion/build/index.js` or `bunx orion dev`.
    pub fn command(command: impl Into<String>) -> Self {
        Self { command: command.into() }
    }

    /// `ORION_NODE_COMMAND` if set, otherwise the given command.
    pub fn resolve(node: Option<Node>) -> Option<Node> {
        std::env::var("ORION_NODE_COMMAND").ok().map(Node::command).or(node)
    }
}

/// Whether Node is accepting connections on its socket. Requests wait while it starts
/// or restarts (`orion dev` restarts it on every change).
#[derive(Clone)]
pub(crate) struct NodeSocket {
    path: PathBuf,
    ready: watch::Sender<bool>,
}

impl NodeSocket {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub async fn wait_ready(&self, timeout: Duration) -> bool {
        let mut ready = self.ready.subscribe();
        tokio::time::timeout(timeout, ready.wait_for(|ready| *ready)).await.is_ok()
    }

    pub fn mark_unavailable(&self) {
        self.ready.send_replace(false);
    }

    #[cfg(test)]
    pub(crate) fn ready_at(path: PathBuf) -> Self {
        Self { path, ready: watch::channel(true).0 }
    }

    /// Polls the socket while Node is unavailable, until the process is stopped.
    fn watch(&self) -> JoinHandle<()> {
        let socket = self.clone();
        tokio::spawn(async move {
            let mut ready = socket.ready.subscribe();
            loop {
                if *ready.borrow_and_update() {
                    if ready.changed().await.is_err() {
                        return;
                    }
                    continue;
                }
                if UnixStream::connect(&socket.path).await.is_ok() {
                    socket.ready.send_replace(true);
                } else {
                    tokio::time::sleep(PROBE_INTERVAL).await;
                }
            }
        })
    }
}

pub struct NodeProcess {
    socket: NodeSocket,
    client: NodeClient,
    manifest: JoinHandle<()>,
    watcher: JoinHandle<()>,
    terminate: oneshot::Sender<()>,
    task: JoinHandle<()>,
}

impl std::fmt::Debug for NodeProcess {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("NodeProcess").finish_non_exhaustive()
    }
}

impl NodeProcess {
    /// Also returns a receiver that resolves if Node exits by itself.
    /// `services` are the controllers the host runs (`jobs`, `echoes`); the app keeps running
    /// the others itself, like in v4.
    pub fn start(
        node: &Node,
        services: &[&str],
    ) -> std::io::Result<(Self, oneshot::Receiver<ExitStatus>)> {
        let directory = private_directory()?;
        let path = directory.join("node.sock");
        let token = random_token();
        let child = Command::new("sh")
            .arg("-c")
            .arg(&node.command)
            .env("ORION_HOST", "rust")
            .env("ORION_HOST_SERVICES", services.join(","))
            .env("ORION_HOST_TOKEN", &token)
            .env("ORION_HOST_SOCKET", &path)
            // Its own process group, so stopping it also stops what it spawns (orion dev, bun).
            .process_group(0)
            .kill_on_drop(true)
            .spawn()?;
        tracing::info!(command = node.command, "Started Orionjs");

        let socket = NodeSocket { path, ready: watch::channel(false).0 };
        let watcher = socket.watch();
        let (exited_tx, exited) = oneshot::channel();
        let (terminate, terminate_rx) = oneshot::channel();
        let task = tokio::spawn(supervise(child, exited_tx, terminate_rx));
        let client = NodeClient::new(socket.clone(), &token);
        let manifest = tokio::spawn(client.clone().watch_manifest());
        Ok((Self { socket, client, manifest, watcher, terminate, task }, exited))
    }

    /// A client for the app's requests and host actions.
    pub fn client(&self) -> NodeClient {
        self.client.clone()
    }

    /// SIGTERM to the process group, SIGKILL after 10 seconds.
    pub async fn stop(self) {
        self.manifest.abort();
        self.watcher.abort();
        let _ = self.terminate.send(());
        let _ = self.task.await;
        if let Some(directory) = self.socket.path().parent() {
            let _ = std::fs::remove_dir_all(directory);
        }
    }
}

fn random_token() -> String {
    let bytes: [u8; 32] = rand::random();
    bytes.iter().fold(String::with_capacity(64), |mut token, byte| {
        let _ = write!(token, "{byte:02x}");
        token
    })
}

/// Only this user can reach the socket, so Node can trust what arrives through it.
fn private_directory() -> std::io::Result<PathBuf> {
    use std::os::unix::fs::DirBuilderExt;
    let suffix: u32 = rand::random();
    let directory = std::env::temp_dir().join(format!("orion-{}-{suffix:08x}", std::process::id()));
    // Fails if it exists, so nobody can prepare the directory for us.
    std::fs::DirBuilder::new().mode(0o700).create(&directory)?;
    Ok(directory)
}

async fn supervise(
    mut child: Child,
    exited: oneshot::Sender<ExitStatus>,
    terminate: oneshot::Receiver<()>,
) {
    let pid = child.id().and_then(|pid| libc::pid_t::try_from(pid).ok());
    tokio::select! {
        status = child.wait() => {
            if let Ok(status) = status {
                let _ = exited.send(status);
            }
        }
        _ = terminate => {
            signal_group(pid, libc::SIGTERM);
            if tokio::time::timeout(TERMINATE_TIMEOUT, child.wait()).await.is_err() {
                tracing::warn!("Orionjs did not stop in time, killing it");
                signal_group(pid, libc::SIGKILL);
                let _ = child.wait().await;
            }
        }
    }
}

#[expect(unsafe_code, reason = "kill(2) has no safe wrapper in libc")]
fn signal_group(pid: Option<libc::pid_t>, signal: libc::c_int) {
    if let Some(pid) = pid {
        // SAFETY: kill(2) takes plain integers and touches no memory of ours; a negative pid
        // signals the process group Node was spawned into, which only contains our worker.
        unsafe { libc::kill(-pid, signal) };
    }
}
