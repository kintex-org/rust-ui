//! A backend with fixed data and a harness that runs the app headless.
//!
//! Each test target uses a different part of it.
#![allow(dead_code)]

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use git_client::config::ConfigStore;
use git_client::git::{
    Action, Backend, Branch, CancelToken, ChangeKind, CommitDetail, CommitSummary, DiffTarget,
    FileChange, FileDiff, GitError, Head, LogQuery, RefName, Repository, Snapshot, Status,
    parse_diff,
};
use git_client::worker::BlockingRunner;
use git_client::{AppState, app_view};
use rui::events::Modifiers;
use rui::test::{Element, HeadlessApp, Query};
use rui::{AccessRole, Size};

pub const WIDTH: f32 = 1200.0;
pub const HEIGHT: f32 = 760.0;
/// 2025-03-14 12:00 UTC.
pub const NOW: i64 = 1_741_953_600;
pub const ROOT: &str = "/projects/harbor";

const FORECAST: &str = "diff --git a/src/forecast.rs b/src/forecast.rs
index 1111111..2222222 100644
--- a/src/forecast.rs
+++ b/src/forecast.rs
@@ -1,9 +1,11 @@
 use std::time::Duration;
 
 /// How long a forecast stays fresh.
-const MAX_AGE: Duration = Duration::from_secs(600);
+const MAX_AGE: Duration = Duration::from_secs(900);
 
 pub struct Forecast {
     pub station: String,
+    pub wind_knots: u16,
+    pub gusts_knots: Option<u16>,
     pub celsius: f32,
 }
