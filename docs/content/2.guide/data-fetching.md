---
title: "Loading data in the background"
order: 4
---

# Loading data in the background

`apps/git-client` reads a repository by running the installed git, and every
one of those calls blocks. This guide takes its way of doing that apart. Start
it on any repository:

```bash
cargo run --release -p git-client -- /path/to/repo
```

The excerpts marked with a file name are copied from the app and leave out
their surroundings. The other examples are complete programs.

## The threading model

The UI thread must not block, or input and frames stall. Work that waits (a
subprocess, a file, a socket) runs on a worker thread, and its result comes
back to the UI thread through a signal.

`signal.sender()` returns a `SignalSender`. A worker calls `set` or `update` on
it; the change is queued, applied on the UI thread by the next
`run_ready_tasks`, and the registered platform waker wakes the event loop so
that a frame shows the new data. `App::run` registers the waker and calls
`run_ready_tasks` for you. Without a platform, in tests and headless programs,
you call both yourself.

```rust
use rui::prelude::*;
use rui::reactive::run_ready_tasks;

fn main() {
    let result = signal(None::<String>);
    let sender = result.sender();
    let worker = std::thread::spawn(move || {
        // Blocking work runs here, not on the UI thread.
        sender.set(Some(String::from("Data")));
    });
    worker.join().expect("worker thread");
    // The app's event loop does this when the sender wakes it.
    run_ready_tasks();
    assert_eq!(result.get().as_deref(), Some("Data"));
}
```

## One inbox for all results

The Git Client does not start threads where it needs them. It hands each job to
a runner, which is a plain closure type (`apps/git-client/src/worker.rs`):

```rust,ignore
pub type BlockingRunner = Rc<dyn Fn(Box<dyn FnOnce() + Send>)>;

pub fn thread_runner() -> BlockingRunner {
    Rc::new(|job| {
        std::thread::spawn(job);
    })
}
```

The app uses `thread_runner`, one thread per job. A test passes a runner that
keeps the jobs, and so decides when each result arrives.

Every job returns one variant of a `Message` enum, and every message lands in
one queue (`apps/git-client/src/state.rs`):

```rust,ignore
fn spawn(&self, job: impl FnOnce() -> Message + Send + 'static) {
    let sender = self.inbox.sender();
    (self.runner)(Box::new(move || {
        let message = job();
        sender.update(move |inbox| inbox.push_back(message));
    }));
}
```

An effect drains the queue on the UI thread (`AppState::new`):

```rust,ignore
effect(move || {
    if receiver.inbox.with(VecDeque::is_empty) {
        return;
    }
    untrack(|| {
        let mut messages = VecDeque::new();
        receiver
            .inbox
            .update(|inbox| std::mem::swap(inbox, &mut messages));
        for message in messages {
            receiver.receive(message);
        }
    });
});
```

`untrack` keeps the signals that `receive` reads out of the effect's
dependencies, so the effect runs again only when the queue changes.

## Discarding stale answers

A user can select another file while the diff of the first one is still being
read. The Git Client keeps one counter per kind of request. A request takes the
next number with it, and the answer counts only while that number is still the
latest (`apps/git-client/src/state.rs`):

```rust,ignore
pub fn refresh(&self) {
    let Some(repository) = self.repository() else {
        return;
    };
    let generation = next(&mut self.work.borrow_mut().snapshot);
    self.spawn(move || Message::Snapshot(generation, repository.snapshot()));
}
```

```rust,ignore
Message::Snapshot(generation, result) => {
    if generation == self.work.borrow().snapshot {
        match result {
            Ok(snapshot) => self.apply_snapshot(snapshot),
            Err(error) => self.ui.status_error.set(Some(error.stderr())),
        }
    }
}
```

`next` adds one to the counter and returns it. Opening another repository bumps
all of these counters, so nothing that was read from the previous one can show
up.

Actions that change the repository (stage, commit, push) need a different rule,
because their results must not be dropped. They wait in a queue and run one at a
time, and a result is ignored only if another repository was opened meanwhile.
After each action the app reads the status again instead of predicting it.

## Loading further pages

The history reads 200 commits at a time. `load_more` does nothing while a page
is on its way or when the last page was short
(`apps/git-client/src/state.rs`):

```rust,ignore
pub(crate) fn load_more(&self) {
    if self.ui.has_more.get_untracked() && self.ui.history.get_untracked() == ListState::Idle {
        let loaded = self.ui.commits.with_untracked(|commits| commits.len());
        self.load_history(loaded, PAGE);
    }
}
```

The call comes from the row builder of the `VirtualList`. The list only builds
rows near the viewport, so building one of the last 30 rows means the user is
close to the end (`apps/git-client/src/ui/history.rs`):

```rust,ignore
move |commit: &Arc<CommitSummary>, index| {
    if index + LOAD_MARGIN >= commits.with_untracked(|commits| commits.len()) {
        load_more_soon(&row_state);
    }
    commit_row(row_state.clone(), commit.clone())
},
```

