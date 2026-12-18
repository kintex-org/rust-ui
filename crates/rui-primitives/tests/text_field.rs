//! GPU-free regressions for the shared text-field fallback.

mod support;

use rui_core::access::AccessInvalid;
use rui_core::tree::NodeKind;
use rui_primitives::text_area::{TextArea, TextAreaProps};
use rui_primitives::text_input::{TextInput, TextInputProps};
use support::tree::TreeHarness;

#[test]
fn static_password_fallback_mounts_no_text_or_selection() {
    let harness = TreeHarness::new(TextInput(
        TextInputProps::builder()
            .default_value("secret")
            .password(true)
            .label("Password")
            .test_id("field")
            .build(),
    ));
    let field = harness.a11y("field").expect("password access node");
    assert_eq!(field.value, None);
    assert_eq!(field.editor_selection, None);
    assert_eq!(field.text_selection, None);

    for node in harness.tree.nodes() {
        if let NodeKind::Text { content } = node.kind() {
            assert_ne!(content.get(), "secret", "password text was mounted");
        }
        for (_, value) in node.attributes() {
            assert!(
                !value.to_string().contains("secret"),
                "password text leaked into an attribute"
            );
        }
    }
}

#[test]
fn invalid_prop_reaches_the_access_node() {
    let invalid = TreeHarness::new(TextInput(
        TextInputProps::builder()
            .invalid(true)
            .test_id("field")
            .build(),
    ));
    let field = invalid.a11y("field").expect("invalid access node");
    assert_eq!(field.invalid, Some(AccessInvalid::True));

    let valid = TreeHarness::new(TextInput(
        TextInputProps::builder()
            .invalid(false)
            .test_id("field")
            .build(),
    ));
    let field = valid.a11y("field").expect("valid access node");
    assert_eq!(field.invalid, None);

    let invalid_area = TreeHarness::new(TextArea(
        TextAreaProps::builder()
            .invalid(true)
            .test_id("area")
            .build(),
    ));
    let area = invalid_area.a11y("area").expect("invalid area access node");
    assert_eq!(area.invalid, Some(AccessInvalid::True));
}
