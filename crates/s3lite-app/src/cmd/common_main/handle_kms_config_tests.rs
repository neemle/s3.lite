use anyhow::Error;
use crate::cmd::*;
use s3lite_api::prelude::*;
use crate::testkit::{fresh_app, Environment};
use std::sync::Arc;
use crate::cmd::App;
use s3lite_api::internal::kms;
use super::*;
use crate::testkit::{TempDir};
use std::sync::Mutex;
use std::collections::{HashMap, VecDeque};
use s3lite_api::admin_types;
use super::handle_root::get_tls_config_with_listing;

const PUBLIC_CERTIFICATE: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/public.crt"));
const PRIVATE_KEY: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/private.key"));

/// A KMS that answers the two questions of the default key check from a script.
struct ScriptedKms {
    probe: Mutex<Option<Error>>,
    creation: Mutex<Option<Error>>,
    created: Mutex<bool>,
}

impl ScriptedKms {
    fn new(probe: Option<Error>, creation: Option<Error>) -> ScriptedKms {
        ScriptedKms { probe: Mutex::new(probe), creation: Mutex::new(creation), created: Mutex::new(false) }
    }

    fn was_created(&self) -> bool {
        *self.created.lock().unwrap()
    }
}

impl DefaultKeyStore for ScriptedKms {
    async fn probe_default_key(&self) -> Option<Error> {
        self.probe.lock().unwrap().take()
    }

    async fn create_default_key(&self) -> Option<Error> {
        *self.created.lock().unwrap() = true;
        self.creation.lock().unwrap().take()
    }
}

#[tokio::test]
async fn a_kms_that_gives_keys_needs_nothing_more() {
    let kms = ScriptedKms::new(None, None);
    ensure_default_key(&kms).await.unwrap();
    assert!(!kms.was_created());
}

#[tokio::test]
async fn a_default_key_that_does_not_exist_is_created() {
    let kms = ScriptedKms::new(Some(Error::new(kms::ERR_KEY_NOT_FOUND)), None);
    ensure_default_key(&kms).await.unwrap();
    assert!(kms.was_created());
}

#[tokio::test]
async fn a_default_key_that_appeared_meanwhile_or_a_kms_that_does_not_let_this_server_create_keys_is_fine() {
    ensure_default_key(&ScriptedKms::new(Some(Error::new(kms::ERR_KEY_NOT_FOUND)), Some(Error::new(kms::ERR_KEY_EXISTS)))).await.unwrap();
    ensure_default_key(&ScriptedKms::new(Some(Error::new(kms::ERR_KEY_NOT_FOUND)), Some(Error::new(kms::ERR_PERMISSION)))).await.unwrap();
    ensure_default_key(&ScriptedKms::new(Some(Error::new(kms::ERR_PERMISSION)), None)).await.unwrap();
    ensure_default_key(&ScriptedKms::new(Some(Error::new(kms::ERR_KEY_EXISTS)), None)).await.unwrap();
}

#[tokio::test]
async fn any_other_failure_of_the_kms_stops_the_boot() {
    let broken = ensure_default_key(&ScriptedKms::new(Some(anyhow!("connection refused")), None)).await.unwrap_err();
    assert!(broken.to_string().starts_with("Failed to connect to KMS"), "{broken}");
    let not_created = ensure_default_key(&ScriptedKms::new(Some(Error::new(kms::ERR_KEY_NOT_FOUND)), Some(anyhow!("disk full")))).await.unwrap_err();
    assert!(not_created.to_string().contains("disk full"), "{not_created}");
}

fn without_kms(environment: &mut Environment) {
    for name in [kms::ENV_KMS_SECRET_KEY, "MINIO_KMS_SECRET_KEY", "S3LITE_KMS_SECRET_KEY_FILE", "S3LITE_KMS_KES_ENDPOINT", "S3LITE_API_ROOT_ACCESS", "S3LITE_ROOT_USER", "S3LITE_ROOT_PASSWORD", "MINIO_ROOT_USER", "MINIO_ROOT_PASSWORD"] {
        environment.remove(name);
    }
}

struct MacReplies(Mutex<VecDeque<Result<Vec<u8>>>>);

