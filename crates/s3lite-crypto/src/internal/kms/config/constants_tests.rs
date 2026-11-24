//! Replicating the KMS key ID is on unless the setting says `off`, in any case.
use super::constants::replicate_unless_off;

#[test]
fn the_key_id_is_replicated_unless_the_setting_says_off_in_any_case() {
    assert!(replicate_unless_off(None));
    assert!(replicate_unless_off(Some("on".to_string())));
    assert!(replicate_unless_off(Some(String::new())));
    assert!(!replicate_unless_off(Some("off".to_string())));
    assert!(!replicate_unless_off(Some("OfF".to_string())));
}

#[test]
fn the_process_setting_replicates_the_key_id_when_the_environment_does_not_say_off() {
    assert!(*super::constants::REPLICATE_KEY_ID);
}
