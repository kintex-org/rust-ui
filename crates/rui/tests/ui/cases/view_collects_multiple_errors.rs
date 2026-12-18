use rui::view;

pub fn card() {
    let _ = view! {
        <>
            <div class="flx" />
            <span class="brak" on:pres=|_| {} />
            <div class />
        </>
    };
}
//~ unknown class `flx`
//~ unknown class `brak`
//~ unknown event `on:pres`
//~ did you mean `on:press`?
//~ `class` requires a value
