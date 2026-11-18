//! The shapes an error chain can be read from.
use s3lite_errkit::{find, has, has_where, Shared};

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
enum Disk {
    #[error("drive not found")]
    NotFound,
    #[error("drive is faulty")]
    Faulty,
}

#[test]
fn trait_objects_references_and_options_are_all_sources() {
    let boxed: Box<dyn std::error::Error + Send + Sync> = Box::new(Disk::NotFound);
    assert!(has(&*boxed, &Disk::NotFound));
    assert!(!has(&*boxed, &Disk::Faulty));
    let local: &dyn std::error::Error = &Disk::Faulty;
    assert!(has(local, &Disk::Faulty) && !has(local, &Disk::NotFound));
    let error = anyhow::Error::new(Disk::Faulty);
    assert!(has(&&error, &Disk::Faulty));
    let boxed_error = Box::new(anyhow::Error::new(Disk::NotFound));
    assert!(has(&boxed_error, &Disk::NotFound));
    let shared = Shared::new(anyhow::Error::new(Disk::Faulty));
    assert!(has(&shared, &Disk::Faulty) && !has(&shared, &Disk::NotFound));
    assert!(has(&Some(error), &Disk::Faulty));
    assert_eq!(find::<Option<anyhow::Error>, Disk>(&None), None);
}

#[test]
fn a_shared_error_is_read_through() {
    let shared = Shared::new(anyhow::Error::new(Disk::NotFound).context("opening"));
    let error = shared.error();
    assert!(has(&error, &Disk::NotFound));
    assert!(!has(&error, &Disk::Faulty));
    assert!(has_where(&error, |cause| cause.to_string() == "opening"));
    assert!(!has_where(&error, |cause| cause.to_string() == "closing"));
    assert_eq!(Shared::from(anyhow::anyhow!("x")).to_string(), "x");
}
