//! The root settings of the vendor's own server are not read any more: when nothing supported gives a root credential they stop
//! the boot instead of letting the public built-in credential in (DOS-199).
use crate::cmd::boot::boot_init::init_root_credentials_of;
use crate::testkit::{fresh_app, Environment, TempDir};
use s3lite_api::internal::auth;
use s3lite_kernel::domain::kernel::vendor::Vendor;

const SETTINGS: [&str; 9] = [
    "ROOT_USER", "ROOT_PASSWORD", "ROOT_USER_FILE", "ROOT_PASSWORD_FILE", "ACCESS_KEY", "SECRET_KEY", "ACCESS_KEY_FILE", "SECRET_KEY_FILE",
    "CONFIG_ENV_FILE",
];

/// The compatibility profile of the fixture (a value: installing it would settle the whole test process on it), its variable
/// prefix, and an environment in which no root setting of either server is set.
fn profile() -> (Vendor, String, Environment) {
    let mut environment = Environment::lock();
    for name in ["S3LITE_ROOT_USER", "S3LITE_ROOT_PASSWORD", "S3LITE_ROOT_USER_FILE", "S3LITE_ROOT_PASSWORD_FILE", "S3LITE_CONFIG_ENV_FILE", "S3LITE_API_ROOT_ACCESS", "VENDOR_COMPAT"] {
        environment.remove(name);
    }
    let name = include_str!("../../../../../../tests/fixtures/vendor_compat.txt").lines().next().expect("vendor fixture");
    let prefix = name.to_ascii_uppercase();
    for setting in SETTINGS {
        environment.remove(&format!("{prefix}_{setting}"));
    }
    (Vendor::new(name).unwrap(), prefix, environment)
}

#[tokio::test]
async fn a_retired_credential_variable_stops_the_boot_naming_it_and_not_its_value() {
    let (vendor, prefix, mut environment) = profile();
    environment.set(&format!("{prefix}_ROOT_USER"), "fixture-user");
    environment.set(&format!("{prefix}_ROOT_PASSWORD_FILE"), "/fixture/secret");
    let app = fresh_app();

    let error = init_root_credentials_of(app, &vendor).await.unwrap_err().to_string();
    for name in [format!("{prefix}_ROOT_USER"), format!("{prefix}_ROOT_PASSWORD_FILE")] {
        assert!(error.contains(&name), "{error}");
    }
    for value in ["fixture-user", "/fixture/secret"] {
        assert!(!error.contains(value), "names only: {error}");
    }
    assert!(error.contains("S3LITE_ROOT_USER"), "it names the supported setting: {error}");
    assert!(app.iam.node_auth_token.read().is_empty(), "nothing was installed");
}

#[tokio::test]
async fn a_retired_environment_file_pointer_stops_the_boot_without_opening_the_file() {
    let (vendor, prefix, mut environment) = profile();
    let directory = TempDir::new("retired-env-file");
    let file = directory.join("credentials.env");
    std::fs::write(&file, format!("{prefix}_ROOT_USER=fixture-user\n{prefix}_ROOT_PASSWORD=fixture-password\n")).unwrap();
    let pointer = format!("{prefix}_CONFIG_ENV_FILE");
    environment.set(&pointer, &file);

    let error = init_root_credentials_of(fresh_app(), &vendor).await.unwrap_err().to_string();
    assert!(error.contains(&pointer), "{error}");
    assert!(error.contains("S3LITE_CONFIG_ENV_FILE"), "it names the supported setting: {error}");
    assert!(!error.contains(&file), "{error}");
    assert!(!error.contains("fixture-password"), "{error}");
    assert!(std::fs::read_to_string(&file).unwrap().contains("fixture-user"), "the file is as it was");
}

#[tokio::test]
async fn a_supported_credential_wins_whatever_retired_settings_are_still_set() {
    let (vendor, prefix, mut environment) = profile();
    environment.set(&format!("{prefix}_ROOT_USER"), "fixture-user");
    environment.set(&format!("{prefix}_CONFIG_ENV_FILE"), "/fixture/file");

    // the configuration file (YAML) gives the pair
    let from_file = fresh_app();
    {
        let mut context = from_file.cells.rt.server_ctxt.write();
        context.root_user = "file-user".to_string();
        context.root_pwd = "file-password".to_string();
    }
    init_root_credentials_of(from_file, &vendor).await.unwrap();
    assert_eq!(from_file.iam.active_cred.read().access_key, "file-user");

    // so does the environment
    environment.set("S3LITE_ROOT_USER", "env-user");
    environment.set("S3LITE_ROOT_PASSWORD", "env-password");
    let from_environment = fresh_app();
    init_root_credentials_of(from_environment, &vendor).await.unwrap();
    assert_eq!(from_environment.iam.active_cred.read().access_key, "env-user");
}

#[tokio::test]
async fn without_any_retired_setting_the_public_credential_is_still_the_fallback() {
    let (vendor, _, _environment) = profile();
    let app = fresh_app();
    init_root_credentials_of(app, &vendor).await.unwrap();
    assert_eq!(app.iam.active_cred.read().access_key, auth::default_credentials().access_key);
}
