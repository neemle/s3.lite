//! The answers of the lock REST server: a peer compares them as text, so the text and the table that maps it back
//! have to agree in both directions.
use super::*;
use s3lite_errkit::WireCode as _;

#[test]
fn the_lock_error_texts_are_the_reference_texts() {
    assert_eq!(LockError::Conflict.to_string(), "lock conflict");
    assert_eq!(LockError::NotInitialized.to_string(), "lock not initialized");
    assert_eq!(LockError::NotFound.to_string(), "lock not found");
}

#[test]
fn every_lock_error_text_maps_back_to_its_variant() {
    assert_eq!(LockError::ALL.len(), 3);
    for variant in LockError::ALL {
        assert_eq!(LockError::from_wire(&variant.to_string()), Some(*variant));
    }
    assert_eq!(LockError::from_wire("lock conflict"), Some(LockError::Conflict));
    assert_eq!(LockError::from_wire("lock refused"), None);
}