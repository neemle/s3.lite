use anyhow::Context;
use s3lite_errkit::{find, has, ErrMatch, ErrorSet, WireCode};

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
enum Disk {
    #[error("drive not found")]
    NotFound,
    #[error("drive is faulty")]
    Faulty,
}

impl WireCode for Disk {
    const ALL: &'static [Disk] = &[Disk::NotFound, Disk::Faulty];
}

#[derive(Debug, PartialEq, thiserror::Error)]
#[error("other")]
struct Other;

#[test]
fn has_compares_variants_by_value_through_context_layers() {
    let err = anyhow::Error::new(Disk::NotFound).context("reading xl.meta");
    assert!(has(&err, &Disk::NotFound));
    assert!(!has(&err, &Disk::Faulty));
    assert!(!has(&err, &Other));
}

#[test]
fn has_does_not_match_a_flattened_text() {
    let error = anyhow::anyhow!("drive not found");
    assert!(!has(&error, &Disk::NotFound));
}

#[test]
fn none_has_no_chain_and_io_errors_carry_their_payload() {
    let none: Option<anyhow::Error> = None;
    assert!(!has(&none, &Disk::NotFound));
    let io = std::io::Error::other(Disk::Faulty);
    assert!(has(&io, &Disk::Faulty));
    assert!(!has(&io, &Disk::NotFound));
}

#[test]
fn error_set_members_are_reachable() {
    let joined = ErrorSet::join([None, Some(anyhow::Error::new(Disk::Faulty)), Some(anyhow::anyhow!("x"))]).unwrap();
    assert!(has(&joined, &Disk::Faulty));
    assert!(!has(&joined, &Disk::NotFound));
    assert_eq!(find::<_, Disk>(&joined), Some(&Disk::Faulty));
    assert_eq!(joined.to_string(), "drive is faulty\nx");
    assert!(ErrorSet::join(std::iter::empty()).is_none());
}

#[test]
fn err_match_works_behind_a_trait_object() {
    let list: Vec<&dyn ErrMatch> = vec![&Disk::NotFound, &Other];
    let err = anyhow::Error::new(Other).context("ctx");
    assert!(list.iter().any(|matcher| matcher.matches(&err)));
    let err = anyhow::Error::new(Disk::Faulty);
    assert!(!list.iter().any(|matcher| matcher.matches(&err)));
}

#[test]
fn wire_text_round_trips() {
    for all in Disk::ALL {
        assert_eq!(Disk::from_wire(&all.to_string()), Some(*all));
    }
    assert_eq!(Disk::from_wire("nope"), None);
    let wrapped = Err::<(), _>(Disk::NotFound).context("ctx").unwrap_err();
    assert!(has(&wrapped, &Disk::NotFound));
}

#[test]
fn has_io_kind_sees_io_errors_through_context_and_payloads() {
    use std::io::{Error, ErrorKind};
    let err = anyhow::Error::new(Error::from(ErrorKind::NotFound)).context("stat /x");
    assert!(s3lite_errkit::has_io_kind(&err, ErrorKind::NotFound));
    assert!(!s3lite_errkit::has_io_kind(&err, ErrorKind::PermissionDenied));
    assert!(!s3lite_errkit::has_io_kind(&anyhow::anyhow!("no such file or directory"), ErrorKind::NotFound));
    let wrapped = Error::other(Disk::NotFound);
    assert!(!s3lite_errkit::has_io_kind(&wrapped, ErrorKind::NotFound));
}
