//@ manifest: fixtures/custom_theme
use rui::view;

const BRAND: rui::Class = rui::tw!("bg-brand");
const FLASH: rui::Class = rui::tw!("animate-flash");

pub fn card() -> impl rui::View {
    let _class = rui::tw!("bg-brand");
    let _ = BRAND;
    let _ = FLASH;
    view! {
        <div class="bg-brand animate-flash" />
    }
}
