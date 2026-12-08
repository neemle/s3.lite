use crate::cmd::*;
use s3lite_api::prelude::*;
use s3lite_api::pkg::net as xnet;
use std::io::BufRead;
use std::sync::atomic::Ordering;
use s3lite_api::internal::{config, handlers, logger};
use s3lite_api::pkg::env;
use s3lite_api::domain::kernel::units;
use s3lite_kernel::domain::kernel::sysdirs::{sys_dirs_of_drives, SysDirs};
use s3lite_kernel::domain::kernel::vendor::{self, Vendor};
use s3lite_kernel::pkg::envname;
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use crate::cmd::common_main::server_ctxt::{is_valid_env_name, trim_export_prefix};
use crate::cmd::common_main::handle_root::{check_root_credential_env, handle_public_i_ps_env, is_valid_xnet_url_endpoint};
use crate::cmd::common_main::EnvKV;
use crate::cmd::common_main::constants::DOCKER_SECRETS_DIR;

pub(crate) fn pars_env_entry(env_entry: &str) -> Result<EnvKV> {
    let env_entry = env_entry.trim();
    // Skip all empty and commented lines
    if env_entry == "" || env_entry.starts_with('#') {
        return Ok(EnvKV {
            skip: true,
            ..Default::default()
        });
    }
    let env_tokens: Vec<String> = trim_export_prefix(env_entry).splitn(2, config::ENV_SEPARATOR).map(std::string::ToString::to_string).collect();
    if env_tokens.len() != 2 {
        return Err(anyhow!("missing '='"));
    }

    let key = env_tokens[0].trim().to_string();
    let val = env_tokens[1].trim().to_string();
    if !is_valid_env_name(&key) {
        return Err(anyhow!("invalid environment variable name {key:?}"));
    }
    if val.as_bytes().contains(&0u8) {
        return Err(anyhow!("environment variable value contains NUL"));
    }

    Ok(EnvKV {
        key: key,
        value: unquote_env_value(val),
        ..Default::default()
    })
}

/// Remove quotes from the value if found
fn unquote_env_value(value: String) -> String {
    if value.len() >= 2 {
        let quote = value.as_bytes()[0];
        if (quote == b'"' || quote == b'\'') && value.as_bytes()[value.len() - 1] == quote {
            return value[1..value.len() - 1].to_string();
        }
    }
    value
}

/// Similar to os.Environ returns a copy of strings representing
/// the environment values from a file, in the form "key, value".
/// in a structured form.
pub(crate) fn srv_environ_from_file(env_config_file: &str) -> Result<Vec<EnvKV>> {
    let f = open(&s3lite_xl_storage::host::DefaultXlStorageHost::new(), env_config_file)?;
    // defer f.Close()
    let mut ekvs: Vec<EnvKV> = Vec::new();
    let scanner = std::io::BufReader::new(f);
    let mut line_no = 0;
    for line in scanner.lines() {
        let line = match line {
            Ok(read_line) => read_line,
            Err(error) => return Err(anyhow!("{env_config_file}: {error}")),
        };
        line_no += 1;
        let ekv = match pars_env_entry(&line) {
            Ok(entry) => entry,
            Err(error) => return Err(anyhow!("{env_config_file}:{line_no}: {error}")),
        };
        if ekv.skip {
            // Skips empty lines
            continue;
        }
        ekvs.push(ekv);
    }
    Ok(ekvs)
}

pub(crate) fn read_from_secret(sp: &str) -> Result<String> {
    read_secret_file(DOCKER_SECRETS_DIR, sp)
}

