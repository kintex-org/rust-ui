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

/// A plus sign.
pub(crate) const PLUS: &str = icon_svg!("<path d=\"M12 5v14M5 12h14\"/>");
/// A magnifying glass.
pub(crate) const SEARCH: &str =
    icon_svg!("<circle cx=\"11\" cy=\"11\" r=\"7\"/><path d=\"m20 20-3.5-3.5\"/>");
/// A pencil.
pub(crate) const PENCIL: &str =
    icon_svg!("<path d=\"M4 20l1-4L16 5a2.1 2.1 0 0 1 3 3L8 19l-4 1z\"/>");
/// A trash can.
pub(crate) const TRASH: &str = icon_svg!(
    "<path d=\"M4 7h16M10 11v6M14 11v6M6 7l1 12a2 2 0 0 0 2 2h6a2 2 0 0 0 2-2l1-12M9 7V4h6v3\"/>"
);
/// A sun, shown while the dark theme is active.
pub(crate) const SUN: &str = icon_svg!(
    "<circle cx=\"12\" cy=\"12\" r=\"4\"/><path d=\"M12 2v2M12 20v2M2 12h2M20 12h2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4\"/>"
);
/// A moon, shown while the light theme is active.
pub(crate) const MOON: &str =
    icon_svg!("<path d=\"M20 14.5A8 8 0 0 1 9.5 4a8 8 0 1 0 10.5 10.5z\"/>");
/// A checked circle: the note is done.
pub(crate) const CIRCLE_CHECK: &str =
    icon_svg!("<circle cx=\"12\" cy=\"12\" r=\"9\"/><path d=\"M8 12.5l2.7 2.7L16 9.5\"/>");
/// An empty circle: the note is open.
pub(crate) const CIRCLE: &str = icon_svg!("<circle cx=\"12\" cy=\"12\" r=\"9\"/>");
/// A document with text lines.
pub(crate) const NOTE: &str = icon_svg!(
    "<path d=\"M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8l-5-5z\"/><path d=\"M14 3v5h5M9 13h6M9 17h6\"/>"
);
/// Two arrows chasing each other: reload.
pub(crate) const REFRESH: &str = icon_svg!(
    "<path d=\"M20 11a8 8 0 0 0-14.5-3.5L4 9M4 4v5h5M4 13a8 8 0 0 0 14.5 3.5L20 15M20 20v-5h-5\"/>"
);

/// Renders `markup` as an icon element of the given size class.
pub(crate) fn icon(markup: &'static str, class: Class) -> impl View {
    view! { <svg src={markup} class={class} /> }
}
