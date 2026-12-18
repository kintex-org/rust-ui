---
title: "Fetching data from an API"
order: 4
---

# Fetching data from an API

The example app `apps/notes-api` (start with `cargo run -p notes-api`) is a
notes client against a small JSON REST API and shows the asynchronous pattern
of rust-ui: blocking calls run on worker threads, the results come back to
the UI thread via signals, and the event loop is woken up in the process.
This guide explains the building blocks; the app itself is the detailed,
commented reference. By default the app talks to a local `MockServer` on
`127.0.0.1`; `NOTES_API_PORT` sets its port (unset or empty: a random free
port), `NOTES_API_URL` points to an external server instead.

## The threading model

The UI thread must never block: a blocking HTTP call would otherwise stall
inputs and frames. The pattern has three parts:

1. **Worker thread:** The blocking call (`TcpStream`, file access, …)
   runs on its own thread. The app creates an executable job closure for
   this and passes it to a *runner* — in the app that is `thread_runner()`
   (one thread per job), in tests a runner that collects the jobs so that
   tests can execute them manually.
2. **Return channel:** The worker sends the result to the UI thread. Two
   ways have proven themselves:
   - `SignalSender` (`signal.sender()`): the worker calls `set`/`update`; the
     value is placed in a queue and applied on the UI thread at the next
     `run_ready_tasks`. The sender wakes the event loop via the registered
     platform waker, so that a frame with the new data is drawn.
   - **Oneshot + future:** for `resource` (see below) a small oneshot
     channel bridges the blocking call into a future: the worker sends the
     result and wakes the waker of the waiting task; the executor polls it
     to completion on the UI thread. `apps/notes-api/src/worker.rs`
     contains such a channel in about 60 lines.
3. **Applying:** an effect on the UI thread processes the arrived results
   and writes them into the state signals that the views are bound to.

`App::run` registers the platform waker and calls `run_ready_tasks` in its
wakeup path; without a platform (tests, headless) you call
`register_platform_waker` and `run_ready_tasks` yourself.

```rust
use rui::prelude::*;
use rui::reactive::run_ready_tasks;

fn main() {
    let result = signal(None::<String>);
    let sender = result.sender();
    let worker = std::thread::spawn(move || {
        // Blocking work (HTTP, file, ...) runs here, not on the UI thread.
        sender.set(Some(String::from("Data")));
    });
    worker.join().expect("worker thread");
    // In the real app the sender wakes the event loop; here we pump by hand.
    run_ready_tasks();
    assert_eq!(result.get().as_deref(), Some("Data"));
}
```

## `resource` for single values

For a single asynchronous value — in the app the detail view of the
selected note — `resource(|| async { ... })` is the fitting tool.
The loader closure runs in an internal effect: signals that it reads
become dependencies. If one of them changes (new selection, retry counter),
a new load starts, the old task is cancelled and late results are
discarded by `resource` automatically via its own generation counter.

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

A blocking call does not fit directly into the future: the app bridges it
with the oneshot channel from `worker.rs` — the loader starts the job via
the runner and awaits the receiver; the worker thread sends the result and
wakes the waker. The UI thread never waits blockingly.

## Discarding stale responses

For lists `resource` does not fit, because pages accumulate. The app
therefore uses the `SignalSender` way with its own **generation counter**:
every list request increases the counter; when applying, a comparison
discards responses whose generation is no longer the current one. This way
a slow response to an old search request can never overwrite the newer
one. The search text is only adopted after a debounce time (see below),
so that typing does not trigger a request per keystroke.

## Loading further pages

The list loads page by page: `load_more()` starts the next page as long as
no request is running and the server reports further pages (`has_more`).
It is triggered in two ways — via the "Load more" button in the footer and
automatically when the user scrolls to the end of the list: the wrapper
`LoadMoreOnScrollEnd` (`apps/notes-api/src/widgets.rs`) subscribes to the
reactive scroll metrics of the container (`TreeHandle::scroll_metrics`)
and calls `load_more()` as soon as the scroll position moves close to the
content end. Since `load_more()` itself catches running requests and the
list end, duplicate requests are impossible; appending below the viewport
leaves the scroll offset unchanged, so the position does not jump.

## Debounce on the tree clock

The tree maintains its own clock and a timer queue; timers are thus
testable without a window and GPU. `TreeHandle::schedule_at(deadline, callback)`
schedules a timer, `cancel_timer(id)` cancels it, and `handle.now()`
returns the last seen timestamp. At the start of every frame the due timers
run; their earliest wakeup lands in `FrameOutput::next_wakeup` and thus
also wakes the event loop. For a debounce, every keystroke cancels the
previous timer and schedules a new one — only the last one fires:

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
        let requests = requests;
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

In `HeadlessApp` tests, `advance_time(duration)` controls the virtual clock,
so that debounce tests remain deterministic without waiting.

## Errors, retry and offline indicator

Every request yields a typed error enum (network, HTTP status, decoding,
timeout). If a request fails, the view shows an error state with a retry
button; a retry simply starts the same request again (with `resource` via
an incremented retry counter that is a dependency of the loader). The app
remembers an `offline` signal for the status bar: it is set on every error
and reset on every success.

## Optimistic updates

When creating a note, the app immediately inserts the new element into the
list signal (with a temporary ID) and closes the dialog. When the response
comes back, it replaces the temporary note with the server note; if the
request fails, the temporary note is removed again (rollback) and an error
toast is shown. Deletions, on the other hand, the app confirms via an
`AlertDialog` before the request starts.

In doing so the app respects the active search filter: the optimistic row
only appears if title or text contain the search query — the same
predicate as on the server (`AppState::matches_query`). If a stored note
no longer matches the active search after an edit, the app removes it from
the filtered list.

## Testing without network and without timing

The API layer of the app sits behind an `Api` trait with three
implementations: `HttpApi` (real HTTP/1.1 client via `TcpStream`),
`MockServer` (local server on `127.0.0.1` with random port, deterministic
test data, configurable latency and error injection) and `FakeApi`
(in-process, with scriptable responses). The headless tests wire the app
with `FakeApi` and a runner that collects the jobs: the test decides when
a response arrives, and `advance_time` controls the virtual clock.
Integration tests combine `MockServer` and `HttpApi` via loopback.

## TLS note

The bundled `HttpApi` client only speaks `http://` — TLS is deliberately
out of scope for the example, and the app may not include HTTP crates
because of the dependency rules. A real app would use a crate like
`reqwest` or `ureq` behind the same `Api` trait; that changes nothing
about the asynchronous pattern of the app.
