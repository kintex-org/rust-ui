//! Measures what one keystroke costs in a `TextArea` holding a large note.
//!
//! Run with `cargo run --release -p notes --example typing_latency`, with
//! optional document sizes in bytes as arguments. Each
//! keystroke goes through the event dispatch, the frame (layout, shaping,
//! scene) and a GPU capture of a 1200x800 window at scale 2, the same path
//! the app takes.

use std::time::{Duration, Instant};

use rui::backend::{ParleyTextSystem, TaffyLayoutEngine, WgpuRenderer};
use rui::events::{InputEvent, Key, KeyEvent, KeyState, MouseButton, PointerEvent, PointerPhase};
use rui::pipeline::FrameServices;
use rui::prelude::*;
use rui::primitives::text_area::{TextArea, TextAreaProps, TextFieldHandle};
use rui::traits::Renderer;

const SIZE: Size = Size::new(1200.0, 800.0);
const SCALE: f32 = 2.0;
const KEYSTROKES: usize = 20;

/// Markdown prose of roughly `bytes` bytes: headings, paragraphs and lists.
fn document(bytes: usize) -> String {
    let mut text = String::with_capacity(bytes + 512);
    let mut section = 0;
    while text.len() < bytes {
        section += 1;
        text.push_str(&format!("## Section {section}\n\n"));
        text.push_str(
            "Notes are plain text files in a folder. This paragraph is long enough to wrap \
             over several lines in the editor, the way ordinary writing does, with a few \
             [[links]] and `code` in it.\n\n- [ ] an open task\n- [x] a finished one\n\n",
        );
    }
    text
}

struct Run {
    tree: UiTree,
    layout: TaffyLayoutEngine,
    text: ParleyTextSystem,
    renderer: WgpuRenderer,
}

impl Run {
    fn frame(&mut self) -> (Duration, Duration) {
        let start = Instant::now();
        let mut services = FrameServices::new(&mut self.layout, &mut self.text);
        let output = self.tree.frame(&mut services, SIZE, SCALE, Instant::now());
        let built = start.elapsed();
        self.renderer
            .capture(&output.scene, SIZE, SCALE, &mut self.text)
            .expect("capture");
        (built, start.elapsed() - built)
    }
}

fn median(values: &mut [Duration]) -> Duration {
    values.sort_unstable();
    values[values.len() / 2]
}

fn main() {
    let mut sizes: Vec<usize> = std::env::args()
        .skip(1)
        .filter_map(|arg| arg.parse().ok())
        .collect();
    if sizes.is_empty() {
        sizes = vec![2_000, 25_000, 50_000, 100_000, 200_000, 400_000, 1_000_000];
    }
    for bytes in sizes {
        eprintln!("measuring {bytes} bytes...");
        let content = document(bytes);
        let handle = TextFieldHandle::new();
        let text = ParleyTextSystem::new();
        let mut tree = UiTree::new();
        tree.set_editor_factory(text.editor_factory());
        let opened = Instant::now();
        tree.mount_view(TextArea(
            TextAreaProps::builder()
                .label("Note")
                .default_value(content.clone())
                .handle(handle.clone())
                .class(tw!(
                    "h-screen w-full overflow-auto px-16 py-8 text-base leading-7"
                ))
                .build(),
        ));
        let mut run = Run {
            tree,
            layout: TaffyLayoutEngine::new(),
            text,
            renderer: WgpuRenderer::try_new().expect("gpu"),
        };
        run.frame();
        let open = opened.elapsed();

        // A click in the middle of the window focuses the field.
        let point = Point::new(600.0, 400.0);
        for phase in [PointerPhase::Down, PointerPhase::Up] {
            let mut event = PointerEvent::new(phase, point);
            event.button = Some(MouseButton::Left);
            event.buttons.left = phase == PointerPhase::Down;
            run.tree.handle_event(InputEvent::Pointer(event));
        }
        run.frame();

        let (mut dispatch, mut frame, mut gpu, mut total) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for _ in 0..KEYSTROKES {
            let key = Key::Character("a".into());
            let mut event = KeyEvent::new(key.clone(), KeyState::Pressed);
            event.text = Some("a".into());
            let start = Instant::now();
            run.tree.handle_event(InputEvent::Key(event));
            let dispatched = start.elapsed();
            let (built, drawn) = run.frame();
            dispatch.push(dispatched);
            frame.push(built);
            gpu.push(drawn);
            total.push(start.elapsed());
        }
        println!(
            "{:>9} bytes: open {:>8.1?}  key {:>8.1?}  frame {:>8.1?}  draw {:>8.1?}  \
             total {:>8.1?}  (text {} -> {})",
            content.len(),
            open,
            median(&mut dispatch),
            median(&mut frame),
            median(&mut gpu),
            median(&mut total),
            content.len(),
            handle.text().len(),
        );
    }
}
