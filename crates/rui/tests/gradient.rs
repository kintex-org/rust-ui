//! A gradient belongs to its element, wherever layout puts it.

use rui::Size;
use rui::prelude::*;
use rui::test::HeadlessApp;

#[test]
fn a_gradient_moves_with_its_element() {
    let bar = || div().class(tw!("h-10 w-20 bg-linear-to-br from-red-500 to-blue-500"));
    let view = div()
        .class(tw!("size-full bg-white"))
        .child(bar())
        .child(div().class(tw!("ml-20 mt-10")).child(bar()));
    let mut app = match HeadlessApp::new(Size::new(160.0, 120.0), 1.0, view) {
        Ok(app) => app,
        Err(error) => {
            let required = |name| std::env::var_os(name).is_some();
            assert!(!required("CI") && !required("RUI_REQUIRE_GPU"), "{error}");
            return;
        }
    };
    let image = app.screenshot().expect("screenshot");
    let pixel = |x: u32, y: u32| {
        let start = ((y * image.width + x) * 4) as usize;
        &image.data[start..start + 4]
    };
    for (x, y) in [(2, 2), (40, 20), (77, 37)] {
        assert_eq!(pixel(x, y), pixel(x + 80, y + 80), "at ({x}, {y})");
    }
    assert_ne!(pixel(2, 2), pixel(77, 37));
}