#[async_trait::async_trait]
impl kms::Conn for MacReplies {
    async fn version(&self) -> Result<String> { unreachable!("root credential generation only requests MACs") }
    async fn ap_is(&self) -> Result<Vec<admin_types::KMSAPI>> { unreachable!("root credential generation only requests MACs") }
    async fn status(&self) -> Result<HashMap<String, admin_types::ItemState>> { unreachable!("root credential generation only requests MACs") }
    async fn create_key(&self, _: &kms::CreateKeyRequest) -> Result<()> { unreachable!("root credential generation only requests MACs") }
    async fn list_keys(&self, _: &kms::ListRequest) -> Result<(Vec<admin_types::KMSKeyInfo>, String)> { unreachable!("root credential generation only requests MACs") }
    async fn generate_key(&self, _: &kms::GenerateKeyRequest) -> Result<kms::DEK> { unreachable!("root credential generation only requests MACs") }
    async fn decrypt(&self, _: &kms::DecryptRequest) -> Result<Vec<u8>> { unreachable!("root credential generation only requests MACs") }

    async fn mac(&self, request: &kms::MACRequest) -> Result<Vec<u8>> {
        assert_eq!(request.name, "root-key");
        self.0.lock().unwrap().pop_front().expect("a reply for each root credential MAC")
    }
}

pub(crate) fn app_with_mac_replies(replies: impl IntoIterator<Item = Result<Vec<u8>>>) -> App {
    let app = fresh_app();
    let mut key = kms::new_builtin("root-key", &[42; 32]).unwrap();
    key.conn = Box::new(MacReplies(Mutex::new(replies.into_iter().collect())));
    *app.cells.cfg.kms.write() = Some(Arc::from(key));
    app
}

#[tokio::test]
async fn root_credentials_stay_the_same_when_the_kms_cannot_compute_a_mac() {
    let app = app_with_mac_replies([Err(kms::ERR_PERMISSION.into())]);
    let existing = s3lite_api::internal::auth::default_credentials();
    *app.iam.active_cred.write() = existing.clone();
    assert!(auto_generate_root_credentials(app).await.unwrap().equal(&existing));
}

#[tokio::test]
async fn root_credential_generation_names_the_failed_mac_operation_or_short_reply() {
    for (replies, message) in [
        (vec![Err(std::io::Error::from(std::io::ErrorKind::ConnectionRefused).into())], "root access key using KMS"),
        (vec![Ok(vec![11; 32]), Err(std::io::Error::from(std::io::ErrorKind::ConnectionReset).into())], "root secret key using KMS"),
        (vec![Ok(vec![]), Ok(vec![7; 32])], "root access key"),
        (vec![Ok(vec![11; 32]), Ok(vec![])], "root secret key"),
    ] {
        let error = auto_generate_root_credentials(app_with_mac_replies(replies)).await.unwrap_err();
        assert!(error.to_string().contains(message), "{error:#}");
    }
}

const STATIC_KEY: &str = "test-key:MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY=";

#[tokio::test]
async fn without_a_kms_configuration_the_server_has_no_kms() {
    let mut environment = Environment::lock();
    without_kms(&mut environment);
    let app = fresh_app();
    handle_kms_config(app).await.unwrap();
    assert!(app.cells.cfg.kms.read().is_none());
}

#[tokio::test]
async fn a_static_key_makes_a_kms_and_the_root_credentials_can_come_from_it() {
    let mut environment = Environment::lock();
    without_kms(&mut environment);
    environment.set(kms::ENV_KMS_SECRET_KEY, STATIC_KEY);
    let app = fresh_app();
    handle_kms_config(app).await.unwrap();
    assert!(app.cells.cfg.kms.read().is_some());

    let static_kms = app.cells.cfg.kms.read().clone().unwrap();
    assert!(static_kms.create_default_key().await.is_some(), "a static key cannot create another key");

    let generated = auto_generate_root_credentials(app).await.unwrap();
    assert!(generated.is_valid());
    let again = auto_generate_root_credentials(app).await.unwrap();
    assert_eq!((generated.access_key.as_str(), generated.secret_key.as_str()), (again.access_key.as_str(), again.secret_key.as_str()), "the credentials of a KMS are the same every time");

    let without = fresh_app();
    assert!(!auto_generate_root_credentials(without).await.unwrap().is_valid(), "no KMS keeps the credentials");
}

