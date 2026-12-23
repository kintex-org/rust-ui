//! Times the app on a large repository. Run it with
//! `cargo test -p git-client --release --test load -- --ignored --nocapture`.

#[path = "support/repo.rs"]
mod repo;

use std::cell::RefCell;
use std::io::Write;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use git_client::config::ConfigStore;
use git_client::worker::BlockingRunner;
use git_client::{AppState, app_view};
use repo::TestRepo;
use rui::Size;
use rui::test::{HeadlessApp, Query};

const COMMITS: usize = 10_000;
const LINES: usize = 50_000;
fn lines() -> usize {
    std::env::var("GC_LINES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(LINES)
}
fn name() -> String {
    std::env::var("GC_NAME").unwrap_or_else(|_| "big.rs".into())
}

type Jobs = Rc<RefCell<Vec<Box<dyn FnOnce() + Send>>>>;

struct Run {
    app: HeadlessApp,
    jobs: Jobs,
}

impl Run {
    /// Runs everything that is waiting. Returns the time spent in git and
    /// parsing, and the time spent applying the results and drawing.
    fn settle(&mut self) -> (Duration, Duration) {
        let mut work = Duration::ZERO;
        let mut ui = Duration::ZERO;
        loop {
            let started = Instant::now();
            self.app.advance_time(Duration::from_millis(16)).unwrap();
            ui += started.elapsed();
            let jobs = std::mem::take(&mut *self.jobs.borrow_mut());
            if jobs.is_empty() {
                return (work, ui);
            }
            let started = Instant::now();
            for job in jobs {
                job();
            }
            work += started.elapsed();
        }
    }

    fn frames(&mut self, name: &str, mut step: impl FnMut(&mut HeadlessApp)) {
        let count = std::env::var("GC_FRAMES")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(120);
        let mut times: Vec<Duration> = (0..count)
            .map(|_| {
                let started = Instant::now();
                step(&mut self.app);
                self.app.advance_time(Duration::from_millis(16)).unwrap();
                started.elapsed()
            })
            .collect();
        times.sort();
        println!(
            "{name}: median {:.1?}, 95th {:.1?}, worst {:.1?} per frame",
            times[count / 2],
            times[count * 95 / 100],
            times[count - 1]
        );
    }
}

/// Writes the history with `git fast-import`.
fn import_history(repository: &TestRepo) {
    let mut child = Command::new("git")
        .args(["fast-import", "--quiet", "--force"])
        .current_dir(repository.path())
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .stdin(Stdio::piped())
        .spawn()
        .expect("git fast-import");
    let mut input = child.stdin.take().expect("stdin");
    for index in 0..COMMITS {
        let message = format!("Change number {index}\n\nBody of the change.\n");
        let content = format!("{index}\n");
        write!(
            input,
            "commit refs/heads/main\ncommitter T <t@example.com> {} +0000\ndata {}\n{message}\
             M 100644 inline counter.txt\ndata {}\n{content}\n",
            1_600_000_000 + index * 60,
            message.len(),
            content.len(),
        )
        .expect("write");
    }
    drop(input);
    assert!(child.wait().expect("fast-import").success());
}

fn source(changed: bool) -> String {
    (0..lines() / 2)
        .map(|line| {
            let value = if changed { line + 1 } else { line };
            format!("pub const VALUE_{line}: usize = {value}; // entry {line}\n")
        })
        .collect()
}

#[test]
#[ignore = "takes a while; run it in release for numbers"]
fn large_diff_and_long_history() {
    let repository = TestRepo::new("load");
    import_history(&repository);
    repository.git(&["reset", "--quiet", "--hard", "main"]);
    repository.write(&name(), source(false));
    repository.commit_all("Add a big file");
    // Every line changes: 25,000 removed and 25,000 added.
    repository.write(&name(), source(true));

    let jobs: Jobs = Rc::default();
    let queue = jobs.clone();
    let runner: BlockingRunner = Rc::new(move |job| queue.borrow_mut().push(job));
    let state = AppState::new(Arc::new(repo::backend()), runner, ConfigStore::in_memory());
    let app = HeadlessApp::new(Size::new(1240.0, 800.0), 2.0, app_view(state.clone())).unwrap();
    let mut run = Run { app, jobs };

    state.open(repository.path().to_path_buf());
    let (git, ui) = run.settle();
    println!("open with a {LINES}-line diff: git, parse and highlight {git:.1?}; views {ui:.1?}");
    assert!(
        !run.app
            .query(&Query::by_name("Changed lines"))
            .unwrap()
            .is_empty()
    );

    run.frames("scroll the diff", |app| {
        app.scroll(Query::by_name("Changed lines"), 0.0, 400.0)
            .unwrap();
    });
    run.app.click(Query::by_name("Diff")).unwrap();
    run.settle();
    let started = Instant::now();
    run.app.key("End").unwrap();
    run.app.advance_time(Duration::from_millis(16)).unwrap();
    println!("jump to the end of the diff: {:.1?}", started.elapsed());

    state.command("history");
    let (git, ui) = run.settle();
    println!("open the history of {COMMITS} commits: git {git:.1?}; views {ui:.1?}");

    let started = Instant::now();
    let mut pages = 1;
    run.app.click(Query::by_name("Commits")).unwrap();
    run.settle();
    let mut slowest = Duration::ZERO;
    while pages < (COMMITS + 1).div_ceil(200) {
        let page = Instant::now();
        run.app.key("End").unwrap();
        let (git, _) = run.settle();
        slowest = slowest.max(page.elapsed());
        if git > Duration::ZERO {
            pages += 1;
        }
        assert!(started.elapsed() < Duration::from_secs(600), "stuck");
    }
    println!(
        "load all {pages} pages by scrolling to the end: {:.1?}, slowest page {slowest:.1?}",
        started.elapsed()
    );
    run.app.key("Home").unwrap();
    run.settle();
    run.frames("scroll 10,000 commits", |app| {
        app.scroll(Query::by_name("Commits"), 0.0, 400.0).unwrap();
    });
}
