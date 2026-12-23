//! End-to-end test for `cargo rui dev` against a small fixture project with a
//! real `rui` app (no window): the real CLI binary builds the fixture with the
//! forwarded `hot-reload` feature, starts it, watches its sources, and delivers
//! an edited class literal to the running process, which patches its `UiTree`
//! and prints the new class.
//!
//! The fixture lives in a temporary directory and uses path dependencies only;
//! `.cargo/config.toml` turns Cargo offline and points the build directory at
//! the workspace target so dependencies already compiled by the workspace are
//! reused (same pattern as the screenshot tests).

use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("cargo-rui-dev-e2e-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn write(&self, rel: &str, content: &str) {
        let path = self.path.join(rel);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("create parent");
        std::fs::write(path, content).expect("write fixture file");
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("workspace root")
        .to_path_buf()
}

fn toml_string(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    format!("\"{}\"", text.replace('"', "\\\""))
}

const BASELINE_MAIN: &str = r#"use rui::prelude::*;

fn main() {
    println!("hot-reload: {}", rui::hot_reload::enabled());
    let mut tree = rui::UiTree::new();
    tree.mount_view(view! {
        <div class="flex p-4">"Hello"</div>
    });
    let Some(listener) = rui::hot_reload::dev::DevListener::from_env() else {
        println!("no-listener");
        return;
    };
    if let Err(error) = listener.start(std::task::Waker::noop().clone()) {
        println!("listener-error: {error}");
        return;
    }
    println!("class: {}", class_of(&tree));
    let start = std::time::Instant::now();
    loop {
        std::thread::sleep(std::time::Duration::from_millis(50));
        if !listener.poll(&mut tree).is_empty() {
            println!("class: {}", class_of(&tree));
            return;
        }
        if start.elapsed() > std::time::Duration::from_secs(120) {
            println!("timeout");
            return;
        }
    }
}

fn class_of(tree: &rui::UiTree) -> String {
    tree.root()
        .and_then(|id| tree.node(id))
        .map(|node| {
            node.classes()
                .iter()
                .map(|class| class.source().to_string())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_default()
}
"#;

fn edited_main() -> String {
    BASELINE_MAIN.replace("flex p-4", "grid p-8")
}

/// The fixture project: one binary crate with a path dependency on `rui`.
fn fixture(name: &str) -> TempDir {
    let dir = TempDir::new(name);
    let workspace = workspace_root();
    let rui = toml_string(&workspace.join("crates/rui"));
    let target = toml_string(&workspace.join("target"));
    dir.write(
        "Cargo.toml",
        &format!(
            "[package]\nname = \"dev-fixture\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\nrui = {{ path = {rui} }}\n"
        ),
    );
    dir.write(
        ".cargo/config.toml",
        &format!("[net]\noffline = true\n\n[build]\ntarget-dir = {target}\n"),
    );
    dir.write("src/main.rs", BASELINE_MAIN);
    dir
}

/// A running `cargo rui dev` with its stdout lines on a channel and its
/// stderr collected for diagnostics.
struct Dev {
    child: Child,
    lines: Receiver<String>,
    stderr: Arc<Mutex<String>>,
}

impl Dev {
    fn start(fixture: &Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_cargo-rui"))
            .arg("rui")
            .arg("dev")
            .arg("--poll")
            .arg("100")
            .current_dir(fixture)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn cargo rui dev");
        let stdout = child.stdout.take().expect("dev stdout");
        let stderr = child.stderr.take().expect("dev stderr");
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(stdout).lines() {
                match line {
                    Ok(line) => {
                        if tx.send(line).is_err() {
                            return;
                        }
                    }
                    Err(_) => return,
                }
            }
        });
        let buffer = Arc::new(Mutex::new(String::new()));
        let captured = Arc::clone(&buffer);
        std::thread::spawn(move || {
            use std::io::Read;
            let mut reader = stderr;
            let mut chunk = [0_u8; 8192];
            loop {
                match reader.read(&mut chunk) {
                    Ok(0) | Err(_) => return,
                    Ok(read) => {
                        let mut lock = captured.lock().unwrap_or_else(|p| p.into_inner());
                        lock.push_str(&String::from_utf8_lossy(&chunk[..read]));
                    }
                }
            }
        });
        Self {
            child,
            lines: rx,
            stderr: buffer,
        }
    }

    /// Waits for a stdout line starting with `prefix`.
    fn wait_for(&self, prefix: &str, timeout: Duration) -> String {
        let deadline = Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                panic!(
                    "timed out waiting for `{prefix}`; dev stderr:\n{}",
                    self.stderr.lock().unwrap_or_else(|p| p.into_inner())
                );
            }
            match self.lines.recv_timeout(remaining) {
                Ok(line) => {
                    if line.starts_with(prefix) {
                        return line;
                    }
                }
                Err(_) => panic!(
                    "dev stdout ended while waiting for `{prefix}`; dev stderr:\n{}",
                    self.stderr.lock().unwrap_or_else(|p| p.into_inner())
                ),
            }
        }
    }

    /// Waits for the dev process to exit and returns its status code.
    fn wait_exit(&mut self, timeout: Duration) -> Option<i32> {
        let deadline = Instant::now() + timeout;
        loop {
            match self.child.try_wait().expect("try wait") {
                Some(status) => return status.code(),
                None => {
                    if Instant::now() >= deadline {
                        let _ = self.child.kill();
                        panic!(
                            "dev did not exit; dev stderr:\n{}",
                            self.stderr.lock().unwrap_or_else(|p| p.into_inner())
                        );
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        }
    }
}

impl Drop for Dev {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn dev_reloads_an_edited_class_into_the_running_app() {
    let dir = fixture("reload");
    let mut dev = Dev::start(dir.path());

    // The first build compiles the fixture against the shared target dir.
    dev.wait_for("hot-reload: true", Duration::from_secs(600));
    dev.wait_for("class: flex p-4", Duration::from_secs(60));

    // Edit the class literal; the poller must deliver it to the running app.
    dir.write("src/main.rs", &edited_main());
    dev.wait_for("class: grid p-8", Duration::from_secs(60));

    // The fixture exits after the patch; the dev session ends cleanly.
    let status = dev.wait_exit(Duration::from_secs(30));
    assert_eq!(status, Some(0), "dev session ends without an error");
}
