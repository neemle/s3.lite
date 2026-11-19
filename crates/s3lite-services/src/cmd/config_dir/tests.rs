//! The choice of the default configuration directory and the helpers that create directories and name the certificate files.
use super::*;

fn scratch(tag: &str) -> std::path::PathBuf {
    let directory = std::env::temp_dir().join(format!("s3lite-config-dir-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    directory
}

#[test]
fn a_home_without_either_directory_gets_the_native_one() {
    let home = scratch("none");
    let (path, state) = select_default_config_dir(home.to_str().unwrap());
    assert_eq!((path, state), (filepath_join(home.to_str().unwrap(), DEFAULT_NATIVE_CONFIG_DIR), DefaultConfigDirNew));
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn the_directory_that_exists_is_the_one_chosen_and_both_are_ambiguous() {
    let home = scratch("choice");
    let home_text = home.to_str().unwrap();
    std::fs::create_dir(home.join(LEGACY_CONFIG_DIR)).unwrap();
    assert_eq!(select_default_config_dir(home_text), (filepath_join(home_text, LEGACY_CONFIG_DIR), DefaultConfigDirLegacy));
    std::fs::create_dir(home.join(DEFAULT_NATIVE_CONFIG_DIR)).unwrap();
    assert_eq!(select_default_config_dir(home_text), (filepath_join(home_text, DEFAULT_NATIVE_CONFIG_DIR), DefaultConfigDirAmbiguous));
    std::fs::remove_dir(home.join(LEGACY_CONFIG_DIR)).unwrap();
    assert_eq!(select_default_config_dir(home_text), (filepath_join(home_text, DEFAULT_NATIVE_CONFIG_DIR), DefaultConfigDirNew));
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn a_directory_that_cannot_be_looked_at_counts_as_existing() {
    // below a regular file the lookup fails with something other than "not found": the directory may be there
    let home = scratch("unreadable");
    let file = home.join("a-file");
    std::fs::write(&file, b"x").unwrap();
    let (_, state) = select_default_config_dir(file.to_str().unwrap());
    assert_eq!(state, DefaultConfigDirAmbiguous);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn the_default_directory_of_the_user_is_one_of_the_two_names() {
    let (path, state) = get_default_config_dir();
    if path.is_empty() {
        assert_eq!(state, DefaultConfigDirNew);
    } else {
        assert!(path.ends_with(DEFAULT_NATIVE_CONFIG_DIR) || path.ends_with(LEGACY_CONFIG_DIR), "{path}");
    }
    assert_eq!(*DEFAULT_CONFIG_DIR_PATH, path);
    assert_eq!(*DEFAULT_CONFIG_DIR_SELECTION, state);
}

#[test]
fn directories_are_created_with_their_parents_and_creating_one_twice_is_fine() {
    let base = scratch("mkdir");
    let nested = base.join("a").join("b");
    mkdir_all_ignore_perm(nested.to_str().unwrap()).unwrap();
    mkdir_all_ignore_perm(nested.to_str().unwrap()).unwrap();
    assert!(nested.is_dir());
    let blocked = base.join("a-file");
    std::fs::write(&blocked, b"x").unwrap();
    assert!(mkdir_all_ignore_perm(blocked.join("below").to_str().unwrap()).is_err(), "a failure other than a permission error is reported");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn the_files_of_the_configuration_and_the_certificates_are_named_inside_their_directories() {
    let app = AppState::new();
    *app.rt.config_dir.write() = ConfigDir { path: "/etc/s3lite".to_string() }.into();
    *app.rt.certs_dir.write() = ConfigDir { path: "/etc/s3lite/certs".to_string() }.into();
    assert_eq!(get_config_file(&app.rt), "/etc/s3lite/config.json");
    assert_eq!(get_public_cert_file(&app.rt), "/etc/s3lite/certs/public.crt");
    assert_eq!(get_private_key_file(&app.rt), "/etc/s3lite/certs/private.key");
}
