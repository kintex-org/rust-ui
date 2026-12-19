//! Unused icons must not end up in a binary. This test binary uses one icon
//! and searches its own executable file.

use rui_icons::CHEVRON_DOWN;

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

#[test]
fn only_the_used_icon_is_in_the_binary() {
    let icon = std::hint::black_box(CHEVRON_DOWN);
    assert!(icon.svg().contains("m6 9 6 6 6-6"));
    let binary = std::fs::read(std::env::current_exe().expect("own path")).expect("own binary");
    assert!(contains(&binary, b"m6 9 6 6 6-6"));

    // Path data of `chevron-up` and the name of another icon. Both are
    // written backwards, so that the test does not add them to the binary.
    let source = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/src/generated.rs"))
        .expect("generated constants");
    for reversed in ["6 6-6-6-51 81m", "ytilibom-riahcleehw-nosrep"] {
        let needle: Vec<u8> = reversed.bytes().rev().collect();
        let shown = String::from_utf8_lossy(&needle);
        assert!(contains(&source, &needle), "{shown:?} is not icon data");
        assert!(
            !contains(&binary, &needle),
            "unused icon data {shown:?} is in the binary"
        );
    }
}
