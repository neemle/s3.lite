//! Key material of this test process: generated, never written down, the same for every use of one name.
use std::sync::LazyLock;

fn generated() -> String {
    s3lite_types::reloc::misc::must_get_uuid().replace('-', "")
}

macro_rules! keys {
    ($($name:ident)*) => {$(
        pub(crate) fn $name() -> &'static str {
            static KEY: LazyLock<String> = LazyLock::new(generated);
            &KEY
        }
    )*};
}

keys!(
    service_secret
    signing_key
    previous_signing_key
    session_signing_key
    record_secret
    token_secret
    object_service_secret
    object_session_secret
    revision_secret
    foreign_signing_key
    stored_service_secret
    nested_secret
);