/// The content of the secret file `sp`, which is a path or the name of a file in `secrets_dir` (docker secrets); nothing when the
/// file does not exist.
pub(crate) fn read_secret_file(secrets_dir: &str, sp: &str) -> Result<String> {
    let mut sp = sp.to_string();
    // Supports reading path from docker secrets, filename is
    // relative to the secrets directory.
    if is_file(&path_join(&[secrets_dir, &sp])) {
        sp = path_join(&[secrets_dir, &sp]);
    }
    let cred_buf = match std::fs::read(&sp) {
        Ok(contents) => contents,
        Err(error) => {
            if error.kind() == std::io::ErrorKind::NotFound {
                // ignore if file doesn't exist.
                return Ok(String::new());
            }
            return Err(error.into());
        }
    };
    Ok(String::from_utf8_lossy(&cred_buf).trim().to_string())
}

/// Loads the credentials from secret files and the config environment file into the process environment. Returns the keys of the
/// config environment file (the caller reports the legacy spellings among them, see `warnLegacyEnvNames`).
pub(crate) fn load_env_vars_from_files() -> BootResult<Vec<String>> {
    // The variables below, and the entries of the config environment file, may be spelled with the vendor's prefix.
    init_vendor_before_files()?;
    // Each secret file variable names the file that holds the value of the environment variable beside it.
    let secret_files = [
        (config::ENV_ROOT_USER_FILE, config::ENV_ROOT_USER),
        (config::ENV_ROOT_PASSWORD_FILE, config::ENV_ROOT_PASSWORD),
    ];
    for (file_env, value_env) in secret_files {
        load_env_var_from_secret_file(file_env, value_env)?;
    }

    if env::is_set(config::ENV_CONFIG_ENV_FILE) {
        return load_config_env_file(&env::get_value(config::ENV_CONFIG_ENV_FILE, ""));
    }
    Ok(Vec::new())
}

/// Sets the environment variable `valueEnv` to the content of the secret file named by the variable `fileEnv`
/// (when it is set and the file holds a value).
fn load_env_var_from_secret_file(file_env: &str, value_env: &str) -> BootResult<()> {
    if !env::is_set(file_env) {
        return Ok(());
    }
    let value = read_from_secret(&env::get_value(file_env, ""))
        .map_err(|error| BootError::fatal("Unable to validate credentials inherited from the secret file(s)", config::err_invalid_credentials(Some(&error))))?;
    if !value.is_empty() {
        // FIXME: Audit that the environment access only happens in single-threaded code.
        unsafe { std::env::set_var(value_env, &value) };
    }
    Ok(())
}

/// Loads the config environment file into the process environment and returns its keys. A file that does not exist has none.
fn load_config_env_file(env_config_file: &str) -> BootResult<Vec<String>> {
    let ekvs = match srv_environ_from_file(env_config_file) {
        Ok(entries) => entries,
        Err(error) if os_is_not_exist(&error) => Vec::new(),
        Err(error) => return Err(BootError::fatal("Unable to read the config environment file", error)),
    };
    for ekv in ekvs.iter() {
        // os.Setenv fails only for invalid names / NUL bytes (validated in parsEnvEntry). The entry is stored under the
        // primary spelling: a file overrides the process environment whichever spelling either side used.
        envname::set_var(&ekv.key, &ekv.value);
    }
    Ok(ekvs.iter().map(|entries| entries.key.clone()).collect())
}

/// Logs the deprecation notice for the legacy environment variable names (the prefixes of the upstream and the older product)
/// once, after the environment files are loaded; `from_files` are the keys of the config environment file. Names only: the notice
/// never carries a value.
pub(crate) fn warn_legacy_env_names(from_files: &[String]) {
    if let Some(text) = envname::legacy_warning(from_files) {
        logger::warning(&text, &[]);
    }
}

/// Installs the vendor name before anything derives a name from it (the process entry does this first of all): the name the
/// process environment sets, else the one the config environment file sets. Without either nothing is installed here (see
/// `init_vendor`). Nothing on this path may use the process-global profile: that would settle it on the default one.
pub(crate) fn init_vendor_before_files() -> BootResult<()> {
    let mut name = env::get_value_before_vendor(vendor::ENV_VENDOR_COMPAT);
    if name.is_empty() {
        name = vendor_name_of_config_env_file();
    }
    if !name.is_empty() {
        install_vendor(|_| Some(name.clone()))?;
    }
    Ok(())
}

