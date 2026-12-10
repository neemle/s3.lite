//! The default configuration directory and the helpers that create directories and name the certificate files.
use super::*;

fn scratch(tag: &str) -> std::path::PathBuf {
    let directory = std::env::temp_dir().join(format!("s3lite-config-dir-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    directory
}

#[test]
fn the_default_configuration_directory_is_the_native_one_below_the_home() {
    let home = dirs::home_dir().expect("the test process has a home");
    assert_eq!(get_default_config_dir(), filepath_join(&home.to_string_lossy(), DEFAULT_NATIVE_CONFIG_DIR));
    assert_eq!(*DEFAULT_CONFIG_DIR_PATH, get_default_config_dir());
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
    *app.cells.rt.config_dir.write() = ConfigDir { path: "/etc/s3lite".to_string() }.into();
    *app.cells.rt.certs_dir.write() = ConfigDir { path: "/etc/s3lite/certs".to_string() }.into();
    assert_eq!(get_config_file(app.host_ports()), "/etc/s3lite/config.json");
    assert_eq!(get_public_cert_file(app.host_ports()), "/etc/s3lite/certs/public.crt");
    assert_eq!(get_private_key_file(app.host_ports()), "/etc/s3lite/certs/private.key");
}
