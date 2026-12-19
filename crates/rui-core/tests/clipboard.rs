//! Image and file support of the clipboard contract.

use rui_core::scene::Image;
use rui_core::traits::{Clipboard, MemoryClipboard, is_clipboard_image};

struct TextOnly;

impl Clipboard for TextOnly {
    fn read(&self) -> Option<String> {
        None
    }
    fn write(&self, _text: &str) {}
    fn read_primary(&self) -> Option<String> {
        None
    }
    fn write_primary(&self, _text: &str) {}
}

#[test]
fn text_only_implementations_offer_no_images_or_files() {
    TextOnly.write_image(&Image::new(1, 1, vec![0; 4]));
    assert_eq!(TextOnly.read_image(), None);
    assert!(TextOnly.read_files().is_empty());
}

#[test]
fn memory_clipboard_holds_one_content_at_a_time() {
    let clipboard = MemoryClipboard::new();
    let image = Image::new(1, 1, vec![1, 2, 3, 4]);
    clipboard.write_primary("selected");
    clipboard.write("text");
    clipboard.write_image(&image);
    assert_eq!(clipboard.read_image(), Some(image));
    assert_eq!(clipboard.read(), None);
    clipboard.write("again");
    assert_eq!(clipboard.read_image(), None);
    assert_eq!(clipboard.read().as_deref(), Some("again"));
    assert_eq!(clipboard.read_primary().as_deref(), Some("selected"));
}

#[test]
fn malformed_images_are_rejected_without_overflow() {
    let clipboard = MemoryClipboard::new();
    clipboard.write("kept");
    for image in [
        Image::new(0, 4, Vec::new()),
        Image::new(2, 2, vec![0; 15]),
        Image::new(u32::MAX, u32::MAX, vec![0; 4]),
    ] {
        assert!(!is_clipboard_image(&image));
        clipboard.write_image(&image);
    }
    assert_eq!(clipboard.read_image(), None);
    assert_eq!(clipboard.read().as_deref(), Some("kept"));
}
