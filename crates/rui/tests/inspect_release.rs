//! Release-build gate for the inspect integration: without
//! `debug_assertions` the facade compiles no backend and the `rui-inspect`
//! transport is a stub whose start fails with `RUI9011`, so no server code is
//! linked into release binaries. Runs only under `cargo test --release`.

#![cfg(all(not(debug_assertions), feature = "inspect"))]

use rui::inspect::{InspectConfig, InspectError, InspectServer, generate_token};

#[test]
fn release_build_has_no_inspect_server() {
    let config = InspectConfig::new(0, generate_token());
    let result = InspectServer::start(config, || {});
    assert!(
        matches!(result, Err(InspectError::Disabled)),
        "release builds must not start an inspect server: {result:?}"
    );
    assert_eq!(
        InspectError::Disabled.code(),
        rui::inspect::RUI9011_DISABLED
    );
}
