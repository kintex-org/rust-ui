//! Exercises IME placement, lazy AccessKit trees, text selection, and settings.
//!
//! Run with `cargo run -p rui-platform --example ime_access`. On macOS, start
//! VoiceOver after the window appears and navigate to the button and text input.

use rui_core::access::{
    AccessAction, AccessNode, AccessRole, AccessTextPosition, AccessTextSelection, AccessUpdate,
};
use rui_core::events::{InputEvent, Key, KeyState, NamedKey, WindowEvent};
use rui_core::geom::{Rect, Size};
use rui_core::traits::{
    AppHandler, Platform, PlatformError, WindowId, WindowOptions, WindowTarget,
};
use rui_core::tree::NodeId;
use rui_platform::WinitPlatform;

const INPUT_AREA: Rect = Rect::new(24.0, 90.0, 280.0, 32.0);

struct Demo {
    published: bool,
}

impl Demo {
    fn publish(&mut self, platform: &mut dyn Platform, window: WindowId) {
        let mut root =
            AccessNode::new(NodeId(1), AccessRole::Window).with_label("IME and accessibility demo");
        root.bounds = Rect::new(0.0, 0.0, 420.0, 240.0);
        root.children = vec![NodeId(2), NodeId(3)];

        let mut button =
            AccessNode::new(NodeId(2), AccessRole::Button).with_label("Screen reader button");
        button.bounds = Rect::new(24.0, 24.0, 180.0, 36.0);
        button.focusable = true;
        button.actions = vec![AccessAction::Click, AccessAction::Focus];

        let caret = AccessTextPosition::new(NodeId(4), 1);
        let focus = AccessTextPosition::new(NodeId(4), 3);
        let mut input =
            AccessNode::new(NodeId(3), AccessRole::TextInput).with_label("IME text input");
        input.value = Some(String::from("Hello"));
        input.bounds = INPUT_AREA;
        input.focusable = true;
        input.focused = true;
        input.children = vec![NodeId(4)];
        input.text_selection = Some(AccessTextSelection::new(caret, focus));
        input.actions = vec![
            AccessAction::Focus,
            AccessAction::SetValue(String::from("Hello")),
            AccessAction::ReplaceSelectedText(String::new()),
            AccessAction::SetTextSelection(AccessTextSelection::new(caret, caret)),
        ];

        let mut text_run = AccessNode::new(NodeId(4), AccessRole::TextRun);
        text_run.value = Some(String::from("Hello"));
        text_run.bounds = INPUT_AREA;
        text_run.character_lengths = vec![1, 1, 1, 1, 1];

        let mut update = AccessUpdate::new();
        update.nodes = vec![root, button, input, text_run];
        update.focus = Some(NodeId(3));
        platform.update_access(window, update);
        platform.set_ime_allowed(window, true);
        platform.set_ime_area(window, Some(INPUT_AREA));
        println!("system settings: {:?}", platform.system_settings());
        println!("published AccessKit tree and IME area {INPUT_AREA:?}");
    }
}

impl AppHandler for Demo {
    fn ready(&mut self, platform: &mut dyn Platform) {
        match platform.create_window(WindowOptions::new(
            "rust-ui IME and accessibility demo",
            Size::new(420.0, 240.0),
        )) {
            Ok(window) => platform.request_redraw(window),
            Err(error) => eprintln!("window creation failed: {error}"),
        }
    }

    fn event(&mut self, platform: &mut dyn Platform, window: WindowId, event: InputEvent) {
        println!("event: {event:?}");
        if matches!(&event, InputEvent::Window(WindowEvent::Focused(true))) {
            platform.set_ime_allowed(window, true);
            platform.set_ime_area(window, Some(INPUT_AREA));
        }
        if matches!(event, InputEvent::Window(WindowEvent::CloseRequested))
            || matches!(&event, InputEvent::Key(key) if key.state == KeyState::Pressed && key.key == Key::Named(NamedKey::Escape))
        {
            platform.set_ime_allowed(window, false);
            let _ = platform.close_window(window);
        }
    }

    fn redraw(&mut self, platform: &mut dyn Platform, target: &WindowTarget) {
        if !self.published {
            self.published = true;
            self.publish(platform, target.window);
        }
    }

    fn wakeup(&mut self, _platform: &mut dyn Platform) {}

    fn menu_event(&mut self, _platform: &mut dyn Platform, id: &str) {
        println!("menu event: {id}");
    }

    fn access_action(
        &mut self,
        _platform: &mut dyn Platform,
        window: WindowId,
        node: NodeId,
        action: AccessAction,
    ) {
        println!("access action: {window:?} {node:?} {action:?}");
    }
}

fn main() -> Result<(), PlatformError> {
    WinitPlatform::new().run(Demo { published: false })
}
