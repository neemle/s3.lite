//! silo-pkg shim `quick` (owner: G5) -- github.com/pgsty/silo-pkg/v3/quick
//! Versioned JSON config file helper: load/save a config struct from a local file or from etcd.
//! Go's `Config` interface is modelled as a concrete struct (it must be `Default` + embeddable).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
use crate::prelude::*;
use crate::vendor::etcd;
use once_cell::sync::Lazy;
use parking_lot::RwLock as PLRwLock;
use serde::de::DeserializeOwned;
use std::fmt;
use std::io::Write as _;
use std::path::Path;

// ------------------------------------------------------------------------------------------------
// etcd client abstraction: Go passes `*clientv3.Client` (nil == use local files).
// ------------------------------------------------------------------------------------------------

/// Anything that can yield an optional etcd client (the call sites pass `&globalEtcdClient`).
pub trait EtcdClientRef {
    fn client(&self) -> Option<Arc<etcd::Client>>;
}
impl EtcdClientRef for Option<Arc<etcd::Client>> {
    fn client(&self) -> Option<Arc<etcd::Client>> {
        self.clone()
    }
}
impl EtcdClientRef for Arc<etcd::Client> {
    fn client(&self) -> Option<Arc<etcd::Client>> {
        Some(self.clone())
    }
}
impl EtcdClientRef for PLRwLock<Option<Arc<etcd::Client>>> {
    fn client(&self) -> Option<Arc<etcd::Client>> {
        self.read().clone()
    }
}
impl<T: EtcdClientRef, F> EtcdClientRef for Lazy<T, F>
where
    F: FnOnce() -> T,
{
    fn client(&self) -> Option<Arc<etcd::Client>> {
        (**self).client()
    }
}

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    match tokio::runtime::Handle::try_current() {
        Ok(h) => tokio::task::block_in_place(|| h.block_on(f)),
        Err(_) => tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio runtime")
            .block_on(f),
    }
}

// ------------------------------------------------------------------------------------------------
// Config
// ------------------------------------------------------------------------------------------------

/// Field - a (dotted) field name and the value that differs (stand-in for structs.Field).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Field {
    pub name: String,
    pub value: serde_json::Value,
}

impl Field {
    pub fn Name(&self) -> &str {
        &self.name
    }
    pub fn Value(&self) -> &serde_json::Value {
        &self.value
    }
}

/// Config - generic versioned configuration (Go: interface Config).
#[derive(Clone, Default)]
pub struct Config {
    data: serde_json::Value,
    clnt: Option<Arc<etcd::Client>>,
}

impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config").field("data", &self.data).finish()
    }
}

/// CheckData - checks the input is a struct-like value having a "version" member.
pub fn CheckData(data: &serde_json::Value) -> Result<()> {
    match data.as_object() {
        None => Err(anyhow!("Invalid argument")),
        Some(o) => {
            if !o.contains_key("version") {
                return Err(anyhow!("Config struct must have a Version member"));
            }
            Ok(())
        }
    }
}

/// New - instantiate a new config from the given data (must serialize to a JSON object with "version").
pub fn New<T: Serialize + ?Sized>(data: &T) -> Result<Config> {
    New_with(data, None)
}

fn New_with<T: Serialize + ?Sized>(data: &T, clnt: Option<Arc<etcd::Client>>) -> Result<Config> {
    let v = serde_json::to_value(data)?;
    CheckData(&v)?;
    Ok(Config { data: v, clnt })
}

impl Config {
    /// String - JSON representation (indented) of the config data.
    pub fn String(&self) -> String {
        serde_json::to_string_pretty(&self.data).unwrap_or_default()
    }

    /// Version - returns the current config version.
    pub fn Version(&self) -> String {
        self.data
            .get("version")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string()
    }

    /// Data - returns the underlying data.
    pub fn Data(&self) -> &serde_json::Value {
        &self.data
    }

    /// Save - writes the config to the given file (or etcd key).
    pub fn Save(&self, filename: &str) -> Result<()> {
        let b = serde_json::to_vec_pretty(&self.data)?;
        match &self.clnt {
            Some(c) => saveFileConfigEtcd(filename, c, &b),
            None => saveFileConfig(filename, &b),
        }
    }

    /// Load - reads the config from the given file (or etcd key) replacing the held data.
    pub fn Load(&mut self, filename: &str) -> Result<()> {
        let b = match &self.clnt {
            Some(c) => loadFileConfigEtcd(filename, c)?,
            None => loadFileConfig(filename)?,
        };
        self.data = serde_json::from_slice(&b)?;
        CheckData(&self.data)?;
        Ok(())
    }

