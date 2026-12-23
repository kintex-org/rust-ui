//! What the app does when it is used, over the fake repository.

#[path = "support/fake.rs"]
mod fake;

use std::time::Duration;

use fake::{ROOT, Ui, commit, named, sample};
use git_client::config::ConfigStore;
use git_client::git::{Action, DiffBody, FileDiff, GitError, HunkMode, RepoPath};
use rui::AccessRole;
use rui::events::{FileDropEvent, InputEvent, WindowEvent};
use rui::geom::Point;
use rui::test::Query;

fn path(path: &str) -> RepoPath {
    RepoPath::new(path)
}

fn failed(command: &str, stderr: &str) -> GitError {
    GitError::Failed {
        command: command.to_string(),
        stderr: stderr.to_string(),
    }
}

#[test]
fn the_start_screen_opens_a_dropped_folder_and_remembers_it() {
    let Some(mut ui) = Ui::start(sample()) else {
        return;
    };
    assert!(ui.shows("Open a repository"));
    ui.app
        .input(InputEvent::FileDrop(FileDropEvent::Dropped {
            paths: vec![ROOT.into()],
            position: Point::new(300.0, 300.0),
        }))
        .expect("drop");
    ui.settle();
    assert_eq!(ui.state.repository_root(), Some(ROOT.into()));
    assert!(ui.has(Query::by_test_id("file-list")));
    assert!(!ui.shows("Open a repository"));
}

#[test]
fn a_folder_that_is_no_repository_is_explained() {
    let Some(mut ui) = Ui::start(sample()) else {
        return;
    };
    ui.state.open("/missing".into());
    ui.settle();
    assert!(ui.has(Query::by_test_id("open-error")));
    assert_eq!(ui.state.repository_root(), None);
}

#[test]
fn the_open_button_asks_for_a_folder() {
    let Some(mut ui) = Ui::start(sample()) else {
        return;
    };
    ui.click_id("open-repository");
    ui.app
        .respond_open_dialog(Ok(Some(vec![ROOT.into()])))
        .expect("answer");
    ui.settle();
    assert_eq!(ui.state.repository_root(), Some(ROOT.into()));
}