#[tokio::test]
async fn a_kms_configuration_that_cannot_be_used_stops_the_boot() {
    let mut environment = Environment::lock();
    without_kms(&mut environment);
    environment.set(kms::ENV_KMS_SECRET_KEY, "not-a-static-key");
    let error = handle_kms_config(fresh_app()).await.unwrap_err().to_string();
    assert!(error.starts_with("Failed to connect to KMS"), "{error}");

    environment.set("S3LITE_KMS_KES_ENDPOINT", "https://127.0.0.1:1");
    let error = handle_kms_config(fresh_app()).await.unwrap_err().to_string();
    assert!(error.starts_with("Invalid KMS configuration specified"), "{error}");
}

#[tokio::test]
async fn an_unreachable_kes_cannot_supply_the_default_key_for_startup() {
    let mut environment = Environment::lock();
    without_kms(&mut environment);
    let directory = TempDir::new("kes-default-key");
    let certs = directory.join("certs");
    write_pair(&certs);
    std::fs::create_dir(directory.join("certs/CAs")).unwrap();
    environment.remove("S3LITE_KMS_KES_API_KEY");
    environment.set("S3LITE_KMS_KES_ENDPOINT", "https://127.0.0.1:1");
    environment.set("S3LITE_KMS_KES_KEY_NAME", "test-key");
    environment.set("S3LITE_KMS_KES_CERT_FILE", &directory.join("certs/public.crt"));
    environment.set("S3LITE_KMS_KES_KEY_FILE", &directory.join("certs/private.key"));
    let app = fresh_app();
    certs_directory(app, &directory);
    let error = tokio::time::timeout(Duration::from_secs(6), handle_kms_config(app)).await.unwrap().unwrap_err();
    assert!(error.to_string().starts_with("Failed to connect to KMS"), "{error:#}");
    assert!(app.cells.cfg.kms.read().is_none());
}

fn certs_directory(app: App, directory: &TempDir) {
    *app.cells.rt.certs_dir.write() = Arc::new(ConfigDir { path: directory.join("certs") });
    *app.cells.rt.certs_ca_dir.write() = Arc::new(ConfigDir { path: directory.join("certs/CAs") });
}

fn write_pair(directory: &str) {
    std::fs::create_dir_all(directory).unwrap();
    std::fs::write(format!("{directory}/{PUBLIC_CERT_FILE}"), PUBLIC_CERTIFICATE).unwrap();
    std::fs::write(format!("{directory}/{PRIVATE_KEY_FILE}"), PRIVATE_KEY).unwrap();
}

#[tokio::test]
async fn a_certs_directory_without_a_pair_means_plain_http() {
    let directory = TempDir::new("no-certs");
    let app = fresh_app();
    certs_directory(app, &directory);
    std::fs::create_dir_all(directory.join("certs")).unwrap();
    let (certificates, manager, secure) = get_tls_config(app).unwrap();
    assert!(certificates.is_empty() && manager.is_none() && !secure);
    std::fs::write(directory.join("certs/public.crt"), PUBLIC_CERTIFICATE).unwrap();
    let (certificates, manager, secure) = get_tls_config(app).unwrap();
    assert!(certificates.is_empty() && manager.is_none() && !secure);
}

