//! Small stroke icons drawn as inline SVG.
//!
//! Every icon uses `currentColor` for its stroke, so it follows the text
//! color of the element it sits in and restyles with the theme.

use rui::prelude::*;

/// Builds a 24×24 stroke icon from its path markup.
macro_rules! icon_svg {
    ($body:literal) => {
        concat!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" ",
            "stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" ",
            "stroke-linejoin=\"round\">",
            $body,
            "</svg>"
        )
    };
}

/// A speech bubble.
pub(crate) const MESSAGE: &str = icon_svg!(
    "<path d=\"M5 5h14a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2h-7l-5 4v-4H5a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2z\"/>"
);
/// A four-pointed spark: the agent.
pub(crate) const SPARK: &str = icon_svg!(
    "<path d=\"M12 3l1.8 5.2L19 10l-5.2 1.8L12 17l-1.8-5.2L5 10l5.2-1.8z\"/><path d=\"M19 16v4M17 18h4\"/>"
);
/// An arrow pointing up: send.
pub(crate) const SEND: &str = icon_svg!("<path d=\"M12 19V5M5 12l7-7 7 7\"/>");

/// Renders `markup` as an icon element of the given size class.
pub(crate) fn icon(markup: &'static str, class: Class) -> impl View {
    view! { <svg src={markup} class={class} /> }
}
