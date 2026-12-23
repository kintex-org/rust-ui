//! Manual two-client Wayland clipboard and primary-selection check.
//!
//! Start the `app` and `peer` roles in separate processes. Click each button,
//! or focus it with Tab and press Enter, to advance the state machine. Result
//! files are written to the directory passed as the second argument.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use rui::app::App;
use rui::events::{EventCtx, InputEvent, Key, KeyState, NamedKey};
use rui::prelude::*;
use rui::{PlatformError, WindowCommand};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    App,
    Peer,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    AppWrite,
    AppSelfRead,
    AppFinal,
    PeerReadWrite,
    PeerSelfRead,
    PeerWait,
    Done,
}

struct Demo {
    directory: PathBuf,
    stage: Stage,
}

impl Demo {
    fn record(&self, name: &str, contents: String) {
        if let Err(error) = std::fs::write(self.directory.join(name), contents) {
            eprintln!("failed to write {name}: {error}");
        }
    }

    fn advance(&mut self, cx: &mut EventCtx<'_>) {
        cx.prevent_default();
        let clipboard = cx.clipboard();
        match self.stage {
            Stage::AppWrite => {
                clipboard.write("from-app");
                clipboard.write_primary("primary-app");
                self.record(
                    "app-write-done",
                    String::from("clipboard=written\nprimary=written\n"),
                );
                self.stage = Stage::AppSelfRead;
            }
            Stage::AppSelfRead => {
                let clipboard_text = clipboard.read();
                let primary = clipboard.read_primary();
                self.record(
                    "app-self-read",
                    format!("clipboard={clipboard_text:?}\nprimary={primary:?}\n"),
                );
                self.stage = Stage::AppFinal;
            }
            Stage::AppFinal => {
                let clipboard_text = clipboard.read();
                let primary = clipboard.read_primary();
                self.record(
                    "app-peer-read",
                    format!("clipboard={clipboard_text:?}\nprimary={primary:?}\n"),
                );
                self.stage = Stage::Done;
                cx.window_command(WindowCommand::Close);
            }
            Stage::PeerReadWrite => {
                let app_clipboard = clipboard.read();
                let app_primary = clipboard.read_primary();
                self.record(
                    "peer-app-read",
                    format!("clipboard={app_clipboard:?}\nprimary={app_primary:?}\n"),
                );
                clipboard.write("from-peer");
                clipboard.write_primary("primary-peer");
                self.record(
                    "peer-write-done",
                    String::from("clipboard=written\nprimary=written\n"),
                );
                self.stage = Stage::PeerSelfRead;
            }
            Stage::PeerSelfRead => {
                let clipboard_text = clipboard.read();
                let primary = clipboard.read_primary();
                self.record(
                    "peer-self-read",
                    format!("clipboard={clipboard_text:?}\nprimary={primary:?}\n"),
                );
                self.stage = Stage::PeerWait;
            }
            Stage::PeerWait => {
                self.stage = Stage::Done;
                cx.window_command(WindowCommand::Close);
            }
            Stage::Done => {}
        }
    }
}

fn demo_view(demo: Rc<RefCell<Demo>>) -> impl View {
    let click_demo = Rc::clone(&demo);
    let key_demo = Rc::clone(&demo);
    let on_click = move |cx: &mut EventCtx<'_>| click_demo.borrow_mut().advance(cx);
    let on_key = move |cx: &mut EventCtx<'_>| {
        let activate = match cx.input() {
            InputEvent::Key(key) if key.state == KeyState::Pressed => {
                key.key == Key::Named(NamedKey::Enter)
            }
            _ => false,
        };
        if activate {
            key_demo.borrow_mut().advance(cx);
        }
    };
    view! {
        <div class="flex min-h-screen items-center justify-center bg-zinc-100">
            <button
                class="rounded-lg bg-zinc-900 px-4 py-2 text-sm font-medium text-zinc-50"
                on:click=on_click
                on:key-down=on_key
            >
                "Wayland clipboard check"
            </button>
        </div>
    }
}

fn main() -> Result<(), PlatformError> {
    let mut arguments = std::env::args().skip(1);
    let role = match arguments.next().as_deref() {
        Some("app") => Role::App,
        Some("peer") => Role::Peer,
        _ => panic!("first argument must be `app` or `peer`"),
    };
    let directory = PathBuf::from(arguments.next().expect("result directory"));
    std::fs::create_dir_all(&directory).expect("create result directory");
    let (title, stage) = match role {
        Role::App => ("rui-wayland-app", Stage::AppWrite),
        Role::Peer => ("rui-wayland-peer", Stage::PeerReadWrite),
    };
    let demo = Rc::new(RefCell::new(Demo { directory, stage }));
    App::window(title, Size::new(320.0, 200.0)).run(move || demo_view(Rc::clone(&demo)))
}