/// The vendor name the config environment file sets (its last entry wins, as when it is loaded); empty without one. A file
/// that cannot be read is reported when it is loaded.
fn vendor_name_of_config_env_file() -> String {
    let file = env::get_value_before_vendor(config::ENV_CONFIG_ENV_FILE);
    if file.is_empty() {
        return String::new();
    }
    let entries = srv_environ_from_file(&file).unwrap_or_default();
    entries.into_iter().rev().find(|entry| entry.key == vendor::ENV_VENDOR_COMPAT).map_or_else(String::new, |entry| entry.value.trim().to_string())
}

/// Installs the profile `lookup` names as the process-global one (the same name again is accepted).
fn install_vendor(lookup: impl Fn(&str) -> Option<String>) -> BootResult<&'static Vendor> {
    let vendor = Vendor::from_lookup(lookup).or_boot_error("Invalid VENDOR_COMPAT value in environment variable")?;
    vendor::install(vendor).map_err(|error| BootError::fatal("Unable to set the vendor name", anyhow!(error)))
}

/// Reads `VENDOR_COMPAT` once (the vendor name every vendor identifier is derived from; default `s3lite`), validates it and
/// installs it as the process-global profile before anything uses it; an invalid value stops the server.
pub(crate) fn init_vendor() -> BootResult<()> {
    let active = install_vendor(|name| Some(env::get_value_before_vendor(name)))?;
    logger::info(&format!("Vendor name: {} (set VENDOR_COMPAT to change it; all nodes of a cluster must use the same value)", active.name()), &[]);
    Ok(())
}

/// Chooses the system directory of the drives (see `sys_dirs_of_drives`: the volume of the vendor name, or the one of the
/// default name that the local drives already hold) and records it in the runtime state; drives that hold both stop the server.
/// Runs once the endpoints name the local drives.
pub(crate) fn init_sys_dirs(app: App) -> BootResult<()> {
    init_sys_dirs_of(app, vendor::active())
}

pub(crate) fn init_sys_dirs_of(app: App, vendor: &Vendor) -> BootResult<()> {
    let paths = app.cells.rt.endpoints.read().local_disks_paths();
    let sys = sys_dirs_of_drives(vendor, &paths.iter().map(std::path::Path::new).collect::<Vec<_>>()).or_boot_error("Unable to choose the system directory of the drives")?;
    app.cells.rt.set_sys_dirs(sys.clone()).map_err(|_| BootError::fatal("Unable to set the system directory", anyhow!("system directory already set to a different name")))?;
    let origin = if sys == SysDirs::for_vendor(vendor) { "of the vendor name" } else { "found on the drives" };
    logger::info(&format!("System directory of the drives: {} ({origin}; all nodes of a cluster must use the same one)", sys.meta()), &[]);
    Ok(())
}

/// Reads `S3LITE_INTERNAL_META_PREFIX` once (the prefix of internal metadata keys in `xl.meta` and between nodes; default
/// `x-s3lite-internal-`, `x-<vendor>-internal-` keeps upstream volumes and nodes compatible), validates it and records it
/// in the runtime state; an invalid value stops the server.
pub(crate) fn init_meta_prefix(app: App) -> BootResult<()> {
    let prefix = MetaPrefix::from_lookup(|name| Some(env::get_value(name, ""))).or_boot_error("Invalid S3LITE_INTERNAL_META_PREFIX value in environment variable")?;
    app.cells.rt.set_meta_prefix(prefix).map_err(|_| BootError::fatal("Unable to set the internal metadata prefix", anyhow!("internal metadata prefix already set to a different value")))?;
    logger::info(&format!("Prefix of internal object metadata keys: {} (set S3LITE_INTERNAL_META_PREFIX to change it; all nodes of a cluster must use the same value)", prefix.lower()), &[]);
    Ok(())
}

pub(crate) fn server_handle_early_env_vars(app: App) -> BootResult<()> {
    init_vendor()?;
    init_meta_prefix(app)
}

