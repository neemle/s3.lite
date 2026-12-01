use super::LogOnceType;
use anyhow::anyhow;

#[test]
fn a_replacement_error_is_deduplicated_until_text_changes_again() {
    let errors = LogOnceType { id_map: Default::default() };
    let refused = anyhow!("could not reach the audit target");
    let expired = anyhow!("the audit target certificate expired");
    let target = "archive-audit";

    assert!(errors.is_new_error(&refused, target));
    assert!(!errors.is_new_error(&refused, target));
    assert!(errors.is_new_error(&expired, target));
    assert!(!errors.is_new_error(&expired, target));
    assert!(errors.is_new_error(&refused, target));
}
