use crate::cmd::*;
use s3lite_api::prelude::*;
use s3lite_api::pkg::net as xnet;
use std::sync::atomic::Ordering;
use s3lite_api::internal::{auth, config, kms, logger};
use s3lite_api::pkg::{certs, env};
use s3lite_api::s3_client::pkg::set;
use s3lite_api::kes_client::kes;
use crate::cmd::common_main::DefaultKeyStore;

pub(super) async fn handle_public_i_ps_env(app: App) -> BootResult<()> {
    let public_i_ps = env::get_value(config::ENV_PUBLIC_I_PS, "");
    let domain_i_ps = if public_i_ps.is_empty() {
        // Add found interfaces IP address to global domain IPS,
        // loopback addresses will be naturally dropped.
        let mut domain_i_ps = must_get_local_ip4();
        for host in app.cells.rt.endpoints.read().hostnames() {
            domain_i_ps.add_entry(&host);
        }
        domain_i_ps
    } else {
        let mut domain_i_ps = set::new_string_set();
        for endpoint in public_i_ps.split(config::VALUE_SEPARATOR) {
            add_public_ip(&mut domain_i_ps, endpoint).await?;
        }
        domain_i_ps
    };
    s3lite_services::envs::types_env::with_endpoint_ctx(&app.life, &app.cells.rt, |server| update_domain_i_ps(domain_i_ps, server));
    Ok(())
}

/// Adds an entry of S3LITE_PUBLIC_IPS to the domain IPs; a DNS entry adds the addresses it resolves to as well.
async fn add_public_ip(domain_i_ps: &mut set::StringSet, endpoint: &str) -> BootResult<()> {
    if endpoint.parse::<std::net::IpAddr>().is_err() {
        // Checking if the IP is a DNS entry.
        let addresses = GLOBAL_DNS_CACHE.lookup_host(endpoint).await
            .map_err(|error| BootError::fatal(format!("Unable to initialize s3.lite server with [{endpoint}] invalid entry found in S3LITE_PUBLIC_IPS"), error))?;
        for address in addresses.iter() {
            domain_i_ps.add_entry(address);
        }
    }
    domain_i_ps.add_entry(endpoint);
    Ok(())
}

// Check if the supported credential env vars,
// "S3LITE_ROOT_USER" and "S3LITE_ROOT_PASSWORD" are provided together.
pub(super) fn check_root_credential_env() -> BootResult<()> {
    match (env::is_set(config::ENV_ROOT_USER), env::is_set(config::ENV_ROOT_PASSWORD)) {
        (false, true) => Err(BootError::fatal("Unable to start s3.lite", config::err_missing_env_credential_root_user(None))),
        (true, false) => Err(BootError::fatal("Unable to start s3.lite", config::err_missing_env_credential_root_password(None))),
        (false, false) | (true, true) => Ok(()),
    }
}

/// The server is about to start with the public built-in root credential, because no supported source (the environment, the
/// secret files, the configuration file, the KMS) gave a valid one. If the root credential variables of the vendor's own server
/// (or the pointer to its environment file) are set, the operator meant them: they are not read any more, so the server does not
/// start. Names only: neither a value nor the content of a file is read.
pub(crate) fn refuse_retired_root_settings(vendor: &s3lite_kernel::domain::kernel::vendor::Vendor) -> BootResult<()> {
    let retired = s3lite_kernel::pkg::envname::retired_root_settings(vendor);
    if retired.is_empty() {
        return Ok(());
    }
    let message = format!(
        "the root credential settings {} are not read any more: set {} and {} (or their _FILE variants, or {} for a file of settings) instead",
        retired.join(", "),
        config::ENV_ROOT_USER,
        config::ENV_ROOT_PASSWORD,
        config::ENV_CONFIG_ENV_FILE
    );
    Err(BootError::fatal("Unable to start s3.lite", anyhow!(message)))
}

/// The root credentials of the environment (or of the config file); none when neither names a user and a password.
pub(crate) fn load_root_credentials(app: App) -> BootResult<auth::Credentials> {
    // At this point, either both environment variables
    // are defined or both are not defined.
    let (user, password) = root_credential_source(app);
    if user.is_empty() || password.is_empty() {
        return Ok(auth::Credentials::default());
    }
    let credentials = auth::create_credentials(&user, &password)
        .map_err(|error| BootError::fatal("Unable to validate credentials inherited from the shell environment", config::err_invalid_root_user_credentials(Some(&error))))?;
    app.iam.cred_via_env.store(true, Ordering::SeqCst);
    Ok(credentials)
}

