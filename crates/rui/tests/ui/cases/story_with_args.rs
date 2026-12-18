use rui::story;

#[story]
pub fn bad(_value: u32) -> impl rui::View {
    rui::div()
}
//~ RUI3006
//~ cannot take arguments