`load_more_soon` does not load right away, because the builder runs while the
tree is being updated. It schedules the call for the next frame:

```rust,ignore
fn load_more_soon(state: &AppState) {
    if let Some(tree) = state.handle.borrow().as_ref() {
        let state = state.clone();
        tree.schedule_at(tree.now(), move || state.load_more());
    }
}
```

The next page is appended to the same list. `VirtualList` keeps the first
visible row where it is, so the view does not jump.

A plain scroll container has no row builder. There, read its reactive scroll
metrics and load when the offset comes close to the content end:

```rust
use std::time::Instant;

use rui::backend::{ParleyTextSystem, TaffyLayoutEngine};
use rui::pipeline::FrameServices;
use rui::prelude::*;

fn main() {
    let rows = signal((0..20_u32).collect::<Vec<_>>());
    let mut tree = UiTree::new();
    let list = tree.mount_view(view! {
        <div class="h-[200px] w-[200px] overflow-y-auto">
            <For
                each={rows}
                key={|row: &u32| *row}
                children={|row: &u32| view! { <div class="h-8">{format!("Row {row}")}</div> }}
            />
        </div>
    });
    let metrics = tree.handle().scroll_metrics(list);
    effect(move || {
        let metrics = metrics.get();
        let end = metrics.offset.y + metrics.viewport.height + 120.0;
        if metrics.offset.y > 0.0 && end >= metrics.content.height {
            // A real app requests the next page here, once.
            rows.update(|rows| rows.extend(20..40));
        }
    });

    let mut layout = TaffyLayoutEngine::new();
    let mut text = ParleyTextSystem::without_system_fonts();
    let mut services = FrameServices::new(&mut layout, &mut text);
    let size = Size::new(200.0, 200.0);
    tree.frame(&mut services, size, 1.0, Instant::now());
    assert_eq!(rows.with(Vec::len), 20);

    tree.set_scroll_offset(list, Point::new(0.0, 10_000.0));
    tree.frame(&mut services, size, 1.0, Instant::now());
    assert_eq!(rows.with(Vec::len), 40);
}
```

## Debounce on the tree clock

The tree has its own clock and timer queue, so timers can be tested without a
window. `TreeHandle::schedule_at(deadline, callback)` schedules one,
`cancel_timer(id)` cancels it, and `handle.now()` returns the last seen time.
Due timers run at the start of a frame, and the earliest pending deadline is
reported in `FrameOutput::next_wakeup`, which wakes the event loop.

The history search waits until typing pauses for 250 ms
(`apps/git-client/src/state.rs`):

```rust,ignore
pub(crate) fn search(&self, text: String) {
    if self.ui.query.get_untracked() == text {
        return;
    }
    self.ui.query.set(text);
    // Answers of the previous text must not arrive over the new one.
    next(&mut self.work.borrow_mut().log);
    self.ui.history.set(ListState::Loading);
    let Some(handle) = self.handle.borrow().clone() else {
        self.load_history(0, PAGE);
        return;
    };
    if let Some(timer) = self.work.borrow_mut().debounce.take() {
        handle.cancel_timer(timer);
    }
    let state = self.clone();
    let timer = handle.schedule_at(handle.now() + DEBOUNCE, move || {
        state.work.borrow_mut().debounce = None;
        state.load_history(0, PAGE);
    });
    self.work.borrow_mut().debounce = Some(timer);
}
```

The counter moves on the keystroke, not when the timer fires. An answer to the
old text that arrives during the pause is already stale.

The same mechanism in a complete program:

```rust
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use rui::backend::{ParleyTextSystem, TaffyLayoutEngine};
use rui::pipeline::FrameServices;
use rui::prelude::*;

fn main() {
    let start = Instant::now();
    let requests = signal(0_u32);
    let timer = Rc::new(Cell::new(None));
    let mut tree = UiTree::new();
    tree.mount_view(view! { <div>"List"</div> });
    let handle = tree.handle();

    // Three "keystrokes" within the debounce time: only the last timer fires.
    for _ in 0..3 {
        if let Some(id) = timer.take() {
            handle.cancel_timer(id);
        }
        let timer_in_callback = timer.clone();
        let id = handle.schedule_at(start + Duration::from_millis(250), move || {
            timer_in_callback.set(None);
            requests.update(|n| *n += 1);
        });
        timer.set(Some(id));
    }

    let mut layout = TaffyLayoutEngine::new();
    let mut text = ParleyTextSystem::without_system_fonts();
    let mut services = FrameServices::new(&mut layout, &mut text);
    let size = Size::new(200.0, 100.0);

    // Frame before the deadline: no timer is due.
    tree.frame(&mut services, size, 1.0, start + Duration::from_millis(100));
    assert_eq!(requests.get(), 0);

    // Frame after the deadline: exactly one timer fires.
    tree.frame(&mut services, size, 1.0, start + Duration::from_millis(300));
    assert_eq!(requests.get(), 1);
}
```

