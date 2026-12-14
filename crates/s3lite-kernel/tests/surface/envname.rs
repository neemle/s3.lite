use s3lite_kernel::pkg::envname::{LegacyUse, all_vars_os, canonical, clear_overrides, drop_override, legacy_use, legacy_warning, override_var, remove_var, resolve, retired_root_settings, set_var, var, var_os};

#[test]
fn process_writes_use_the_primary_spelling_and_skip_unchanged_values() {
    const PRIMARY: &str = "S3LITE_NOTIFY_WEBHOOK_ENABLE_coverage_reload";
    const LEGACY: &str = "SILO_NOTIFY_WEBHOOK_ENABLE_coverage_reload";
    let mut writes = Vec::new();
    let mut write = |name: &str, value: &OsStr| writes.push((name.to_owned(), value.to_os_string()));

    set_var_with(LEGACY, OsStr::new("on"), &|name| {
        assert_eq!(name, PRIMARY);
        Some(OsString::from("off"))
    }, &mut write);
    set_var_with(PRIMARY, OsStr::new("on"), &|name| {
        assert_eq!(name, PRIMARY);
        Some(OsString::from("on"))
    }, &mut write);

    assert_eq!(writes, [(PRIMARY.to_owned(), OsString::from("on"))]);
}

#[test]
fn removing_a_configuration_family_only_writes_for_present_process_names() {
    const PRIMARY: &str = "S3LITE_NOTIFY_WEBHOOK_ENABLE_coverage_removal";
    const OLDER: &str = "SILO_NOTIFY_WEBHOOK_ENABLE_coverage_removal";
    struct DropOverride;
    impl Drop for DropOverride {
        fn drop(&mut self) {
            drop_override(OLDER);
        }
    }

    let _override = DropOverride;
    override_var(OLDER, Some("on"));
    let mut removals = Vec::new();
    remove_var_with(OLDER, &|name| name == PRIMARY, &mut |name| {
        removals.push(name.to_owned());
    });

    assert_eq!(removals, [PRIMARY]);
    assert_eq!(read_os(OLDER), None);
}

