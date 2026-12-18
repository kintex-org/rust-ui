use rui::view;

pub fn card() {
    let _ = view! {
        <div on:pres=|_cx| {} />
    };
}
//~ RUI3002
//~ on:pres
//~ on:press
