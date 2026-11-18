use super::*;

#[test]
fn legacy_spellings_map_to_the_primary_one() {
    for (legacy, primary) in [
        ("MINIO_ROOT_USER", "S3LITE_ROOT_USER"),
        ("SILO_DEFAULT_BUCKETS", "S3LITE_DEFAULT_BUCKETS"),
        ("_MINIO_DSYNC_TRACE", "_S3LITE_DSYNC_TRACE"),
        ("MINIO_NOTIFY_WEBHOOK_ENABLE_primary", "S3LITE_NOTIFY_WEBHOOK_ENABLE_primary"),
        ("MINIO_", "S3LITE_"),
    ] {
        assert_eq!(canonical(legacy), primary, "{legacy}");
        assert!(is_legacy(legacy), "{legacy}");
        assert!(!is_legacy(primary), "{primary}");
        assert_eq!(canonical(primary), primary);
    }
}

#[test]
fn other_names_are_left_alone() {
    for name in ["PATH", "CONSOLE_SERVER", "AWS_REGION", "X_S3LITE_Y", "S3LITE", "_PLAIN"] {
        assert_eq!(canonical(name), name);
        assert!(!is_legacy(name), "{name}");
        assert_eq!(spellings(name), vec![name.to_string()]);
    }
}

#[test]
fn spellings_list_the_primary_name_first() {
    assert_eq!(spellings("S3LITE_X"), ["S3LITE_X", "MINIO_X", "SILO_X"]);
    assert_eq!(spellings("MINIO_X"), ["S3LITE_X", "MINIO_X", "SILO_X"]);
    assert_eq!(spellings("_SILO_X"), ["_S3LITE_X", "_MINIO_X", "_SILO_X"]);
}

#[test]
fn the_wire_name_is_the_upstream_spelling() {
    assert_eq!(wire_name("S3LITE_ROOT_USER"), "MINIO_ROOT_USER");
    assert_eq!(wire_name("SILO_ROOT_USER"), "MINIO_ROOT_USER");
    assert_eq!(wire_name("PATH"), "PATH");
}

#[test]
fn the_warning_text_names_variables_and_never_values() {
    assert_eq!(legacy_warning_text(&LegacyUse::default()), None);
    let usage = LegacyUse { used: vec!["MINIO_ROOT_USER".into(), "SILO_X".into()], shadowed: vec!["MINIO_Y".into()] };
    let text = legacy_warning_text(&usage).unwrap();
    for part in ["MINIO_ROOT_USER, SILO_X", "S3LITE_ROOT_USER, S3LITE_X", "ignored because the S3LITE_ name is set too: MINIO_Y"] {
        assert!(text.contains(part), "{part} in {text}");
    }
}

#[test]
fn the_deprecation_notice_names_what_is_used_and_what_is_shadowed() {
    assert_eq!(legacy_warning_text(&LegacyUse::default()), None);
    let used = legacy_warning_text(&LegacyUse { used: vec!["MINIO_ROOT_USER".into()], shadowed: Vec::new() }).unwrap();
    assert!(used.contains(": MINIO_ROOT_USER (rename to S3LITE_ROOT_USER)"), "{used}");
    assert!(!used.contains("ignored because"), "{used}");
    let shadowed = legacy_warning_text(&LegacyUse { used: Vec::new(), shadowed: vec!["MINIO_ROOT_PASSWORD".into()] }).unwrap();
    assert!(shadowed.contains("ignored because the S3LITE_ name is set too: MINIO_ROOT_PASSWORD"), "{shadowed}");
    assert!(!shadowed.contains("rename to"), "{shadowed}");
    let both = legacy_warning_text(&LegacyUse { used: vec!["MINIO_A".into()], shadowed: vec!["MINIO_B".into()] }).unwrap();
    assert!(both.contains("rename to S3LITE_A") && both.contains("MINIO_B"), "{both}");
}
