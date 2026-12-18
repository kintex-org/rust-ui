//! Small stroke icons as inline SVG.
//!
//! Each icon draws with `currentColor` and thus follows the text color of the
//! surrounding element.

use rui::prelude::*;

/// Builds a 24×24 stroke icon from the path markup.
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

/// A cube: object in the scene and logo of the app.
pub(crate) const CUBE: &str = icon_svg!(
    "<path d=\"M12 3l8 4.5v9L12 21l-8-4.5v-9z\"/><path d=\"M12 12l8-4.5M12 12v9M12 12L4 7.5\"/>"
);

/// Draws `markup` as an icon element with the given size class.
pub(crate) fn icon(markup: &'static str, class: Class) -> impl View {
    view! { <svg src={markup} class={class} /> }
}