#[test]
fn legacy_spellings_map_to_the_primary_one() {
    for (legacy, primary) in [
        ("SILO_ROOT_USER", "S3LITE_ROOT_USER"),
        ("SILO_DEFAULT_BUCKETS", "S3LITE_DEFAULT_BUCKETS"),
        ("_SILO_DSYNC_TRACE", "_S3LITE_DSYNC_TRACE"),
        ("SILO_NOTIFY_WEBHOOK_ENABLE_primary", "S3LITE_NOTIFY_WEBHOOK_ENABLE_primary"),
        ("SILO_", "S3LITE_"),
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
    assert_eq!(spellings("S3LITE_X"), ["S3LITE_X", "SILO_X"]);
    assert_eq!(spellings("SILO_X"), ["S3LITE_X", "SILO_X"]);
    assert_eq!(spellings("_SILO_X"), ["_S3LITE_X", "_SILO_X"]);
}

#[test]
fn the_variables_of_a_vendor_are_no_spelling_of_ours() {
    let theirs = format!("{}ROOT_USER", crate::vendor_tests::compat_expect("env_prefix"));
    assert_eq!(canonical(&theirs), theirs);
    assert!(!is_legacy(&theirs));
    assert_eq!(spellings(&theirs), vec![theirs.clone()]);
    assert!(!spellings("S3LITE_ROOT_USER").contains(&theirs));
}

#[test]
fn the_warning_text_names_variables_and_never_values() {
    assert_eq!(legacy_warning_text(&LegacyUse::default()), None);
    let usage = LegacyUse { used: vec!["SILO_ROOT_USER".into(), "SILO_X".into()], shadowed: vec!["SILO_Y".into()] };
    let text = legacy_warning_text(&usage).unwrap();
    for part in ["SILO_ROOT_USER, SILO_X", "S3LITE_ROOT_USER, S3LITE_X", "ignored because the S3LITE_ name is set too: SILO_Y"] {
        assert!(text.contains(part), "{part} in {text}");
    }
}

#[test]
fn the_deprecation_notice_names_what_is_used_and_what_is_shadowed() {
    assert_eq!(legacy_warning_text(&LegacyUse::default()), None);
    let used = legacy_warning_text(&LegacyUse { used: vec!["SILO_ROOT_USER".into()], shadowed: Vec::new() }).unwrap();
    assert!(used.contains(": SILO_ROOT_USER (rename to S3LITE_ROOT_USER)"), "{used}");
    assert!(!used.contains("ignored because"), "{used}");
    let shadowed = legacy_warning_text(&LegacyUse { used: Vec::new(), shadowed: vec!["SILO_ROOT_PASSWORD".into()] }).unwrap();
    assert!(shadowed.contains("ignored because the S3LITE_ name is set too: SILO_ROOT_PASSWORD"), "{shadowed}");
    assert!(!shadowed.contains("rename to"), "{shadowed}");
    let both = legacy_warning_text(&LegacyUse { used: vec!["SILO_A".into()], shadowed: vec!["SILO_B".into()] }).unwrap();
    assert!(both.contains("rename to S3LITE_A") && both.contains("SILO_B"), "{both}");
}

#[test]
fn configuration_aliases_prefer_nonblank_variables_and_publish_names_only() {
    struct ScopedOverrides(Vec<String>);
    impl Drop for ScopedOverrides {
        fn drop(&mut self) {
            for name in &self.0 {
                drop_override(name);
            }
        }
    }

    let names = ScopedOverrides(spellings("S3LITE_NOTIFY_WEBHOOK_ENABLE_coverage_target"));
    let [primary, older] = names.0.as_slice() else {
        panic!("expected two spellings for a webhook target in the default profile")
    };
    for name in &names.0 {
        override_var(name, None);
    }
    assert_eq!(resolve(primary), None);

    override_var(primary, Some("  "));
    assert_eq!(resolve(older), Some((primary.clone(), "  ".into())));
    override_var(older, Some("older-setting"));
    assert_eq!(resolve(primary), Some((older.clone(), "older-setting".into())));
    assert_eq!(var(older).as_deref(), Some("older-setting"));
    let aliases = legacy_use(&[]);
    assert!(aliases.used.contains(older));

    override_var(primary, Some("primary-setting"));
    assert_eq!(var_os(older), Some("primary-setting".into()));
    let aliases = legacy_use(&[]);
    assert!(aliases.shadowed.contains(older));
    let aliases = legacy_use(std::slice::from_ref(older));
    assert!(aliases.used.contains(older));
    let warning = legacy_warning(std::slice::from_ref(older)).unwrap();
    assert!(warning.contains(older));
    assert!(!warning.contains("-setting"));

    override_var(older, None);
    assert!(all_vars_os().into_iter().all(|(name, _)| name != older.as_str()));
}

#[test]
fn recording_an_unchanged_process_value_refreshes_its_in_memory_override() {
    const KEY: &str = "PATH";
    struct RemoveOverride;
    impl Drop for RemoveOverride {
        fn drop(&mut self) {
            drop_override(KEY);
        }
    }
    let actual = std::env::var_os(KEY).unwrap();
    let _remove = RemoveOverride;
    override_var(KEY, None);
    assert_eq!(var_os(KEY), None);
    set_var(KEY, &actual);
    assert_eq!(var_os(KEY), Some(actual));
}

#[test]
fn clearing_an_absent_process_variable_hides_each_of_its_overridden_spellings() {
    const KEY: &str = "S3LITE_KERNEL_TEST_ENVNAME_REMOVE";
    let names = spellings(KEY);
    struct RemoveOverrides(Vec<String>);
    impl Drop for RemoveOverrides {
        fn drop(&mut self) {
            for name in &self.0 {
                drop_override(name);
            }
        }
    }
    let overrides = RemoveOverrides(names);
    for name in &overrides.0 {
        assert!(std::env::var_os(name).is_none(), "the test must avoid editing the process environment");
        override_var(name, Some("override"));
    }
    assert_eq!(var(KEY).as_deref(), Some("override"));
    remove_var(KEY);
    for name in &overrides.0 {
        assert_eq!(var_os(name), None);
    }
}

#[test]
fn retired_root_settings_are_the_set_names_of_a_vendor_and_never_values() {
    let (compat, _) = crate::vendor_tests::compat_fixture();
    let prefix = compat.name().to_ascii_uppercase();
    let (user, secret_file, blank) = (format!("{prefix}_ROOT_USER"), format!("{prefix}_ROOT_PASSWORD_FILE"), format!("{prefix}_ACCESS_KEY"));
    let pointer = format!("{prefix}_CONFIG_ENV_FILE");
    override_var(&user, Some("fixture-user"));
    override_var(&secret_file, Some("/fixture/secret"));
    override_var(&blank, Some("  "));
    override_var(&pointer, Some("/fixture/file"));

    assert_eq!(retired_root_settings(&compat), vec![user.clone(), secret_file.clone(), pointer.clone()], "set and not blank, names only, the file pointer too");
    assert!(retired_root_settings(&s3lite_kernel::domain::kernel::vendor::Vendor::default()).is_empty(), "the default profile has no other server");
    for name in [&user, &secret_file, &blank, &pointer] {
        drop_override(name);
    }
    assert!(retired_root_settings(&compat).is_empty());
}

#[test]
fn clearing_all_overrides_restores_inherited_environment_values() {
    const CHILD: &str = "S3LITE_KERNEL_TEST_CLEAR_OVERRIDES_CHILD";
    const VALUE: &str = "S3LITE_KERNEL_TEST_CLEAR_OVERRIDES_VALUE";
    const TEST: &str = "pkg::envname::tests::clearing_all_overrides_restores_inherited_environment_values";

    if std::env::var_os(CHILD).is_some() {
        override_var(VALUE, Some("temporary"));
        assert_eq!(var(VALUE).as_deref(), Some("temporary"));
        clear_overrides();
        assert_eq!(var(VALUE).as_deref(), Some("inherited"));
        return;
    }

    // Keep the other unit tests' overrides in their own process.
    let result = std::process::Command::new(std::env::current_exe().unwrap())
        .env(CHILD, "1")
        .env(VALUE, "inherited")
        .args(["--exact", TEST, "--test-threads=1"])
        .output()
        .unwrap();
    let output = String::from_utf8_lossy(&result.stdout);
    assert!(result.status.success() && output.contains("1 passed"), "{output}");
}

#[test]
fn the_adapters_of_the_process_environment_write_and_clear_a_real_variable() {
    const CHILD: &str = "S3LITE_KERNEL_TEST_PROCESS_ADAPTER_CHILD";
    const NAME: &str = "S3LITE_KERNEL_TEST_PROCESS_ADAPTER";
    const TEST: &str = "pkg::envname::tests::the_adapters_of_the_process_environment_write_and_clear_a_real_variable";

    if std::env::var_os(CHILD).is_some() {
        assert!(std::env::var_os(NAME).is_none(), "the child starts without the variable");
        set_var(NAME, "written");
        assert_eq!(std::env::var_os(NAME).as_deref(), Some(OsStr::new("written")), "the write adapter ran");
        assert_eq!(var(NAME).as_deref(), Some("written"));
        remove_var(NAME);
        assert!(std::env::var_os(NAME).is_none(), "the remove adapter ran");
        assert_eq!(var_os(NAME), None);
        return;
    }

    // The process environment is changed only in a process of its own.
    let result = std::process::Command::new(std::env::current_exe().unwrap())
        .env(CHILD, "1")
        .args(["--exact", TEST, "--test-threads=1"])
        .output()
        .unwrap();
    let output = String::from_utf8_lossy(&result.stdout);
    assert!(result.status.success() && output.contains("1 passed"), "{output}");
}
