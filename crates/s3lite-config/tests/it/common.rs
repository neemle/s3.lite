//! Shared helpers: the process environment and the config registries are global, so every test that reads the
//! environment or registers defaults takes the kernel's env lock through [`env_with`].
use s3lite_config::internal::config::{self, api, batch, compress, drive, heal, ilm, scanner, storageclass};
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
    let guard = env::lock_set_env();
    env::set_env_on();
    register();
    let mut test_env = Env { _guard: guard, keys: Vec::new() };
    for (k, value) in pairs {
        test_env.set(k, value);
    }
    test_env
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
            (config::COMPRESSION_SUB_SYS.to_string(), compress::DEFAULT_KVS.clone()),
            (config::SITE_SUB_SYS.to_string(), config::DEFAULT_SITE_KVS.clone()),
            (config::REGION_SUB_SYS.to_string(), config::DEFAULT_REGION_KVS.clone()),
            (config::API_SUB_SYS.to_string(), api::DEFAULT_KVS.clone()),
            (config::SCANNER_SUB_SYS.to_string(), scanner::DEFAULT_KVS.clone()),
            (config::DRIVE_SUB_SYS.to_string(), drive::DEFAULT_KVS.clone()),
            (config::ILM_SUB_SYS.to_string(), ilm::DEFAULT_KVS.clone()),
            (config::BATCH_SUB_SYS.to_string(), batch::DEFAULT_KVS.clone()),
            (config::STORAGE_CLASS_SUB_SYS.to_string(), storageclass::DEFAULT_KVS.clone()),
            (config::HEAL_SUB_SYS.to_string(), heal::DEFAULT_KVS.clone()),
        ]);
        config::register_default_kvs(kvs);
        config::register_default_kvs(multi_target_defaults());
        config::register_help_sub_sys(multi_target_help());
        config::register_help_sub_sys(HashMap::from([
            (config::SITE_SUB_SYS.to_string(), config::SITE_HELP.clone()),
            (config::REGION_SUB_SYS.to_string(), config::REGION_HELP.clone()),
            (config::API_SUB_SYS.to_string(), api::HELP.clone()),
            (config::STORAGE_CLASS_SUB_SYS.to_string(), storageclass::HELP.clone()),
            (config::COMPRESSION_SUB_SYS.to_string(), compress::HELP.clone()),
            (config::HEAL_SUB_SYS.to_string(), heal::HELP.clone()),
            (config::BATCH_SUB_SYS.to_string(), batch::HELP.clone()),
            (config::SCANNER_SUB_SYS.to_string(), scanner::HELP.clone()),
            (config::DRIVE_SUB_SYS.to_string(), drive::HELP_DRIVE.clone()),
            (config::ILM_SUB_SYS.to_string(), ilm::HELP.clone()),
        ]));
    });
}

/// Sub-systems of the higher crates that tests use for the multi-target logic (this crate owns none of them).
pub const MULTI: &str = config::NOTIFY_WEBHOOK_SUB_SYS;
pub const SECRETS: &str = config::IDENTITY_OPEN_ID_SUB_SYS;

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
        config::API_SUB_SYS,
        config::COMPRESSION_SUB_SYS,
        config::SITE_SUB_SYS,
        config::REGION_SUB_SYS,
        config::SCANNER_SUB_SYS,
        config::DRIVE_SUB_SYS,
        config::ILM_SUB_SYS,
        config::BATCH_SUB_SYS,
        config::STORAGE_CLASS_SUB_SYS,
        config::HEAL_SUB_SYS,
    ]
}

fn help_kv(key: &str, optional: bool, sensitive: bool, secret: bool) -> config::HelpKV {
    config::HelpKV {
        key: key.to_string(),
        type_: "string".to_string(),
        description: format!("test key {key}"),
        optional: optional,
        sensitive: sensitive,
        secret: secret,
        multiple_targets: true,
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
    config::KVS(pairs.iter().map(|(k, test_kvs)| config::KV { key: k.to_string(), value: test_kvs.to_string(), ..Default::default() }).collect())
}

/// A scratch directory unique to the test (removed first).
pub fn scratch(tag: &str) -> std::path::PathBuf {
    let test_temp_dir = std::env::temp_dir().join(format!("s3l_config_{}_{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&test_temp_dir);
    std::fs::create_dir_all(&test_temp_dir).unwrap();
    test_temp_dir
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
    let output = std::process::Command::new(exe)
        .args(["--exact", test, "--ignored", "--nocapture", "--test-threads=1"])
        .env("S3L_CASE", case)
        .env_remove("NO_COLOR")
        .output()
        .unwrap();
    Child { code: output.status.code(), stdout: String::from_utf8_lossy(&output.stdout).to_string(), stderr: String::from_utf8_lossy(&output.stderr).to_string() }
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
    HOOK.call_once(|| assert!(storageclass::set_log_once_hook(capture_hook)));
    &CAPTURE
}