#[test]
fn recent_repositories_survive_a_restart() {
    let dir = std::env::temp_dir().join(format!("git-client-recent-{}", std::process::id()));
    let file = dir.join("settings");
    {
        let Some(mut ui) = Ui::with_store(sample(), ConfigStore::at(file.clone())) else {
            return;
        };
        ui.state.open(ROOT.into());
        ui.settle();
    }
    let Some(mut ui) = Ui::with_store(sample(), ConfigStore::at(file)) else {
        return;
    };
    ui.click_name(&format!("Open {ROOT}"));
    assert_eq!(ui.state.repository_root(), Some(ROOT.into()));
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn files_are_staged_and_unstaged_from_their_rows_and_by_keyboard() {
    let Some(mut ui) = Ui::open(sample()) else {
        return;
    };
    ui.click_id("unstaged-src/forecast.rs");
    ui.key("Space");
    assert_eq!(
        ui.repo.actions(),
        [Action::Stage(vec![path("src/forecast.rs")])]
    );
    // The selection moves on to the neighbor in the same list.
    assert!(ui.has(Query::by_test_id("staged-src/forecast.rs")));
    ui.click_id("toggle-src/station/wind.rs");
    assert_eq!(
        ui.repo.actions().last(),
        Some(&Action::Stage(vec![path("src/station/wind.rs")]))
    );
    ui.click_id("staged-README.md");
    ui.click_id("toggle-file");
    assert_eq!(
        ui.repo.actions().last(),
        Some(&Action::Unstage(vec![path("README.md")]))
    );
    ui.click_id("stage-all");
    assert_eq!(ui.repo.actions().last(), Some(&Action::StageAll));
    ui.command("u", true);
    assert_eq!(ui.repo.actions().last(), Some(&Action::UnstageAll));
}

#[test]
fn arrows_walk_the_files_and_the_diff_follows() {
    let Some(mut ui) = Ui::open(sample()) else {
        return;
    };
    ui.click_id("unstaged-assets/flag.svg");
    ui.key("ArrowDown");
    assert!(ui.shows("Stage file"));
    assert!(ui.has(Query::by_name("Discard hunk")));
    let read = ui.repo.with(|data| data.diffs_read.clone());
    assert_eq!(
        read.last().map(|target| target.file().path.clone()),
        Some(path("src/forecast.rs"))
    );
    ui.key("ArrowUp");
    ui.key("ArrowUp");
    // Above the first unstaged file comes the staged one.
    assert!(ui.shows("Unstage file"));
}

#[test]
fn one_hunk_is_staged_by_button_and_by_key() {
    let Some(mut ui) = Ui::open(sample()) else {
        return;
    };
    ui.click_id("unstaged-src/forecast.rs");
    ui.click_id("hunk-1");
    let actions = ui.repo.actions();
    let [Action::ApplyHunk { patch, mode }] = actions.as_slice() else {
        panic!("expected one hunk, got {actions:?}");
    };
    assert_eq!(*mode, HunkMode::Stage);
    let patch = String::from_utf8_lossy(patch);
    assert!(patch.contains("@@ -24,7 +26,7 @@"), "{patch}");
    assert!(!patch.contains("MAX_AGE"), "{patch}");

    ui.app.click(Query::by_name("Diff")).expect("diff");
    ui.settle();
    ui.key("[");
    ui.key("s");
    let actions = ui.repo.actions();
    let Some(Action::ApplyHunk { patch, .. }) = actions.last() else {
        panic!("expected a hunk, got {actions:?}");
    };
    assert!(String::from_utf8_lossy(patch).contains("MAX_AGE"));
}

#[test]
fn discarding_asks_first() {
    let Some(mut ui) = Ui::open(sample()) else {
        return;
    };
    ui.click_id("unstaged-src/forecast.rs");
    ui.key("Delete");
    assert!(ui.shows("Discard changes in forecast.rs?"));
    ui.key("Escape");
    assert!(!ui.shows("Discard changes in forecast.rs?"));
    ui.click_id("discard-hunk-0");
    assert!(ui.shows("Discard this hunk?"));
    ui.click_name("Cancel");
    assert_eq!(ui.repo.actions(), []);

    ui.click_id("discard-file");
    ui.click_name("Discard changes");
    let actions = ui.repo.actions();
    assert!(
        matches!(actions.as_slice(), [Action::Discard(files)] if files[0].path == path("src/forecast.rs")),
        "{actions:?}"
    );

    ui.click_id("discard-all");
    assert!(ui.shows("Discard all changes?"));
    ui.key("Escape");
    assert_eq!(ui.repo.actions().len(), 1);
}

#[test]
fn committing_sends_subject_and_body_and_clears_the_draft() {
    let Some(mut ui) = Ui::open(sample()) else {
        return;
    };
    // Nothing happens without a subject.
    ui.command("Enter", false);
    assert_eq!(ui.repo.actions(), []);
    ui.app
        .click(Query::by_name("Commit subject"))
        .expect("subject");
    ui.type_text("Explain the units");
    ui.app
        .click(Query::by_name("Commit description"))
        .expect("body");
    ui.type_text("Knots, not km/h.");
    ui.command("Enter", false);
    assert_eq!(
        ui.repo.actions(),
        [Action::Commit {
            message: String::from("Explain the units\n\nKnots, not km/h.\n"),
            amend: false,
        }]
    );
    assert!(ui.shows("Committed to feature/wind"));
    assert_eq!(ui.field("Commit subject"), "");
    assert_eq!(ui.field("Commit description"), "");
}

#[test]
fn amending_shows_the_last_message_and_gives_the_draft_back() {
    let Some(mut ui) = Ui::open(sample()) else {
        return;
    };
    ui.app
        .click(Query::by_name("Commit subject"))
        .expect("subject");
    ui.type_text("Draft");
    ui.app
        .click(named(AccessRole::Checkbox, "Amend last commit"))
        .expect("amend");
    ui.settle();
    assert_eq!(ui.field("Commit subject"), "Show wind speed");
    assert_eq!(
        ui.field("Commit description"),
        "Asked for by the harbor master."
    );
    ui.app
        .click(named(AccessRole::Checkbox, "Amend last commit"))
        .expect("amend");
    ui.settle();
    assert_eq!(ui.field("Commit subject"), "Draft");
    ui.app
        .click(named(AccessRole::Checkbox, "Amend last commit"))
        .expect("amend");
    ui.settle();
    ui.click_id("commit");
    assert!(
        matches!(
            ui.repo.actions().as_slice(),
            [Action::Commit { amend: true, .. }]
        ),
        "{:?}",
        ui.repo.actions()
    );
}

#[test]
fn a_failed_action_shows_what_git_said() {
    let mut data = sample();
    data.fail_next = Some(failed(
        "git push",
        " ! [rejected] feature/wind -> feature/wind (fetch first)",
    ));
    let Some(mut ui) = Ui::open(data) else {
        return;
    };
    ui.click_id("push");
    assert!(ui.shows("Push failed"));
    assert!(ui.shows("The remote has commits you do not have. Pull first, then push again."));
    assert!(ui.has(Query::by_test_id("error-detail")));
    ui.click_id("error-close");
    assert!(!ui.shows("Push failed"));
    ui.click_id("push");
    assert!(ui.shows("Pushed feature/wind"));
}

#[test]
fn a_cancelled_action_is_no_error() {
    let mut data = sample();
    data.fail_next = Some(GitError::Cancelled);
    let Some(mut ui) = Ui::open(data) else {
        return;
    };
    ui.click_id("fetch");
    assert!(ui.shows("Fetch cancelled"));
    assert!(!ui.has(Query::by_test_id("error-dialog")));
}

#[test]
fn actions_run_one_after_another() {
    let Some(mut ui) = Ui::open(sample()) else {
        return;
    };
    ui.state.command("fetch");
    ui.state.command("pull");
    ui.frame();
    assert_eq!(ui.pending(), 1, "the second action waits for the first");
    assert!(ui.has(Query::by_test_id("cancel")));
    ui.settle();
    assert_eq!(ui.repo.actions(), [Action::Fetch, Action::Pull]);
}

#[test]
fn branches_are_switched_created_and_deleted() {
    let Some(mut ui) = Ui::open(sample()) else {
        return;
    };
    ui.click_name("main");
    assert_eq!(ui.repo.actions(), [Action::Switch(String::from("main"))]);

    ui.command("n", true);
    assert!(ui.has(Query::by_test_id("branch-dialog")));
    ui.type_text("-bad");
    ui.key("Enter");
    assert!(ui.shows("A branch name cannot start with a dash."));
    for _ in 0..4 {
        ui.key("Backspace");
    }
    ui.type_text("feature/tides");
    ui.key("Enter");
    assert_eq!(
        ui.repo.actions().last(),
        Some(&Action::CreateBranch {
            name: String::from("feature/tides"),
            switch: true,
        })
    );
}

#[test]
fn deleting_a_branch_is_confirmed_twice_when_unmerged() {
    let Some(mut ui) = Ui::open(sample()) else {
        return;
    };
    // Focus the row without switching, then ask to delete it.
    let row = ui
        .app
        .query_one(&named(AccessRole::Button, "fix/tide-table"))
        .expect("row");
    ui.app
        .tree_mut()
        .handle()
        .request_focus(row.node_id(), true);
    ui.settle();
    ui.key("Delete");
    assert!(ui.shows("Delete branch fix/tide-table?"));
    ui.repo.with(|data| {
        data.fail_next = Some(failed(
            "git branch",
            "error: the branch 'fix/tide-table' is not fully merged",
        ));
    });
    ui.click_name("Delete branch");
    assert!(ui.shows("Delete the unmerged branch fix/tide-table?"));
    ui.click_name("Delete anyway");
    assert_eq!(
        ui.repo.actions().last(),
        Some(&Action::DeleteBranch {
            name: String::from("fix/tide-table"),
            force: true,
        })
    );
    assert!(!ui.has(named(AccessRole::Button, "fix/tide-table")));
}

#[test]
fn history_is_read_in_pages_and_searched_after_a_pause() {
    let mut data = sample();
    data.commits = (0..450)
        .map(|index| commit(index, &format!("Change number {index}")))
        .collect();
    let Some(mut ui) = Ui::open(data) else {
        return;
    };
    ui.command("2", false);
    assert!(ui.has(Query::by_test_id("commit-detail")));
    assert!(ui.shows("2 files changed"));
    assert_eq!(ui.repo.with(|data| data.queries.len()), 1);

    ui.app.click(Query::by_name("Commits")).ok();
    ui.settle();
    ui.key("End");
    ui.settle();
    ui.key("End");
    let skips: Vec<usize> = ui
        .repo
        .with(|data| data.queries.iter().map(|query| query.skip).collect());
    assert_eq!(skips, [0, 200, 400]);

    ui.command("f", false);
    ui.type_text("number 44");
    assert_eq!(
        ui.repo.with(|data| data.queries.len()),
        3,
        "not while typing"
    );
    ui.advance(Duration::from_millis(300));
    ui.settle();
    assert_eq!(
        ui.repo
            .with(|data| data.queries.last().map(|q| q.search.clone())),
        Some(String::from("number 44"))
    );
    // 44 and 440 to 449.
    assert!(ui.shows("Change number 440"));
    assert!(!ui.shows("Change number 12"));

    ui.type_text("zzz");
    ui.advance(Duration::from_millis(300));
    ui.settle();
    assert!(ui.shows("No matching commits"));
}

#[test]
fn a_commit_shows_its_message_files_and_diff() {
    let Some(mut ui) = Ui::open(sample()) else {
        return;
    };
    ui.click_name("History");
    assert!(ui.has(Query::by_test_id("detail-subject")));
    ui.click_id("commit-file-src/station/wind.rs");
    let read = ui.repo.with(|data| data.diffs_read.clone());
    assert_eq!(
        read.last().map(|target| target.file().path.clone()),
        Some(path("src/station/wind.rs"))
    );
    // A commit cannot be changed.
    assert!(!ui.has(Query::by_test_id("toggle-file")));
    assert!(!ui.shows("Stage hunk"));
    ui.click_id("copy-hash");
    assert!(ui.shows("Copied"));
}

#[test]
fn late_answers_for_an_earlier_selection_are_dropped() {
    let Some(mut ui) = Ui::open(sample()) else {
        return;
    };
    ui.app
        .click(Query::by_test_id("unstaged-src/forecast.rs"))
        .expect("first");
    ui.app
        .click(Query::by_test_id("unstaged-src/station/wind.rs"))
        .expect("second");
    ui.frame();
    let waiting = ui.pending();
    assert!(waiting >= 2);
    // The newest answer arrives first, the older ones after it.
    for index in (0..waiting).rev() {
        ui.run_job(index);
    }
    ui.settle();
    // The header names the file of the diff that is shown.
    assert!(ui.shows("src/station/wind.rs"));
    assert!(!ui.shows("src/forecast.rs"));
}

#[test]
fn the_status_is_read_again_when_the_window_gets_the_focus() {
    let Some(mut ui) = Ui::open(sample()) else {
        return;
    };
    ui.click_id("unstaged-src/forecast.rs");
    ui.repo.with(|data| data.snapshot.status.unstaged.clear());
    let before = ui.repo.with(|data| data.snapshots_read);
    for focused in [false, true] {
        ui.app
            .input(InputEvent::Window(WindowEvent::Focused(focused)))
            .expect("focus");
        ui.settle();
    }
    assert_eq!(ui.repo.with(|data| data.snapshots_read), before + 1);
    assert!(!ui.has(Query::by_test_id("unstaged-src/forecast.rs")));
}

#[test]
fn the_window_focus_is_noticed_before_anything_was_clicked() {
    let Some(mut ui) = Ui::open(sample()) else {
        return;
    };
    let before = ui.repo.with(|data| data.snapshots_read);
    for focused in [false, true] {
        ui.app
            .input(InputEvent::Window(WindowEvent::Focused(focused)))
            .expect("focus");
        ui.settle();
    }
    assert_eq!(ui.repo.with(|data| data.snapshots_read), before + 1);
}

#[test]
fn a_file_with_staged_and_unstaged_changes_is_counted_once() {
    let Some(mut ui) = Ui::open(sample()) else {
        return;
    };
    assert!(ui.has(Query::by_name("4 changed files")));
    ui.repo.with(|data| {
        let partly = data.snapshot.status.staged[0].clone();
        data.snapshot.status.unstaged.push(partly);
    });
    ui.command("r", false);
    assert!(ui.has(Query::by_test_id("unstaged-README.md")));
    assert!(ui.has(Query::by_name("4 changed files")));
}

#[test]
fn the_palette_runs_commands_and_switches_branches() {
    let Some(mut ui) = Ui::open(sample()) else {
        return;
    };
    ui.command("k", false);
    ui.type_text("show history");
    ui.key("Enter");
    assert!(ui.has(Query::by_test_id("commit-list")));
    ui.command("k", false);
    ui.type_text("switch to main");
    ui.key("Enter");
    assert_eq!(ui.repo.actions(), [Action::Switch(String::from("main"))]);
}

#[test]
fn files_without_lines_to_show_say_why() {
    for (body, title) in [
        (DiffBody::Binary, "Binary file"),
        (DiffBody::TooLarge, "Too large to show"),
        (DiffBody::Conflict, "Merge conflict"),
        (DiffBody::Text(Vec::new()), "No lines changed"),
    ] {
        let mut data = sample();
        data.diff = Some(FileDiff::notice(body));
        let Some(ui) = Ui::open(data).as_mut().map(|ui| ui.shows(title)) else {
            return;
        };
        assert!(ui, "{title}");
    }
}

#[test]
fn a_clean_work_tree_and_an_empty_history_are_said() {
    let mut data = sample();
    data.snapshot.status.staged.clear();
    data.snapshot.status.unstaged.clear();
    data.commits.clear();
    let Some(mut ui) = Ui::open(data) else {
        return;
    };
    assert!(ui.shows("Working tree clean"));
    assert!(ui.shows("No file selected"));
    ui.command("2", false);
    assert!(ui.shows("No commits yet"));
    assert!(ui.shows("No commit selected"));
}

#[test]
fn controls_have_roles_and_names() {
    let Some(mut ui) = Ui::open(sample()) else {
        return;
    };
    for name in [
        "Command palette",
        "Switch theme",
        "Refresh",
        "Changed files",
        "Stage file",
        "Commit subject",
        "Commit description",
        "Amend last commit",
    ] {
        assert!(ui.has(Query::by_name(name)), "{name}");
    }
    let options = ui.find(Query::by_role(AccessRole::Option));
    assert_eq!(options.len(), 4);
}
