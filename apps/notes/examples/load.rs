//! Times the app on a generated folder of 5,000 notes: the scan, rescans,
//! search, and what the window does with the result.
//!
//! `cargo run --release -p notes --example load -- [number of notes]`

use std::cell::RefCell;
use std::fs;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use notes::{AppState, BlockingRunner, app_view};
use rui::events::{InputEvent, Modifiers, WindowEvent};
use rui::geom::Size;
use rui::test::{HeadlessApp, Query, TestError};

const WORDS: [&str; 12] = [
    "garden", "harbor", "meeting", "sketch", "winter", "budget", "journal", "idea", "recipe",
    "travel", "review", "plan",
];

fn generate(folder: &Path, count: usize) -> std::io::Result<u64> {
    let mut bytes = 0;
    for number in 0..count {
        let directory = folder.join(format!("topic-{:02}", number % 50));
        fs::create_dir_all(&directory)?;
        let mut text = format!(
            "# Note {number}\n\nSee [[Note {}]].\n\n",
            (number * 7 + 1) % count
        );
        // Between about 0.3 and 6 KB, the same on every run.
        for line in 0..(number % 40 + 3) {
            let word = WORDS[(number + line * 5) % WORDS.len()];
            let other = WORDS[(number * 3 + line) % WORDS.len()];
            text.push_str(&format!(
                "- [ ] the {word} and the {other}, line {line} of it\n"
            ));
        }
        if number % 500 == 0 {
            text.push_str("Über den Wolken: the lighthouse.\n");
        }
        bytes += text.len() as u64;
        fs::write(directory.join(format!("Note {number}.md")), text)?;
    }
    Ok(bytes)
}

/// Runs jobs in place and keeps how long each took.
fn timed(times: Rc<RefCell<Vec<Duration>>>) -> BlockingRunner {
    Rc::new(move |job| {
        let start = Instant::now();
        job();
        times.borrow_mut().push(start.elapsed());
    })
}

fn report(name: &str, mut times: Vec<Duration>) {
    times.sort();
    let Some(median) = times.get(times.len() / 2) else {
        println!("{name:<44} no runs");
        return;
    };
    println!(
        "{name:<44} median {:>8.1} ms   worst {:>8.1} ms",
        median.as_secs_f64() * 1e3,
        times[times.len() - 1].as_secs_f64() * 1e3,
    );
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let count = std::env::args()
        .nth(1)
        .and_then(|count| count.parse().ok())
        .unwrap_or(5_000);
    let folder = std::env::temp_dir().join(format!("notes-load-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    let bytes = generate(&folder, count)?;
    println!("{count} notes in 50 folders, {} KB", bytes / 1024);
    let result = measure(&folder, count);
    fs::remove_dir_all(&folder)?;
    Ok(result?)
}

fn measure(folder: &Path, count: usize) -> Result<(), TestError> {
    let jobs: Rc<RefCell<Vec<Duration>>> = Rc::default();
    let take = |jobs: &Rc<RefCell<Vec<Duration>>>| std::mem::take(&mut *jobs.borrow_mut());

    let state = AppState::new(timed(Rc::clone(&jobs)), None);
    assert!(state.open_folder(folder), "the folder opens");
    report("first scan (worker)", take(&jobs));

    let start = Instant::now();
    let mut app = HeadlessApp::new(Size::new(1180.0, 760.0), 2.0, app_view(state.clone()))?;
    app.screenshot()?;
    report("window with the tree, first picture", vec![start.elapsed()]);

    let mut rescans = Vec::new();
    for _ in 0..5 {
        app.input(InputEvent::Window(WindowEvent::Focused(false)))?;
        app.input(InputEvent::Window(WindowEvent::Focused(true)))?;
        rescans.extend(take(&jobs));
    }
    report("rescan on focus, nothing changed (worker)", rescans);

    let primary = if cfg!(target_os = "macos") {
        Modifiers {
            meta: true,
            ..Modifiers::default()
        }
    } else {
        Modifiers {
            control: true,
            ..Modifiers::default()
        }
    };
    // "Work" is input, state and layout; a picture adds rendering and reading
    // the pixels back, which a window does not do.
    let pause = Duration::from_millis(200);

    app.key_with(
        "f",
        Modifiers {
            shift: true,
            ..primary
        },
    )?;
    app.advance_time(pause)?;
    take(&jobs);
    let mut searches = Vec::new();
    let mut work = Vec::new();
    for letter in "lighthouse".chars() {
        app.type_text(letter.to_string())?;
        let start = Instant::now();
        app.advance_time(pause)?;
        let jobs_took = take(&jobs);
        work.push(start.elapsed() - jobs_took.iter().sum::<Duration>());
        searches.extend(jobs_took);
    }
    report("full-text search (worker)", searches);
    report("showing the results (work)", work);
    app.key("Escape")?;
    app.advance_time(pause)?;

    app.key_with("p", primary)?;
    app.advance_time(pause)?;
    let mut work = Vec::new();
    for letter in format!("note {}", count * 4 / 5).chars() {
        let start = Instant::now();
        app.type_text(letter.to_string())?;
        work.push(start.elapsed());
    }
    report("quick open, one key (work)", work);
    let start = Instant::now();
    app.key("Enter")?;
    app.advance_time(pause)?;
    report("open the chosen note (work)", vec![start.elapsed()]);
    take(&jobs);
    app.screenshot()?;
    assert!(!app.query(&Query::by_test_id("editor"))?.is_empty());

    let mut work = Vec::new();
    let mut pictures = Vec::new();
    let mut saved = Vec::new();
    for _ in 0..20 {
        let start = Instant::now();
        app.type_text("x")?;
        work.push(start.elapsed());
        app.screenshot()?;
        pictures.push(start.elapsed());
        // Past the autosave: the write, the index update and what follows.
        let start = Instant::now();
        app.advance_time(Duration::from_millis(800))?;
        saved.push(start.elapsed());
        take(&jobs);
    }
    report("typing in a note, one key (work)", work);
    report("typing in a note, one key to picture", pictures);
    report("autosave and what follows it (work)", saved);

    state.menu("show-split");
    let start = Instant::now();
    app.advance_time(pause)?;
    app.screenshot()?;
    report("switch to split view", vec![start.elapsed()]);
    Ok(())
}