pub(crate) async fn server_handle_env_vars(app: App) -> BootResult<()> {
    // Re-read the source-address trust policy now that loadEnvVarsFromFiles has
    // run: a policy taken at package initialisation would miss every deployment
    // configured through S3LITE_CONFIG_ENV_FILE. Refuse to start on a malformed
    // allow-list rather than resolve aws:SourceIp and every audit client address
    // by a rule the operator did not write.
    if let (_, Some(error)) = handlers::SourceTrust::from_env() {
        return Err(BootError::fatal(format!("Invalid {} value in environment variable", handlers::ENV_TRUSTED_PROXIES), error));
    }

    handle_server_url_env(app)?;
    handle_fso_sync_env(app)?;
    handle_root_disk_threshold_env(app)?;
    handle_domain_env(app)?;
    handle_public_i_ps_env(app).await?;
    check_root_credential_env()
}

pub(crate) fn handle_server_url_env(app: App) -> BootResult<()> {
    let server_url = env::get_value(config::ENV_SRV_SERVER_URL, "");
    if server_url.is_empty() {
        return Ok(());
    }
    let mut endpoint = xnet::parse_httpurl(&server_url).or_boot_error("Invalid S3LITE_SERVER_URL value in environment variable")?;
    // Look for if URL has invalid values and return error.
    if !is_valid_xnet_url_endpoint(&endpoint) {
        let error = anyhow!("URL contains unexpected resources, expected a URL such as http(s)://s3.lite.example.com: {}", endpoint.string());
        return Err(BootError::fatal("Invalid S3LITE_SERVER_URL value is environment variable", error));
    }
    endpoint.path = String::new(); // remove any path component such as `/`
    *app.cells.rt.srv_endpoint.write() = endpoint.string();
    *app.cells.rt.srv_endpoint_url.write() = Some(Arc::new(endpoint));
    Ok(())
}

pub(crate) fn handle_fso_sync_env(app: App) -> BootResult<()> {
    let enabled = config::parse_bool(&env::get_value(config::ENV_FSO_SYNC, config::ENABLE_OFF))
        .map_err(|error| BootError::fatal("Invalid S3LITE_FS_OSYNC value in environment variable", config::err_invalid_fso_sync_value(Some(&error))))?;
    app.cells.rt.fso_sync.store(enabled, Ordering::SeqCst);
    Ok(())
}

pub(crate) fn handle_root_disk_threshold_env(app: App) -> BootResult<()> {
    let root_disk_size = env::get_value(config::ENV_ROOT_DRIVE_THRESHOLD_SIZE, "");
    if root_disk_size.is_empty() {
        return Ok(());
    }
    let size = units::parse_bytes(&root_disk_size).or_boot_error(&format!("Invalid {root_disk_size} value in root drive threshold environment variable"))?;
    app.cells.rt.root_disk_threshold.store(size, Ordering::SeqCst);
    Ok(())
}

pub(crate) fn handle_domain_env(app: App) -> BootResult<()> {
    let domains = env::get_value(config::ENV_DOMAIN, "");
    if domains.is_empty() {
        return Ok(());
    }
    let mut names: Vec<String> = Vec::new();
    for domain_name in domains.split(config::VALUE_SEPARATOR) {
        if !is_domain_name(domain_name) {
            return Err(BootError::fatal("Invalid S3LITE_DOMAIN value in environment variable", config::err_invalid_domain_value(None).msgf(&format!("Unknown value `{domain_name}`"))));
        }
        names.push(domain_name.to_string());
    }
    names.sort();
    let lcp_suf = lcp_suffix(&names);
    if names.len() > 1 && names.contains(&lcp_suf) {
        return Err(BootError::fatal("Invalid S3LITE_DOMAIN value in environment variable", config::err_overlapping_domain_value(None).msgf(&format!("Overlapping domains `[{}]` not allowed", names.join(" ")))));
    }
    *app.cells.rt.domain_names.write() = names;
    Ok(())
}
