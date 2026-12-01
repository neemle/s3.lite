use super::{Compression, SaslMechanism, validate_version};

#[test]
fn mechanism_settings_select_scram_and_default_to_plain() {
    assert_eq!(SaslMechanism::from_setting("SHA256"), SaslMechanism::ScramSha256);
    assert_eq!(SaslMechanism::from_setting("Sha512"), SaslMechanism::ScramSha512);
    assert_eq!(SaslMechanism::from_setting("PLAIN"), SaslMechanism::Plain);
    assert_eq!(SaslMechanism::from_setting(""), SaslMechanism::default());
}

#[test]
fn compression_settings_select_supported_codecs_case_insensitively() {
    for (name, compression) in [
        ("NONE", Compression::None),
        ("Gzip", Compression::Gzip),
        ("SNAPPY", Compression::Snappy),
        ("lz4", Compression::Lz4),
        ("Zstd", Compression::Zstd),
    ] {
        assert_eq!(Compression::from_setting(name), Some(compression));
    }
    assert_eq!(Compression::from_setting("bzip2"), None);
    assert_eq!(Compression::default(), Compression::None);
}

#[test]
fn version_requires_three_or_four_numeric_components() {
    for version in ["2.8.1", "3.9.0.1"] {
        validate_version(version).unwrap();
    }
    for version in ["3.9", "3.9.0.1.0", "3..0", "3.9.rc1"] {
        let error = validate_version(version).unwrap_err();
        assert_eq!(error.to_string(), format!("kafka: invalid version `{version}`"));
    }
}