In `HeadlessApp` tests, `advance_time(duration)` moves the virtual clock, so a
debounce test neither sleeps nor depends on timing.

## `resource` for a single value

The Git Client sends everything through its inbox and does not use `resource`.
For one value that depends on other state, such as the record behind the current
selection, `resource` is shorter. Its loader runs in an internal effect: the
signals it reads become dependencies. When one of them changes, the old task is
cancelled, a new load starts, and a late result of the old one is discarded.

```rust
use rui::prelude::*;
use rui::reactive::{ResourceState, resource, run_ready_tasks};

fn main() {
    let id = signal(1_u64);
    let detail = resource(move || {
        let id = id.get();
        async move { format!("Note {id}") }
    });
    assert_eq!(detail.state(), ResourceState::Ready(String::from("Note 1")));

    id.set(2);
    run_ready_tasks();
    assert_eq!(detail.state(), ResourceState::Ready(String::from("Note 2")));
}
```

A blocking call does not fit into that future by itself. A small oneshot
channel connects the two: the worker thread stores the result and wakes the
waiting task, and the executor polls it to completion on the UI thread. A
signal that the loader reads only to be re-run serves as a retry button.

```rust
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use rui::prelude::*;
use rui::reactive::{ResourceState, resource, run_ready_tasks};

struct Slot<T> {
    value: Option<T>,
    waker: Option<Waker>,
}

/// Resolves once the worker thread has filled the slot.
struct Oneshot<T>(Arc<Mutex<Slot<T>>>);

impl<T> Future for Oneshot<T> {
    type Output = T;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<T> {
        let mut slot = self.0.lock().expect("slot");
        match slot.value.take() {
            Some(value) => Poll::Ready(value),
            None => {
                slot.waker = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    }
}

fn spawn_blocking<T: Send + 'static>(job: impl FnOnce() -> T + Send + 'static) -> Oneshot<T> {
    let slot = Arc::new(Mutex::new(Slot {
        value: None,
        waker: None,
    }));
    let filled = Arc::clone(&slot);
    std::thread::spawn(move || {
        let value = job();
        let waker = {
            let mut slot = filled.lock().expect("slot");
            slot.value = Some(value);
            slot.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    });
    Oneshot(slot)
}

fn main() {
    let id = signal(1_u64);
    let retry = signal(0_u32);
    let detail = resource(move || {
        let id = id.get();
        retry.get();
        spawn_blocking(move || format!("Note {id}"))
    });

    // The app's event loop runs the tasks when the waker fires.
    while detail.is_loading() {
        std::thread::yield_now();
        run_ready_tasks();
    }
    assert_eq!(detail.state(), ResourceState::Ready(String::from("Note 1")));
}
```

A cancelled load drops its `Oneshot`. The thread still finishes, and its result
goes nowhere.

## Errors and reloading

The Git Client shows a failed read where the data would have been, with git's
own message: in the diff pane, the commit detail or the history list. A failed
action opens a dialog that adds a hint for common causes, such as a rejected
push. A network action carries a `CancelToken`, so a slow fetch can be stopped.

The status is also read again when the window gets the focus back, because
files may have changed elsewhere. See
[window focus](/guide/window-foundations#window-focus).

## Optimistic updates

The Git Client waits for git and then reads the result. Where an app should
react before the answer arrives, insert the new item at once under a temporary
id, replace it with the stored one on success, and remove it on failure. If the
list is filtered, apply the same filter to the temporary item.

```rust
use rui::prelude::*;

#[derive(Clone)]
struct Note {
    id: i64,
    title: String,
}

fn main() {
    let notes = signal(vec![Note { id: 1, title: String::from("Plan") }]);

    // Stored ids are positive, so this one collides with none of them.
    let temporary = -1;
    let draft = Note { id: temporary, title: String::from("Draft") };
    notes.update(|notes| notes.insert(0, draft));

    // The request's answer, as it arrives on the UI thread.
    let answer: Result<Note, String> = Err(String::from("offline"));
    notes.update(|notes| match answer {
        Ok(stored) => {
            if let Some(note) = notes.iter_mut().find(|note| note.id == temporary) {
                *note = stored;
            }
        }
        Err(_) => notes.retain(|note| note.id != temporary),
    });

    assert_eq!(notes.with(|notes| notes.len()), 1);
    assert_eq!(notes.with(|notes| notes[0].title.clone()), "Plan");
}
```

## Testing without threads or git

The app reaches git through two traits, `Backend` and `Repository`. The window
tests pass a fake backend and a runner that collects the jobs, so a test
chooses the order in which answers arrive
(`apps/git-client/tests/interaction.rs`):

```rust,ignore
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
```

The git layer has its own tests against temporary repositories
(`apps/git-client/tests/git.rs`).
