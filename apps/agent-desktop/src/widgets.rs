//! Small app-local building blocks shared by the views.

use std::cell::RefCell;
use std::rc::Rc;

use rui::prelude::*;
use rui::primitives::tooltip;
use rui::tree::{BuildCx, NodeId, TreeHandle};

use crate::state::AppState;
use crate::theme;

/// A quiet icon button with an accessible label and a tooltip.
///
/// The tooltip opens on hover after the provider delay and immediately on
/// keyboard focus; the button activates on click, Enter, and Space.
///
/// # Example
///
/// ```rust
/// use agent_desktop::AppState;
/// use agent_desktop::widgets::{IconButton, IconButtonProps};
/// use rui::prelude::*;
///
/// let state = AppState::new();
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(view! {
///     <IconButton state={state} label="Help" test_id="help">"?"</IconButton>
/// });
/// assert!(tree.node(root).is_some());
/// ```
#[component]
pub fn IconButton(
    /// The application state, used for the theme classes.
    state: AppState,
    /// The accessible name and the tooltip text.
    label: String,
    /// The test id of the button element.
    test_id: String,
    /// Optional caller classes, merged last so they win on conflicts.
    #[prop(default)]
    class: Prop<Class>,
    /// Fired when the button is activated.
    on_press: rui::Callback,
    /// The button content, usually a short glyph.
    children: rui::Children,
) -> impl View {
    let dark = state.dark;
    let tip = label.clone();
    let user_class = class;
    let class = move || {
        tw!("flex h-7 min-w-7 items-center justify-center rounded-md px-1.5 text-xs font-medium")
            .merge(theme::ICON_BUTTON.get(dark.get()))
            .merge(user_class.get())
    };
    view! {
        <tooltip::Root>
            <tooltip::Trigger as_child>
                <button
                    class={class}
                    role="button"
                    label={label}
                    test_id={test_id}
                    on:click={move |_cx: &mut EventCtx<'_>| on_press.invoke()}
                >
                    {children}
                </button>
            </tooltip::Trigger>
            <tooltip::Content
                class={theme::TOOLTIP}
                content={move || text(tip.clone())}
            />
        </tooltip::Root>
    }
}

/// A view wrapper that stores the tree handle in `slot` when it mounts and
/// moves keyboard focus to the wrapped root.
///
/// Event handlers and timer callbacks outside the mount context use the
/// captured handle to schedule work on the tree clock. The initial focus makes
/// global shortcuts (Ctrl+K) work before the first click, because key events
/// are dispatched to the focused node.
pub struct CaptureHandle<V> {
    slot: Rc<RefCell<Option<TreeHandle>>>,
    dark: Option<Signal<bool>>,
    child: V,
}

impl<V> CaptureHandle<V> {
    /// Wraps `child` and captures the handle into `slot` at mount.
    pub fn new(slot: Rc<RefCell<Option<TreeHandle>>>, child: V) -> Self {
        Self {
            slot,
            dark: None,
            child,
        }
    }

    /// Wraps `child`, captures the handle, and keeps the tree color scheme in
    /// sync with the app's own dark-theme signal so semantic tokens (Markdown,
    /// code blocks, tables) follow the settings switch.
    ///
    /// # Example
    ///
    /// ```rust
    /// use std::cell::RefCell;
    /// use std::rc::Rc;
    /// use agent_desktop::widgets::CaptureHandle;
    /// use rui::prelude::*;
    ///
    /// let slot = Rc::new(RefCell::new(None));
    /// let dark = signal(true);
    /// let mut tree = UiTree::new();
    /// let root = tree.mount_view(CaptureHandle::with_theme(slot, dark, div()));
    /// assert!(tree.node(root).is_some());
    /// ```
    pub fn with_theme(slot: Rc<RefCell<Option<TreeHandle>>>, dark: Signal<bool>, child: V) -> Self {
        Self {
            slot,
            dark: Some(dark),
            child,
        }
    }
}

impl<V: View> View for CaptureHandle<V> {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        let handle = cx.handle();
        *self.slot.borrow_mut() = Some(handle.clone());
        let id = self.child.mount(cx);
        if let Some(dark) = self.dark {
            let apply = |handle: &TreeHandle, dark: bool| {
                handle.set_color_scheme(Some(if dark {
                    ColorScheme::Dark
                } else {
                    ColorScheme::Light
                }));
            };
            apply(&handle, dark.get_untracked());
            let effect_handle = handle.clone();
            effect(move || apply(&effect_handle, dark.get()));
        }
        handle.request_focus(id, false);
        id
    }
}