    /// Diff - top level fields of `self` that differ from `c`.
    pub fn Diff(&self, c: &Config) -> Result<Vec<Field>> {
        let a = self.data.as_object().ok_or_else(|| anyhow!("Invalid argument"))?;
        let b = c.data.as_object().ok_or_else(|| anyhow!("Invalid argument"))?;
        let mut out = Vec::new();
        for (k, v) in a.iter() {
            if b.get(k) != Some(v) {
                out.push(Field { name: k.clone(), value: v.clone() });
            }
        }
        Ok(out)
    }

    /// DeepDiff - like Diff but recurses into nested objects; names are dotted paths.
    pub fn DeepDiff(&self, c: &Config) -> Result<Vec<Field>> {
        fn walk(prefix: &str, a: &serde_json::Value, b: Option<&serde_json::Value>, out: &mut Vec<Field>) {
            match (a, b) {
                (serde_json::Value::Object(ao), Some(serde_json::Value::Object(bo))) => {
                    for (k, v) in ao.iter() {
                        let name = if prefix.is_empty() { k.clone() } else { format!("{}.{}", prefix, k) };
                        walk(&name, v, bo.get(k), out);
                    }
                }
                (a, Some(b)) if a == b => {}
                (a, _) => out.push(Field { name: prefix.to_string(), value: a.clone() }),
            }
        }
        if !self.data.is_object() || !c.data.is_object() {
            return Err(anyhow!("Invalid argument"));
        }
        let mut out = Vec::new();
        walk("", &self.data, Some(&c.data), &mut out);
        Ok(out)
    }
}

// ------------------------------------------------------------------------------------------------
// File / etcd IO
// ------------------------------------------------------------------------------------------------

fn saveFileConfig(filename: &str, data: &[u8]) -> Result<()> {
    if let Some(dir) = Path::new(filename).parent() {
        if !dir.as_os_str().is_empty() {
            std::fs::create_dir_all(dir)?;
        }
    }
    // Atomic write: temp file in the same directory, then rename.
    let tmp = format!("{}.{}.tmp", filename, uuid::Uuid::new_v4().simple());
    {
        let mut f = std::fs::File::create(&tmp)?;
        #[cfg(windows)]
        {
            // Windows readers expect CRLF.
            let s = String::from_utf8_lossy(data).replace('\n', "\r\n");
            f.write_all(s.as_bytes())?;
        }
        #[cfg(not(windows))]
        f.write_all(data)?;
        f.sync_all()?;
    }
    if let Err(e) = std::fs::rename(&tmp, filename) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(())
}

fn loadFileConfig(filename: &str) -> Result<Vec<u8>> {
    let mut b = std::fs::read(filename)?;
    #[cfg(windows)]
    {
        // Remove carriage returns on Windows.
        b.retain(|c| *c != b'\r');
    }
    Ok(b)
}

fn saveFileConfigEtcd(filename: &str, clnt: &Arc<etcd::Client>, data: &[u8]) -> Result<()> {
    let s = std::str::from_utf8(data)?;
    block_on(clnt.PutKey(&(), filename, s))?;
    Ok(())
}

fn loadFileConfigEtcd(filename: &str, clnt: &Arc<etcd::Client>) -> Result<Vec<u8>> {
    let resp = block_on(clnt.GetKey(&(), filename))?;
    if resp.Kvs.is_empty() {
        return Err(std::io::Error::new(std::io::ErrorKind::NotFound, "file does not exist").into());
    }
    Ok(resp.Kvs[0].Value.clone())
}

// ------------------------------------------------------------------------------------------------
// Package level API
// ------------------------------------------------------------------------------------------------

/// GetVersion - extracts the "version" of the config stored in filename (file or etcd).
pub fn GetVersion<C: EtcdClientRef + ?Sized>(filename: &str, clnt: &C) -> Result<String> {
    let b = match clnt.client() {
        Some(c) => loadFileConfigEtcd(filename, &c)?,
        None => loadFileConfig(filename)?,
    };
    #[derive(Deserialize)]
    struct V {
        #[serde(default)]
        version: String,
    }
    let v: V = serde_json::from_slice(&b)?;
    Ok(v.version)
}

/// LoadConfig - loads json config from filename (or etcd) into `data`, returns the Config.
pub fn LoadConfig<C: EtcdClientRef + ?Sized, T: Serialize + DeserializeOwned>(
    filename: &str,
    clnt: &C,
    data: &mut T,
) -> Result<Config> {
    let c = clnt.client();
    let b = match &c {
        Some(cl) => loadFileConfigEtcd(filename, cl)?,
        None => loadFileConfig(filename)?,
    };
    *data = serde_json::from_slice(&b)?;
    New_with(&*data, c)
}

/// SaveConfig - saves `data` as json to filename (or etcd).
pub fn SaveConfig<C: EtcdClientRef + ?Sized, T: Serialize + ?Sized>(data: &T, filename: &str, clnt: &C) -> Result<()> {
    let cfg = New_with(data, clnt.client())?;
    cfg.Save(filename)
}
