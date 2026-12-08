//! The method forwards on a `*hash.Reader` that may be nil, as the reference calls them through the
//! pointer.
use super::*;
use crate::internal::hash::reader::{create_reader, Options, PlainReader};
use tokio_util::sync::CancellationToken;

fn reader() -> Arc<Reader> {
    let source = PlainReader(Box::new(std::io::Cursor::new(b"abc".to_vec())));
    Arc::new(create_reader(CancellationToken::new(), Box::new(source), &Options { size: 3, actual_size: 7, ..Default::default() }).expect("a plain source of a known size"))
}

#[test]
fn a_live_reader_answers_through_the_pointer() {
    let held: Option<Arc<Reader>> = Some(reader());
    assert_eq!(held.size(), 3, "the size the reader was created with");
    assert_eq!(held.actual_size(), 7, "the pre-modified size of the object");

    let mut handle = held.clone_reader();
    let mut got = Vec::new();
    std::io::Read::read_to_end(&mut handle, &mut got).expect("the same source");
    assert_eq!(got, b"abc", "the second handle reads the reader it was cloned from");
    assert_eq!(held.size(), 3, "the reader outlives the handle");
}

#[test]
#[should_panic(expected = "nil hash.Reader")]
fn a_nil_reader_has_no_size() {
    let none: Option<Arc<Reader>> = None;
    let _ = none.size();
}

#[test]
#[should_panic(expected = "nil hash.Reader")]
fn a_nil_reader_has_no_pre_modified_size() {
    let none: Option<Arc<Reader>> = None;
    let _ = none.actual_size();
}

#[test]
#[should_panic(expected = "nil hash.Reader")]
fn a_nil_reader_cannot_be_handed_to_someone_else() {
    let none: Option<Arc<Reader>> = None;
    let _ = none.clone_reader();
}