@@ -24,7 +26,7 @@ impl Forecast {
     pub fn summary(&self) -> String {
-        format!(\"{} {:.0}°\", self.station, self.celsius)
+        format!(\"{} {:.0}° {} kn\", self.station, self.celsius, self.wind_knots)
     }
 }
 // end of module
";

const STAGED: &str = "diff --git a/README.md b/README.md
index 1111111..2222222 100644
--- a/README.md
+++ b/README.md
@@ -1,3 +1,4 @@
 # Harbor
 
 Weather for small harbors.
+Wind is shown in knots.
";

/// What the fake repository holds and what was done with it.
#[derive(Default)]
pub struct Data {
    pub snapshot: Snapshot,
    pub commits: Vec<CommitSummary>,
    pub actions: Vec<Action>,
    pub queries: Vec<LogQuery>,
    pub snapshots_read: usize,
    pub diffs_read: Vec<DiffTarget>,
    /// The next action fails with this.
    pub fail_next: Option<GitError>,
    /// Replaces every diff.
    pub diff: Option<FileDiff>,
}

#[derive(Clone, Default)]
pub struct FakeRepo {
    pub root: PathBuf,
    pub data: Arc<Mutex<Data>>,
}

impl FakeRepo {
    pub fn with<R>(&self, f: impl FnOnce(&mut Data) -> R) -> R {
        f(&mut self.data.lock().expect("fake data"))
    }

    pub fn actions(&self) -> Vec<Action> {
        self.with(|data| data.actions.clone())
    }
}

fn move_files(
    from: &mut Vec<FileChange>,
    to: &mut Vec<FileChange>,
    pick: impl Fn(&FileChange) -> bool,
) {
    let (moved, kept): (Vec<_>, Vec<_>) = std::mem::take(from).into_iter().partition(pick);
    *from = kept;
    for mut file in moved {
        if file.kind == ChangeKind::Untracked {
            file.kind = ChangeKind::Added;
        }
        to.retain(|other| other.path != file.path);
        to.push(file);
    }
    to.sort_by(|a, b| a.path.cmp(&b.path));
}

impl Repository for FakeRepo {
    fn root(&self) -> &Path {
        &self.root
    }

    fn snapshot(&self) -> Result<Snapshot, GitError> {
        self.with(|data| {
            data.snapshots_read += 1;
            Ok(data.snapshot.clone())
        })
    }

    fn diff(&self, target: &DiffTarget) -> Result<FileDiff, GitError> {
        self.with(|data| {
            data.diffs_read.push(target.clone());
            if let Some(diff) = &data.diff {
                return Ok(diff.clone());
            }
            let file = target.file();
            let text = match file.path.display().as_str() {
                "src/forecast.rs" => FORECAST.to_string(),
                "README.md" => STAGED.to_string(),
                path => format!(
                    "diff --git a/{path} b/{path}\n--- a/{path}\n+++ b/{path}\n@@ -1 +1 @@\n-old line of {path}\n+new line of {path}\n"
                ),
            };
            Ok(parse_diff(text.as_bytes()))
        })
    }

    fn log(&self, query: &LogQuery) -> Result<Vec<CommitSummary>, GitError> {
        self.with(|data| {
            data.queries.push(query.clone());
            let search = query.search.to_lowercase();
            Ok(data
                .commits
                .iter()
                .filter(|commit| commit.subject.to_lowercase().contains(&search))
                .skip(query.skip)
                .take(query.limit)
                .cloned()
                .collect())
        })
    }

    fn commit_detail(&self, id: &str) -> Result<CommitDetail, GitError> {
        self.with(|data| {
            let summary = data
                .commits
                .iter()
                .find(|commit| commit.id == id)
                .cloned()
                .ok_or_else(|| GitError::Io(String::from("unknown commit")))?;
            Ok(CommitDetail {
                summary,
                body: String::from(
                    "Gusts are optional because older stations do not report them.\n\nThe summary line now ends with the wind speed.",
                ),
                files: vec![
                    FileChange::new("src/forecast.rs", ChangeKind::Modified),
                    FileChange::new("src/station/wind.rs", ChangeKind::Added),
                ],
            })
        })
    }

    fn head_message(&self) -> Result<String, GitError> {
        Ok(String::from(
            "Show wind speed\n\nAsked for by the harbor master.\n",
        ))
    }

    fn run(&self, action: &Action, _cancel: &CancelToken) -> Result<(), GitError> {
        self.with(|data| {
            data.actions.push(action.clone());
            if let Some(error) = data.fail_next.take() {
                return Err(error);
            }
            let status = &mut data.snapshot.status;
            match action {
                Action::Stage(paths) => move_files(&mut status.unstaged, &mut status.staged, |f| {
                    paths.contains(&f.path)
                }),
                Action::StageAll => {
                    move_files(&mut status.unstaged, &mut status.staged, |_| true);
                }
                Action::Unstage(paths) => {
                    move_files(&mut status.staged, &mut status.unstaged, |f| {
                        paths.contains(&f.path)
                    });
                }
                Action::UnstageAll => {
                    move_files(&mut status.staged, &mut status.unstaged, |_| true);
                }
                Action::Discard(files) => status
                    .unstaged
                    .retain(|f| !files.iter().any(|other| other.path == f.path)),
                Action::Commit { .. } => {
                    status.staged.clear();
                    status.head.ahead += 1;
                    status.head.oid = Some(format!("{:040x}", data.actions.len()));
                }
                Action::Switch(name) => {
                    status.head.branch = Some(name.clone());
                    status.head.upstream = None;
                    for branch in &mut data.snapshot.branches {
                        branch.current = !branch.remote && &branch.name == name;
                    }
                }
                Action::CreateBranch { name, .. } => {
                    status.head.branch = Some(name.clone());
                    status.head.upstream = None;
                    for branch in &mut data.snapshot.branches {
                        branch.current = false;
                    }
                    data.snapshot.branches.push(branch(name, false, true));
                }
                Action::DeleteBranch { name, .. } => {
                    data.snapshot.branches.retain(|b| &b.name != name);
                }
                Action::Push => status.head.ahead = 0,
                Action::Pull => status.head.behind = 0,
                _ => {}
            }
            Ok(())
        })
    }
}

/// Opens every folder as the same fake repository, except `/missing`.
pub struct FakeBackend {
    pub repo: FakeRepo,
}

impl Backend for FakeBackend {
    fn open(&self, path: &Path) -> Result<Arc<dyn Repository>, GitError> {
        if path == Path::new("/missing") {
            return Err(GitError::NotARepository(String::from(
                "fatal: not a git repository",
            )));
        }
        Ok(Arc::new(FakeRepo {
            root: path.to_path_buf(),
            data: self.repo.data.clone(),
        }))
    }
}

pub fn branch(name: &str, remote: bool, current: bool) -> Branch {
    Branch {
        name: name.to_string(),
        remote,
        current,
        upstream: None,
        ahead: 0,
        behind: 0,
        gone: false,
    }
}

pub fn commit(index: usize, subject: &str) -> CommitSummary {
    let id = format!("{:07x}{:033x}", 0x9a3_f000 - index, index);
    CommitSummary {
        short: id[..7].to_string(),
        id,
        author: ["Mara Lind", "Jonas Feld", "Ida Brandt"][index % 3].to_string(),
        email: String::from("dev@example.com"),
        time: NOW - 5_400 * (index as i64 * index as i64 + 1),
        date: String::from("2025-03-14 10:30"),
        parents: vec![format!("{:040x}", index + 1)],
        refs: match index {
            0 => vec![RefName::Current(String::from("feature/wind"))],
            2 => vec![
                RefName::Branch(String::from("main")),
                RefName::Remote(String::from("origin/main")),
            ],
            6 => vec![RefName::Tag(String::from("v0.3.0"))],
            _ => Vec::new(),
        },
        subject: subject.to_string(),
    }
}

/// A repository with changes on a feature branch.
pub fn sample() -> Data {
    let subjects = [
        "Show wind speed in the summary",
        "Cache forecasts for fifteen minutes",
        "Release 0.3.0",
        "Read station names from the config file",
        "Fix the temperature of stations below zero",
        "Add a tide table",
        "Retry a failed request once",
        "Document the config file",
        "Start the project",
    ];
    Data {
        snapshot: Snapshot {
            status: Status {
                head: Head {
                    oid: Some(format!("{:040x}", 7)),
                    branch: Some(String::from("feature/wind")),
                    upstream: Some(String::from("origin/feature/wind")),
                    ahead: 2,
                    behind: 1,
                },
                staged: vec![FileChange::new("README.md", ChangeKind::Modified)],
                unstaged: vec![
                    FileChange::new("assets/flag.svg", ChangeKind::Deleted),
                    FileChange::new("src/forecast.rs", ChangeKind::Modified),
                    FileChange::new("src/station/wind.rs", ChangeKind::Untracked),
                ],
            },
            branches: vec![
                branch("feature/wind", false, true),
                branch("fix/tide-table", false, false),
                branch("main", false, false),
                branch("origin/feature/wind", true, false),
                branch("origin/main", true, false),
            ],
            remotes: vec![String::from("origin")],
            merging: false,
        },
        commits: subjects
            .iter()
            .enumerate()
            .map(|(index, subject)| commit(index, subject))
            .collect(),
        ..Data::default()
    }
}

pub fn named(role: AccessRole, name: &str) -> Query {
    Query {
        role: Some(role),
        ..Query::by_name(name)
    }
}

type Job = Box<dyn FnOnce() + Send>;

/// The app in a headless window over the fake repository. No job runs until
/// the test lets it.
pub struct Ui {
    pub app: HeadlessApp,
    pub state: AppState,
    pub repo: FakeRepo,
    jobs: Rc<RefCell<Vec<Job>>>,
}

impl Ui {
    /// Starts with no repository open. Returns `None` without a GPU adapter
    /// (unless `CI` or `RUI_REQUIRE_GPU` force one).
    pub fn start(data: Data) -> Option<Self> {
        Self::with_store(data, ConfigStore::in_memory())
    }

    pub fn with_store(data: Data, store: ConfigStore) -> Option<Self> {
        let repo = FakeRepo {
            root: PathBuf::from(ROOT),
            data: Arc::new(Mutex::new(data)),
        };
        let jobs: Rc<RefCell<Vec<Job>>> = Rc::default();
        let queue = jobs.clone();
        let runner: BlockingRunner = Rc::new(move |job| queue.borrow_mut().push(job));
        let state = AppState::new(Arc::new(FakeBackend { repo: repo.clone() }), runner, store)
            .with_time(NOW);
        let view = app_view(state.clone());
        let app = match HeadlessApp::new(Size::new(WIDTH, HEIGHT), 1.0, view) {
            Ok(app) => app,
            Err(error) => {
                if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some()
                {
                    panic!("git-client headless test requires a wgpu adapter: {error}");
                }
                eprintln!("skipping headless test: {error}");
                return None;
            }
        };
        let mut ui = Self {
            app,
            state,
            repo,
            jobs,
        };
        ui.settle();
        Some(ui)
    }

    /// Starts with the sample repository open.
    pub fn open(data: Data) -> Option<Self> {
        let mut ui = Self::start(data)?;
        ui.state.open(PathBuf::from(ROOT));
        ui.settle();
        Some(ui)
    }

    /// Lets time pass so that timers run and frames are drawn.
    pub fn frame(&mut self) {
        self.app
            .advance_time(Duration::from_millis(16))
            .expect("frame");
    }

    pub fn pending(&self) -> usize {
        self.jobs.borrow().len()
    }

    pub fn run_job(&mut self, index: usize) {
        let job = self.jobs.borrow_mut().remove(index);
        job();
        self.frame();
    }

    /// Runs jobs and frames until nothing is left to do.
    pub fn settle(&mut self) {
        for _ in 0..50 {
            self.frame();
            let jobs: Vec<Job> = std::mem::take(&mut *self.jobs.borrow_mut());
            if jobs.is_empty() {
                // Closing overlays swallow input until their animation ends.
                self.app
                    .wait_for_animations(Duration::from_millis(600))
                    .ok();
                self.frame();
                if self.pending() == 0 {
                    return;
                }
            }
            for job in jobs {
                job();
            }
        }
        panic!("the app does not come to rest");
    }

    pub fn advance(&mut self, duration: Duration) {
        self.app.advance_time(duration).expect("advance");
    }

    pub fn find(&mut self, query: Query) -> Vec<Element> {
        self.app.query(&query).expect("query")
    }

    pub fn has(&mut self, query: Query) -> bool {
        !self.find(query).is_empty()
    }

    pub fn shows(&mut self, text: &str) -> bool {
        self.has(Query::by_text(text))
    }

    pub fn click_id(&mut self, id: &str) {
        self.app.click(Query::by_test_id(id)).expect(id);
        self.settle();
    }

    /// Clicks the button with this name.
    pub fn click_name(&mut self, name: &str) {
        self.app.click(named(AccessRole::Button, name)).expect(name);
        self.settle();
    }

    /// What the text field with this name holds.
    pub fn field(&mut self, name: &str) -> String {
        self.app
            .query_one(&Query::by_name(name))
            .expect(name)
            .value
            .unwrap_or_default()
    }

    pub fn key(&mut self, key: &str) {
        self.app.key(key).expect(key);
        self.settle();
    }

    /// A key with the command modifier of the platform.
    ///
    /// Follows [`TextPlatform::default`], not the compile target, so the key
    /// matches the shortcuts of an app whose tests pinned another platform.
    pub fn command(&mut self, key: &str, shift: bool) {
        let mac = matches!(
            rui::shortcut::TextPlatform::default(),
            rui::shortcut::TextPlatform::MacOs
        );
        let modifiers = Modifiers {
            meta: mac,
            control: !mac,
            shift,
            ..Modifiers::default()
        };
        self.app.key_with(key, modifiers).expect(key);
        self.settle();
    }

    pub fn type_text(&mut self, text: &str) {
        self.app.type_text(text).expect("type");
        self.settle();
    }
}
