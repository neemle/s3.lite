use super::*;

pub(super) fn certs_directory(app: App, directory: &TempDir) {
    *app.cells.rt.certs_dir.write() = Arc::new(ConfigDir { path: directory.join("certs") });
    *app.cells.rt.certs_ca_dir.write() = Arc::new(ConfigDir { path: directory.join("certs/CAs") });
}

pub(super) fn write_pair(directory: &str) {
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
