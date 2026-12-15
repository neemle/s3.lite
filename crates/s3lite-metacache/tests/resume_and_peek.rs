//! A continuation marker that names something other than a cache directory, and a callback that stops at the entry a
//! peek had already read.
#[path = "it/common.rs"]
mod common;

use common::{live, reader, write_stream};
use s3lite_metacache::cmd::ListPathOptions;

#[test]
fn a_marker_cannot_name_a_cache_outside_its_directory() {
    for id in ["a/b", "..", ""] {
        let mut options = ListPathOptions { marker: format!("dir/obj[s3lite_cache:v2,id:{id}]"), ..Default::default() };
        options.parse_marker();
        assert_eq!(options.marker, "dir/obj");
        assert_ne!(options.id, id, "{id:?} is not taken over");
        assert!(options.create, "{id:?} starts a new listing");
    }
}

#[tokio::test]
async fn a_callback_that_stops_at_the_peeked_entry_reads_nothing_more() {
    let mut entries = reader(write_stream(vec![live("a"), live("b")]).await);
    assert_eq!(entries.peek().unwrap().name, "a");
    let mut seen = Vec::new();
    let outcome = entries.read_fn(&mut |entry| {
        seen.push(entry.name);
        false
    });
    assert!(outcome.is_ok());
    assert_eq!(seen, ["a"]);
    assert_eq!(entries.next().unwrap().name, "b", "the next entry is still to be read");
}
