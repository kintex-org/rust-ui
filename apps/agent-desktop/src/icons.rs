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

/// A magnifying glass.
pub(crate) const SEARCH: &str =
    icon_svg!("<circle cx=\"11\" cy=\"11\" r=\"7\"/><path d=\"m20 20-3.5-3.5\"/>");
/// Two sliders: settings.
pub(crate) const SLIDERS: &str = icon_svg!(
    "<path d=\"M20 7h-9M14 17H5\"/><circle cx=\"17\" cy=\"17\" r=\"3\"/><circle cx=\"7\" cy=\"7\" r=\"3\"/>"
);
/// A folder.
pub(crate) const FOLDER: &str = icon_svg!(
    "<path d=\"M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z\"/>"
);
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
/// A downwards chevron.
pub(crate) const CHEVRON_DOWN: &str = icon_svg!("<path d=\"M6 9l6 6 6-6\"/>");
/// A pencil.
pub(crate) const PENCIL: &str =
    icon_svg!("<path d=\"M4 20l1-4L16 5a2.1 2.1 0 0 1 3 3L8 19l-4 1z\"/>");
/// A trash can.
pub(crate) const TRASH: &str = icon_svg!(
    "<path d=\"M4 7h16M10 11v6M14 11v6M6 7l1 12a2 2 0 0 0 2 2h6a2 2 0 0 0 2-2l1-12M9 7V4h6v3\"/>"
);

/// Renders `markup` as an icon element of the given size class.
pub(crate) fn icon(markup: &'static str, class: Class) -> impl View {
    view! { <svg src={markup} class={class} /> }
}
