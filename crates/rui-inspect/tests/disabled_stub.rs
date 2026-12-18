//! Positive tests for the disabled inspect-server stub.
//!
//! The real transport is compiled only when debug assertions and the
//! default `server` feature are both enabled; every other build links the
//! stub whose `InspectServer::start` fails with `InspectError::Disabled`.
//! These tests run exactly in those configurations — release builds and
//! builds without the `server` feature — and assert the stub contract.
//! (The stub's own doctests only run without the feature, because the
//! rustdoc session evaluates `debug_assertions` as true even in release
//! runs and therefore collects the real server module's doctests instead.)

#![cfg(not(all(debug_assertions, feature = "server")))]

use rui_inspect::{InspectConfig, InspectError, InspectServer, RUI9011_DISABLED, generate_token};

#[test]
fn start_returns_disabled_without_the_transport() {
    let config = InspectConfig::new(0, generate_token());
    let result = InspectServer::start(config, || {});
    assert!(
        matches!(result, Err(InspectError::Disabled)),
        "stub start must fail with Disabled, got {result:?}"
    );
}

#[test]
fn disabled_error_carries_its_code_and_message() {
    assert_eq!(InspectError::Disabled.code(), RUI9011_DISABLED);
    assert!(
        InspectError::Disabled
            .to_string()
            .contains("disabled in release builds"),
        "unexpected message: {}",
        InspectError::Disabled
    );
}
