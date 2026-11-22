//! The shared helpers of the crate.
use super::*;

#[test]
fn one_default_slot_is_made_per_drive_or_peer() {
    assert_eq!(default_vec::<String>(3), vec![String::new(); 3]);
    assert_eq!(default_vec::<Option<u8>>(2), vec![None, None]);
    assert!(default_vec::<u64>(0).is_empty());
}
