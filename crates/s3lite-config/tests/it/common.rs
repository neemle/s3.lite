//! Shared helpers: the process environment and the config registries are global, so every test that reads the
//! environment or registers defaults takes the kernel's env lock through [`env_with`].
use s3lite_config::internal::config::{self, api, batch, browser, callhome, compress, drive, heal, ilm, scanner, storageclass, subnet};
use s3lite_kernel::pkg::env;
use std::collections::HashMap;
use std::sync::Once;

/// Holds the global env lock; removes every variable it set when dropped.
pub struct Env {
    _guard: parking_lot::MutexGuard<'static, ()>,
    keys: Vec<String>,
}

impl Env {
    pub fn set(&mut self, key: &str, value: &str) {
        // FIXME: Audit that the environment access only happens in single-threaded code.
        unsafe { std::env::set_var(key, value) };
        self.keys.push(key.to_string());
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        for k in &self.keys {
            // FIXME: Audit that the environment access only happens in single-threaded code.
            unsafe { std::env::remove_var(k) };
        }
    }
}

/// Takes the lock, switches the env lookup on, registers the defaults and sets `pairs`.
pub fn env_with(pairs: &[(&str, &str)]) -> Env {
    let guard = env::LockSetEnv();
    env::SetEnvOn();
    register();
    let mut e = Env { _guard: guard, keys: Vec::new() };
    for (k, v) in pairs {
        e.set(k, v);
    }
    e
}

/// No environment overrides, defaults registered.
pub fn clean() -> Env {
    env_with(&[])
}

static REGISTER: Once = Once::new();

/// What the server's `initHelp` registers for the sub-systems of this crate.
fn register() {
    REGISTER.call_once(|| {
        let kvs: HashMap<String, config::KVS> = HashMap::from([
            (config::CompressionSubSys.to_string(), compress::DefaultKVS.clone()),
            (config::SiteSubSys.to_string(), config::DefaultSiteKVS.clone()),
            (config::RegionSubSys.to_string(), config::DefaultRegionKVS.clone()),
            (config::APISubSys.to_string(), api::DefaultKVS.clone()),
            (config::ScannerSubSys.to_string(), scanner::DefaultKVS.clone()),
            (config::SubnetSubSys.to_string(), subnet::DefaultKVS.clone()),
            (config::CallhomeSubSys.to_string(), callhome::DefaultKVS.clone()),
            (config::DriveSubSys.to_string(), drive::DefaultKVS.clone()),
            (config::ILMSubSys.to_string(), ilm::DefaultKVS.clone()),
            (config::BatchSubSys.to_string(), batch::DefaultKVS.clone()),
            (config::BrowserSubSys.to_string(), browser::DefaultKVS.clone()),
            (config::StorageClassSubSys.to_string(), storageclass::DefaultKVS.clone()),
            (config::HealSubSys.to_string(), heal::DefaultKVS.clone()),
        ]);
        config::RegisterDefaultKVS(kvs);
        config::RegisterDefaultKVS(multi_target_defaults());
        config::RegisterHelpSubSys(multi_target_help());
        config::RegisterHelpSubSys(HashMap::from([
            (config::SiteSubSys.to_string(), config::SiteHelp.clone()),
            (config::RegionSubSys.to_string(), config::RegionHelp.clone()),
            (config::APISubSys.to_string(), api::Help.clone()),
            (config::StorageClassSubSys.to_string(), storageclass::Help.clone()),
            (config::CompressionSubSys.to_string(), compress::Help.clone()),
            (config::HealSubSys.to_string(), heal::Help.clone()),
            (config::BatchSubSys.to_string(), batch::Help.clone()),
            (config::ScannerSubSys.to_string(), scanner::Help.clone()),
            (config::SubnetSubSys.to_string(), subnet::HelpSubnet.clone()),
            (config::CallhomeSubSys.to_string(), callhome::HelpCallhome.clone()),
            (config::DriveSubSys.to_string(), drive::HelpDrive.clone()),
            (config::BrowserSubSys.to_string(), browser::Help.clone()),
            (config::ILMSubSys.to_string(), ilm::Help.clone()),
        ]));
    });
}

/// Sub-systems of the higher crates that tests use for the multi-target logic (this crate owns none of them).
pub const MULTI: &str = config::NotifyWebhookSubSys;
pub const SECRETS: &str = config::IdentityOpenIDSubSys;

