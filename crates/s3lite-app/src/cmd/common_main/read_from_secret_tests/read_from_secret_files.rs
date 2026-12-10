use super::*;

const LEGACY_AND_PRIMARY_NAMES: [&str; 7] = [
    "S3LITE_ROOT_USER",
    "S3LITE_ROOT_PASSWORD",
    "S3LITE_ROOT_USER_FILE",
    "S3LITE_ROOT_PASSWORD_FILE",
    "S3LITE_CONFIG_ENV_FILE",
    "SILO_ROOT_USER",
    "SILO_ROOT_PASSWORD",
];

/// The environment of a test of the credentials and the files: none of the variables of this file is set.
pub(super) fn clean_environment() -> Environment {
    let mut environment = Environment::lock();
    for name in LEGACY_AND_PRIMARY_NAMES {
        environment.remove(name);
    }
    for name in [
        "VENDOR_COMPAT", "S3LITE_INTERNAL_META_PREFIX", "S3LITE_SERVER_URL", "S3LITE_FS_OSYNC", "S3LITE_ROOTDRIVE_THRESHOLD_SIZE", "S3LITE_DOMAIN",
        "S3LITE_PUBLIC_IPS", "S3LITE_API_TRUSTED_PROXIES", "S3LITE_API_ROOT_ACCESS",
    ] {
        environment.remove(name);
    }
    environment
}

#[test]
fn a_secret_is_the_trimmed_content_of_a_file_named_by_path_or_by_the_name_of_a_docker_secret() {
    let directory = TempDir::new("secrets");
    std::fs::write(directory.join("by-path"), "  secret value \n").unwrap();
    assert_eq!(read_secret_file("/run/secrets/", &directory.join("by-path")).unwrap(), "secret value");

    let secrets = format!("{}/", directory.path().display());
    assert_eq!(read_secret_file(&secrets, "by-path").unwrap(), "secret value", "the name of a file of the secrets directory");
    assert_eq!(read_secret_file(&secrets, "missing").unwrap(), "", "a file that does not exist holds nothing");
    assert!(read_secret_file(&secrets, directory.path().to_str().unwrap()).is_err(), "a directory cannot be read");
    assert_eq!(read_from_secret("surely-not-a-secret-of-this-machine").unwrap(), "");
}

#[test]
fn a_secret_file_fills_the_variable_beside_it_and_an_empty_one_does_not() {
    let mut environment = clean_environment();
    let directory = TempDir::new("secret-files");
    std::fs::write(directory.join("user"), "file-user\n").unwrap();
    std::fs::write(directory.join("password"), "\n").unwrap();
    environment.set("S3LITE_ROOT_USER_FILE", &directory.join("user"));
    environment.set("S3LITE_ROOT_PASSWORD_FILE", &directory.join("password"));

    assert!(load_env_vars_from_files().unwrap().is_empty());
    assert_eq!(env::get_value(config::ENV_ROOT_USER, ""), "file-user");
    assert!(!env::is_set(config::ENV_ROOT_PASSWORD), "an empty secret is no value");
}

#[test]
fn a_secret_file_that_cannot_be_read_is_a_boot_error() {
    let mut environment = clean_environment();
    let directory = TempDir::new("secret-dir");
    environment.set("S3LITE_ROOT_USER_FILE", directory.path().to_str().unwrap());
    let error = load_env_vars_from_files().unwrap_err().to_string();
    assert!(error.starts_with("Unable to validate credentials inherited from the secret file(s)"), "{error}");
}

#[test]
fn the_config_environment_file_is_loaded_and_its_keys_are_returned() {
    let mut environment = clean_environment();
    let directory = TempDir::new("env-file");
    std::fs::write(directory.join("env"), "# comment\nS3LITE_ROOT_USER=from-file\nexport OTHER_KEY_OF_THE_FILE=\"two words\"\n").unwrap();
    environment.set("S3LITE_CONFIG_ENV_FILE", &directory.join("env"));
    environment.remove("OTHER_KEY_OF_THE_FILE");

    let keys = load_env_vars_from_files().unwrap();
    assert_eq!(keys, vec!["S3LITE_ROOT_USER".to_string(), "OTHER_KEY_OF_THE_FILE".to_string()]);
    assert_eq!(env::get_value(config::ENV_ROOT_USER, ""), "from-file");
    assert_eq!(std::env::var("OTHER_KEY_OF_THE_FILE").unwrap(), "two words");
    // the file named by the variable that does not exist is no error
    environment.set("S3LITE_CONFIG_ENV_FILE", &directory.join("missing"));
    assert!(load_env_vars_from_files().unwrap().is_empty());
    environment.remove("OTHER_KEY_OF_THE_FILE");
}

#[test]
fn a_config_environment_file_with_a_broken_line_stops_the_boot() {
    let mut environment = clean_environment();
    let directory = TempDir::new("env-file-broken");
    std::fs::write(directory.join("env"), "no equal sign\n").unwrap();
    environment.set("S3LITE_CONFIG_ENV_FILE", &directory.join("env"));
    assert!(load_env_vars_from_files().unwrap_err().to_string().starts_with("Unable to read the config environment file"));
}

#[test]
fn the_legacy_spellings_of_the_variables_are_reported_once_by_name() {
    let _environment = clean_environment();
    warn_legacy_env_names(&[]);
    // the older product's prefix is a legacy spelling under every vendor name
    let from_files = ["SILO_ROOT_USER".to_string()];
    assert!(s3lite_kernel::pkg::envname::legacy_warning(&from_files).is_some(), "there is a notice to log");
    warn_legacy_env_names(&from_files);
}

#[test]
fn the_system_directory_is_chosen_once_and_a_bad_meta_prefix_stops_the_boot() {
    let mut environment = clean_environment();
    let app = fresh_app();
    server_handle_early_env_vars(app).unwrap();
    init_sys_dirs(app).unwrap();
    assert_eq!(app.cells.rt.sys_dirs().meta(), ".s3lite.sys");

    let other = fresh_app();
    other.cells.rt.set_sys_dirs(s3lite_kernel::domain::kernel::sysdirs::SysDirs::new(".other.sys").unwrap()).unwrap();
    let error = init_sys_dirs(other).unwrap_err().to_string();
    assert!(error.contains("Unable to set the system directory"), "{error}");

    let older = s3lite_kernel::domain::kernel::vendor::Vendor::new("older").unwrap();
    let configured = fresh_app();
    configured.cells.rt.set_meta_prefix(s3lite_kernel::domain::kernel::metaprefix::MetaPrefix::upstream_of(&older)).unwrap();
    let error = init_meta_prefix(configured).unwrap_err().to_string();
    assert!(error.contains("Unable to set the internal metadata prefix"), "{error}");
    environment.set("S3LITE_INTERNAL_META_PREFIX", "not a prefix");
    assert!(init_meta_prefix(fresh_app()).unwrap_err().to_string().contains("Invalid S3LITE_INTERNAL_META_PREFIX value"));
}