#[tokio::test]
async fn a_pair_of_the_certs_directory_and_the_pairs_of_its_sub_directories_make_the_tls_configuration() {
    let directory = TempDir::new("certs");
    let app = fresh_app();
    certs_directory(app, &directory);
    write_pair(&directory.join("certs"));
    write_pair(&directory.join("certs/example.com"));
    std::fs::create_dir_all(directory.join("certs/CAs")).unwrap();
    std::fs::create_dir_all(directory.join("certs/..data")).unwrap();
    std::fs::create_dir_all(directory.join("certs/incomplete")).unwrap();
    std::fs::create_dir_all(directory.join("certs/empty-domain")).unwrap();
    std::fs::write(format!("{}/{PUBLIC_CERT_FILE}", directory.join("certs/incomplete")), PUBLIC_CERTIFICATE).unwrap();
    std::fs::write(directory.join("certs/note.txt"), "a regular file").unwrap();
    std::os::unix::fs::symlink(directory.join("certs/example.com"), directory.join("certs/linked.example.com")).unwrap();
    std::os::unix::fs::symlink(directory.join("certs/note.txt"), directory.join("certs/not-a-directory")).unwrap();
    std::os::unix::fs::symlink(directory.join("certs/missing"), directory.join("certs/dangling")).unwrap();
    // a pair that the manager cannot load is logged, the others are served
    std::fs::create_dir_all(directory.join("certs/broken")).unwrap();
    std::fs::write(format!("{}/{PUBLIC_CERT_FILE}", directory.join("certs/broken")), "not a certificate").unwrap();
    std::fs::write(format!("{}/{PRIVATE_KEY_FILE}", directory.join("certs/broken")), "not a key").unwrap();

    let (certificates, manager, secure) = get_tls_config(app).unwrap();
    assert_eq!(certificates.len(), 1);
    assert!(manager.is_some() && secure);
}

#[tokio::test]
async fn a_pair_that_is_not_a_certificate_is_an_error() {
    let directory = TempDir::new("bad-certs");
    let app = fresh_app();
    certs_directory(app, &directory);
    std::fs::create_dir_all(directory.join("certs")).unwrap();
    std::fs::write(directory.join(&format!("certs/{PUBLIC_CERT_FILE}")), "not a certificate").unwrap();
    std::fs::write(directory.join(&format!("certs/{PRIVATE_KEY_FILE}")), "not a key").unwrap();
    assert!(get_tls_config(app).is_err());

    // a certificate with another key than its own does not load either
    write_pair(&directory.join("certs"));
    std::fs::write(directory.join(&format!("certs/{PRIVATE_KEY_FILE}")), "not a key").unwrap();
    assert!(get_tls_config(app).is_err());
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_searchable_certs_directory_without_read_permission_rejects_listing() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    unsafe extern "C" {
        fn setfsuid(uid: u32) -> i32;
    }

    struct RestoreFsUser(u32);

    impl Drop for RestoreFsUser {
        fn drop(&mut self) {
            unsafe { setfsuid(self.0) };
        }
    }

    let directory = TempDir::new("certs-list-permission");
    let certs = directory.join("certs");
    let app = fresh_app();
    certs_directory(app, &directory);
    write_pair(&certs);
    let owner = std::fs::metadata(&certs).unwrap().uid();
    std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::set_permissions(&certs, std::fs::Permissions::from_mode(0o111)).unwrap();
    std::fs::set_permissions(directory.join("certs/private.key"), std::fs::Permissions::from_mode(0o644)).unwrap();

    let result = {
        // The file-system identity applies to this thread. Restore it before the runtime can poll another task.
        let _restore = (owner == 0).then(|| RestoreFsUser(unsafe { setfsuid(65_534) } as u32));
        get_tls_config(app)
    };
    std::fs::set_permissions(&certs, std::fs::Permissions::from_mode(0o700)).unwrap();
    let error = result.err().expect("the certificate paths are usable, but their parent cannot be listed");
    assert_eq!(error.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::PermissionDenied);
}

#[tokio::test]
async fn tls_loading_propagates_directory_entry_and_file_type_io_errors() {
    use std::io::{Error, ErrorKind};

    let directory = TempDir::new("certs-list-io-error");
    let certs = directory.join("certs");
    let app = fresh_app();
    certs_directory(app, &directory);
    write_pair(&certs);

    for (entry, kind) in [
        (None, ErrorKind::Interrupted),
        (Some("example.com"), ErrorKind::NotFound),
    ] {
        let error = get_tls_config_with_listing(app, &|path| {
            assert_eq!(path, certs);
            let entry = match entry {
                None => Err(Error::from(kind)),
                Some(name) => Ok((name.into(), Err(Error::from(kind)))),
            };
            Ok(Box::new(std::iter::once(entry)))
        }).err().expect("an I/O failure should prevent installing the TLS configuration");
        assert_eq!(error.downcast_ref::<Error>().unwrap().kind(), kind);
    }
}
