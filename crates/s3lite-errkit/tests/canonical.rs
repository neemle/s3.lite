//! One canonical error source for the generic readers (`Option<anyhow::Error>`), so that every arm of `find`, `has`,
//! `has_where`, `has_io_kind` and `each` is exercised through the same instantiation.
use anyhow::anyhow;
use s3lite_errkit::{as_matchers, find, has, has_io_kind, has_where, share_slot, share_slots, ErrMatch, ErrorSet, Shared};

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
enum Disk {
    #[error("drive not found")]
    NotFound,
    #[error("drive is faulty")]
    Faulty,
}

fn some(error: anyhow::Error) -> Option<anyhow::Error> {
    Some(error)
}

fn assert_nothing_has_no_source() {
    let nothing: Option<anyhow::Error> = None;
    assert_eq!(find::<_, Disk>(&nothing), None);
    assert!(!has(&nothing, &Disk::NotFound));
    assert!(!has_where(&nothing, |_| true));
    assert!(!has_io_kind(&nothing, std::io::ErrorKind::NotFound));
}

fn assert_has_only(error: &Option<anyhow::Error>, present: Disk, absent: Disk) {
    assert!(has(error, &present) && !has(error, &absent));
}

fn assert_io_payload_is_found() {
    let in_io = some(anyhow::Error::new(std::io::Error::other(Disk::NotFound)));
    assert_has_only(&in_io, Disk::NotFound, Disk::Faulty);
    assert!(!has_io_kind(&in_io, std::io::ErrorKind::NotFound));
    assert!(has_io_kind(&in_io, std::io::ErrorKind::Other));
}

fn assert_has_where_matches_causes(direct: &Option<anyhow::Error>) {
    assert!(has_where(direct, |cause| cause.to_string() == "outer"));
    assert!(!has_where(direct, |cause| cause.to_string() == "inner"));
}

#[test]
fn find_and_has_walk_sources_sets_shared_errors_and_io_payloads() {
    assert_nothing_has_no_source();

    let plain = some(anyhow!("x"));
    assert_eq!(find::<_, Disk>(&plain), None);

    let direct = some(anyhow::Error::new(Disk::Faulty).context("outer"));
    assert_eq!(find::<_, Disk>(&direct), Some(&Disk::Faulty));
    assert_has_only(&direct, Disk::Faulty, Disk::NotFound);

    let in_set = some(ErrorSet::join(vec![Some(anyhow!("a")), Some(anyhow::Error::new(Disk::NotFound))]).unwrap());
    assert_has_only(&in_set, Disk::NotFound, Disk::Faulty);

    let in_shared = some(Shared::new(anyhow::Error::new(Disk::Faulty)).error());
    assert_has_only(&in_shared, Disk::Faulty, Disk::NotFound);

    assert_io_payload_is_found();

    assert_has_where_matches_causes(&direct);
}

#[test]
fn an_error_set_lists_its_members_one_per_line() {
    assert!(ErrorSet::join(vec![None, None]).is_none());
    let one = ErrorSet::join(vec![None, Some(anyhow!("only"))]).unwrap();
    assert_eq!(one.to_string(), "only");
    let three = ErrorSet::join(vec![Some(anyhow!("a")), None, Some(anyhow!("b")), Some(anyhow!("c"))]).unwrap();
    assert_eq!(three.to_string(), "a\nb\nc");
    let set = three.downcast_ref::<ErrorSet>().expect("an ErrorSet");
    assert_eq!(set.members().len(), 3);
    assert_eq!(set.members()[1].to_string(), "b");
}

#[test]
fn matcher_lists_borrow_their_elements() {
    let list = [Disk::NotFound, Disk::Faulty];
    let matchers: Vec<&dyn ErrMatch> = as_matchers(&list);
    assert_eq!(matchers.len(), 2);
    assert!(matchers[1].matches(&anyhow::Error::new(Disk::Faulty)));
    assert!(!matchers[0].matches(&anyhow::Error::new(Disk::Faulty)));
}

#[test]
fn a_shared_error_prints_debugs_and_derefs_like_the_original() {
    let shared = Shared::from(anyhow!("boom").context("while reading"));
    assert_eq!(shared.to_string(), "while reading");
    let debug = format!("{shared:?}");
    assert!(debug.contains("while reading") && debug.contains("boom"), "{debug}");
    assert_eq!(shared.root_cause().to_string(), "boom");
    assert_eq!(std::error::Error::source(&shared).map(ToString::to_string).as_deref(), Some("boom"));
}

#[test]
fn sharing_a_slot_keeps_one_error_behind_both_copies() {
    let mut empty: Option<anyhow::Error> = None;
    assert!(share_slot(&mut empty).is_none() && empty.is_none());

    let mut slot = Some(anyhow::Error::new(Disk::Faulty));
    let copy = share_slot(&mut slot).expect("a copy");
    assert!(has(&copy, &Disk::Faulty) && has(&slot, &Disk::Faulty));
    assert!(slot.as_ref().is_some_and(|kept| kept.is::<Shared>()), "the slot now holds the shared wrapper");

    // sharing again adds no second wrapper
    let again = share_slot(&mut slot).expect("a second copy");
    assert!(again.downcast_ref::<Shared>().is_some_and(|shared| shared.downcast_ref::<Shared>().is_none()));

    let mut slots = vec![None, Some(anyhow!("x")), Some(anyhow!("y"))];
    let copies = share_slots(&mut slots);
    assert_eq!(copies.len(), 3);
    assert!(copies[0].is_none());
    assert_eq!(copies[1].as_ref().map(ToString::to_string).as_deref(), Some("x"));
    assert_eq!(slots[2].as_ref().map(ToString::to_string).as_deref(), Some("y"));
}