/// The user and the password of the root user: the environment variables first, then the config file.
fn root_credential_source(app: App) -> (String, String) {
    let supplied = (env::is_set(config::ENV_ROOT_USER), env::is_set(config::ENV_ROOT_PASSWORD));
    if let (true, true) = supplied {
        (env::get_value(config::ENV_ROOT_USER, ""), env::get_value(config::ENV_ROOT_PASSWORD, ""))
    } else {
        let ctxt = app.cells.rt.server_ctxt.read();
        (ctxt.root_user.clone(), ctxt.root_pwd.clone())
    }
}

/// autoGenerateRootCredentials generates root credentials deterministically if
/// a KMS is configured, no manual credentials have been specified and if root
/// access is disabled.
pub(crate) async fn auto_generate_root_credentials(app: App) -> BootResult<auth::Credentials> {
    let Some(kms_inst) = app.cells.cfg.kms.read().clone() else { return Ok(app.iam.active_cred.read().clone()) };

    let access_mac = match kms_inst.mac(&mut kms::MACRequest { message: b"root access key".to_vec(), ..Default::default() }).await {
        Ok(mac) => mac,
        // If we don't have permission to compute the HMAC, don't change the cred.
        Err(error) if is_err_ignored(&error, &[&kes::ERR_NOT_ALLOWED, &kms::ERR_NOT_SUPPORTED, &kms::ERR_PERMISSION]) => return Ok(app.iam.active_cred.read().clone()),
        Err(error) => return Err(BootError::fatal("Unable to generate root access key using KMS", error)),
    };

    // Here, we must have permission. Otherwise, we would have failed earlier.
    let secret_mac = kms_inst.mac(&mut kms::MACRequest { message: b"root secret key".to_vec(), ..Default::default() }).await
        .or_boot_error("Unable to generate root secret key using KMS")?;

    let access_key = auth::generate_access_key(20, Some(&mut std::io::Cursor::new(access_mac))).or_boot_error("Unable to generate root access key")?;
    let secret_key = auth::generate_secret_key(32, Some(&mut std::io::Cursor::new(secret_mac))).or_boot_error("Unable to generate root secret key")?;

    logger::info("Automatically generated root access key and secret key with the KMS", &[]);
    Ok(auth::Credentials { access_key, secret_key, ..Default::default() })
}

// isValidURLEndpoint (endpoint.rs) for the pkg/net URL type returned by xnet::ParseHTTPURL (which accepts http and https only).
pub(super) fn is_valid_xnet_url_endpoint(endpoint: &xnet::URL) -> bool {
    endpoint.user.is_none() && !endpoint.force_query && endpoint.raw_query.is_empty() && endpoint.fragment.is_empty()
}

/// Initialize KMS global variable after valiadating and loading the configuration.
/// It depends on KMS env variables and global cli flags.
pub(crate) async fn handle_kms_config(app: App) -> BootResult<()> {
    if !kms::is_present().or_boot_error("Invalid KMS configuration specified")? {
        return Ok(());
    }

    let options = kms::ConnectionOptions { ca_dir: app.cells.rt.certs_ca_dir.read().get_value(), ..Default::default() };
    let kms = kms::open_connection(GLOBAL_CONTEXT.to_token().clone(), Some(&options)).await.or_boot_error("Failed to connect to KMS")?;

    ensure_default_key(&*kms).await?;
    *app.cells.cfg.kms.write() = Some(Arc::new(*kms));
    Ok(())
}

/// Checks that the KMS can generate keys and creates its default key when it does not exist yet. A key that exists already or
/// a KMS that does not let this server create keys is fine; any other error stops the boot.
pub(crate) async fn ensure_default_key(store: &impl DefaultKeyStore) -> BootResult<()> {
    let mut error = store.probe_default_key().await;
    if error.as_ref().is_some_and(|probe_error| s3lite_errkit::has(probe_error, &kms::ERR_KEY_NOT_FOUND)) {
        error = store.create_default_key().await;
    }
    match error {
        Some(failure) if !s3lite_errkit::has(&failure, &kms::ERR_KEY_EXISTS) && !s3lite_errkit::has(&failure, &kms::ERR_PERMISSION) => Err(BootError::fatal("Failed to connect to KMS", failure)),
        _ => Ok(()),
    }
}

