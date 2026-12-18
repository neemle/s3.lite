use std::ffi::OsStr;
use s3lite_kernel::pkg::envname::{clear_overrides, drop_override, legacy_warning, override_var, remove_var, retired_root_settings, set_var, var, var_os};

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
    const TEST: &str = "envname::clearing_all_overrides_restores_inherited_environment_values";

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
    const TEST: &str = "envname::the_adapters_of_the_process_environment_write_and_clear_a_real_variable";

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

#[test]
fn a_legacy_name_from_a_file_is_reported_as_used() {
    let notice = legacy_warning(&["SILO_KERNEL_TEST_FROM_FILE".to_string()]).unwrap();
    assert!(notice.contains("SILO_KERNEL_TEST_FROM_FILE (rename to "), "{notice}");
    assert!(notice.contains("S3LITE_KERNEL_TEST_FROM_FILE"), "{notice}");
}

#[test]
fn a_legacy_name_hidden_by_the_primary_one_is_reported_as_ignored_only() {
    const CHILD: &str = "S3LITE_KERNEL_TEST_SHADOWED_CHILD";
    const TEST: &str = "envname::a_legacy_name_hidden_by_the_primary_one_is_reported_as_ignored_only";

    if std::env::var_os(CHILD).is_some() {
        let notice = legacy_warning(&[]).unwrap();
        assert!(notice.contains("name is set too: SILO_KERNEL_TEST_SHADOWED"), "{notice}");
        assert!(!notice.contains("rename to"), "{notice}");
        return;
    }

    // The scan covers the whole environment, so it runs in a process with a clean one.
    let result = std::process::Command::new(std::env::current_exe().unwrap())
        .env_clear()
        .envs(std::env::vars_os().filter(|(name, _)| name.to_string_lossy().starts_with("LLVM_")))
        .env(CHILD, "1")
        .env("S3LITE_KERNEL_TEST_SHADOWED", "new")
        .env("SILO_KERNEL_TEST_SHADOWED", "old")
        .args(["--exact", TEST, "--test-threads=1"])
        .output()
        .unwrap();
    let output = String::from_utf8_lossy(&result.stdout);
    assert!(result.status.success() && output.contains("1 passed"), "{output}");
}
