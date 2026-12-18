use rui::view;

pub fn card(active: bool) {
    let _ = view! {
        <div class:flx=active />
    };
}
//~ RUI1001
//~ unknown class `flx`
//~ did you mean `flex`?
