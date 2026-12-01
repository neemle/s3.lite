//! SSE-S3 auto-encryption is a plain environment switch: only an explicit on turns it on.
use super::*;
use s3lite_kernel::pkg::envname;

#[test]
fn only_an_on_value_turns_auto_encryption_on() {
    envname::override_var(ENV_KMS_AUTO_ENCRYPTION, None);
    assert!(!lookup_auto_encryption(), "an unset variable defaults to off");

    for value in ["on", "ON", "On", "1", "t", "T", "true", "TRUE", "True", "enabled"] {
        envname::override_var(ENV_KMS_AUTO_ENCRYPTION, Some(value));
        assert!(lookup_auto_encryption(), "{value} is an on value");
    }

    for value in ["off", "OFF", "0", "f", "F", "false", "FALSE", "disabled"] {
        envname::override_var(ENV_KMS_AUTO_ENCRYPTION, Some(value));
        assert!(!lookup_auto_encryption(), "{value} is an off value");
    }

    // A value parse_bool cannot read is not a startup failure: it means off.
    for value in ["maybe", "yes", " "] {
        envname::override_var(ENV_KMS_AUTO_ENCRYPTION, Some(value));
        assert!(!lookup_auto_encryption(), "{value} is not a boolean, so auto-encryption stays off");
    }

    envname::drop_override(ENV_KMS_AUTO_ENCRYPTION);
    assert!(!lookup_auto_encryption(), "the override is taken back");
}