fn multi_target_defaults() -> HashMap<String, config::KVS> {
    HashMap::from([
        (
            MULTI.to_string(),
            // tok / tok_ext and zz_long / zz: keys whose environment variable prefixes overlap
            kvs(&[("enable", "off"), ("endpoint", ""), ("auth_token", ""), ("tok", ""), ("tok_ext", ""), ("zz_long", ""), ("zz", "")]),
        ),
        (SECRETS.to_string(), kvs(&[("enable", "off"), ("client_id", ""), ("client_secret", "")])),
    ])
}

fn all_subsystems() -> Vec<&'static str> {
    vec![
        MULTI,
        SECRETS,
        config::APISubSys,
        config::CompressionSubSys,
        config::SiteSubSys,
        config::RegionSubSys,
        config::ScannerSubSys,
        config::SubnetSubSys,
        config::CallhomeSubSys,
        config::DriveSubSys,
        config::ILMSubSys,
        config::BatchSubSys,
        config::BrowserSubSys,
        config::StorageClassSubSys,
        config::HealSubSys,
    ]
}

fn help_kv(key: &str, optional: bool, sensitive: bool, secret: bool) -> config::HelpKV {
    config::HelpKV {
        Key: key.to_string(),
        Type: "string".to_string(),
        Description: format!("test key {key}"),
        Optional: optional,
        Sensitive: sensitive,
        Secret: secret,
        MultipleTargets: true,
    }
}

fn multi_target_help() -> HashMap<String, config::HelpKVS> {
    HashMap::from([
        (
            MULTI.to_string(),
            config::HelpKVS(vec![help_kv("endpoint", false, true, false), help_kv("auth_token", true, true, true)]),
        ),
        (
            SECRETS.to_string(),
            config::HelpKVS(vec![help_kv("client_id", false, false, false), help_kv("client_secret", true, true, true)]),
        ),
        (String::new(), config::HelpKVS(all_subsystems().iter().map(|k| help_kv(k, true, false, false)).collect())),
    ])
}

/// A `KVS` from `key=value` pairs.
pub fn kvs(pairs: &[(&str, &str)]) -> config::KVS {
    config::KVS(pairs.iter().map(|(k, v)| config::KV { Key: k.to_string(), Value: v.to_string(), ..Default::default() }).collect())
}

/// A scratch directory unique to the test (removed first).
pub fn scratch(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("s3l_config_{}_{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Output of a child run of this test binary.
pub struct Child {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

/// Runs the ignored test `test` (a path like `console::child_entry`) of this binary in a child process with
/// `S3L_CASE=case`: for code that exits the process or that must run before any global hook is installed.
pub fn run_child(test: &str, case: &str) -> Child {
    let exe = std::env::current_exe().unwrap();
    let o = std::process::Command::new(exe)
        .args(["--exact", test, "--ignored", "--nocapture", "--test-threads=1"])
        .env("S3L_CASE", case)
        .env_remove("NO_COLOR")
        .output()
        .unwrap();
    Child { code: o.status.code(), stdout: String::from_utf8_lossy(&o.stdout).to_string(), stderr: String::from_utf8_lossy(&o.stderr).to_string() }
}

/// The case a child run was started for (None in a normal run).
pub fn child_case() -> Option<String> {
    std::env::var("S3L_CASE").ok()
}

/// Captures what the storage-class "log once" hook reports; a pending panic request makes the hook panic.
pub struct LogCapture {
    pub lines: parking_lot::Mutex<Vec<(String, String)>>,
    pub panic_next: std::sync::atomic::AtomicBool,
}

static CAPTURE: LogCapture = LogCapture { lines: parking_lot::Mutex::new(Vec::new()), panic_next: std::sync::atomic::AtomicBool::new(false) };
static HOOK: Once = Once::new();

fn capture_hook(err: anyhow::Error, id: &str) {
    CAPTURE.lines.lock().push((err.to_string(), id.to_string()));
    if CAPTURE.panic_next.swap(false, std::sync::atomic::Ordering::SeqCst) {
        panic!("log hook failed for {id}");
    }
}

/// Installs the capturing hook (once per process).
pub fn log_capture() -> &'static LogCapture {
    HOOK.call_once(|| assert!(storageclass::SetLogOnceHook(capture_hook)));
    &CAPTURE
}
