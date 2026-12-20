//! Stream deltas from set_source and finish.

use rui_markdown::MarkdownStream;

#[test]
fn finish_and_set_source_return_deltas() {
    let mut stream = MarkdownStream::new();
    let added = stream.append("**open");
    let id = added.added[0];
    let finished = stream.finish();
    assert_eq!(finished.changed, vec![id]);

    let replaced = stream.set_source("# New");
    assert_eq!(replaced.removed, vec![id]);
    assert_eq!(replaced.added.len(), 1);
}