pub(crate) fn get_tls_config(app: App) -> Result<(Vec<Vec<u8>>, Option<certs::Manager>, bool)> {
    get_tls_config_with_listing(app, &|directory| {
        std::fs::read_dir(directory).map(|entries| {
            Box::new(entries.map(|entry| entry.map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                let kind = entry.file_type().map(|kind| CertificateEntryKind { is_file: kind.is_file(), is_symlink: kind.is_symlink() });
                (name, kind)
            }))) as Box<dyn Iterator<Item = CertificateEntry>>
        })
    })
}

pub(super) struct CertificateEntryKind {
    is_file: bool,
    is_symlink: bool,
}

type CertificateEntry = std::io::Result<(String, std::io::Result<CertificateEntryKind>)>;

pub(super) fn get_tls_config_with_listing(
    app: App,
    list_directory: &dyn Fn(&str) -> std::io::Result<Box<dyn Iterator<Item = CertificateEntry>>>,
) -> Result<(Vec<Vec<u8>>, Option<certs::Manager>, bool)> {
    if !is_file(&get_public_cert_file(app.host_ports())) || !is_file(&get_private_key_file(app.host_ports())) {
        return Ok((Vec::new(), None, false));
    }

    let x509_certs = config::parse_public_cert_file(&get_public_cert_file(app.host_ports()))?;

    let manager = certs::new_manager(&GLOBAL_CONTEXT, &get_public_cert_file(app.host_ports()), &get_private_key_file(app.host_ports()), config::load_x509_key_pair)?;

    // s3.lite has support for multiple certificates. It expects the following structure:
    //  certs/
    //   │
    //   ├─ public.crt
    //   ├─ private.key
    //   │
    //   ├─ example.com/
    //   │   │
    //   │   ├─ public.crt
    //   │   └─ private.key
    //   └─ foobar.org/
    //      │
    //      ├─ public.crt
    //      └─ private.key
    //   ...
    //
    // Therefore, we read all filenames in the cert directory and check
    // for each directory whether it contains a public.crt and private.key.
    // If so, we try to add it to certificate manager.
    let root_name = app.cells.rt.certs_dir.read().get_value();
    for entry in list_directory(&root_name)? {
        let (fname, kind) = entry?;
        let CertificateEntryKind { is_file, is_symlink } = kind?;
        // Ignore all
        // - regular files
        // - "CAs" directory
        // - any directory which starts with ".."
        if is_file || fname == "CAs" || fname.starts_with("..") {
            continue;
        }
        // A symlink that is not accessible, or does not point to a directory, is ignored.
        let is_dir = |path: std::path::PathBuf| std::fs::metadata(path).is_ok_and(|metadata| metadata.is_dir());
        if is_symlink && !is_dir(std::path::Path::new(&root_name).join(&fname)) {
            continue;
        }

        add_cert_directory(&manager, &root_name, &fname);
    }
    let secure_conn = true;

    // Certs might be symlinks, reload them every 10 seconds.
    manager.update_reload_duration(Duration::from_secs(10));

    // syscall.SIGHUP to reload the certs.
    manager.reload_on_signal(s3lite_http::pkg::certs::SIGHUP);

    Ok((x509_certs, Some(manager), secure_conn))
}

/// Adds the certificate of the directory `rootName/fname` to the manager when the directory holds a public.crt and a private.key.
fn add_cert_directory(manager: &certs::Manager, root_name: &str, fname: &str) {
    let cert_file = std::path::Path::new(root_name).join(fname).join(PUBLIC_CERT_FILE).to_string_lossy().to_string();
    let key_file = std::path::Path::new(root_name).join(fname).join(PRIVATE_KEY_FILE).to_string_lossy().to_string();
    if !is_file(&cert_file) || !is_file(&key_file) {
        return;
    }
    if let Err(error) = manager.add_certificate(&cert_file, &key_file) {
        let error = anyhow!("Unable to load TLS certificate '{cert_file},{key_file}': {error}");
        boot_log_if(&GLOBAL_CONTEXT, Some(&error), &[logger::ERROR_KIND]);
    }
}
