//@ manifest: fixtures/invalid_theme
use rui::view;

pub fn card() {
    let _ = view! {
        <div class="flex" />
    };
}
//~ RUI3003
//~ not-a-color
