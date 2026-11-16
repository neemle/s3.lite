//! pkg shim `quick` -- pkg/quick (v3.16.1: quick.go, encoding.go, errorutil.go)
//! Versioned JSON config file helper: load/save a config struct from a local file or from etcd.
//! Go's `Config` interface is modelled as a concrete struct (it must be `Default` + embeddable).
//!
//! Loading goes through `godecode` (encoding/json's rules: case insensitive field names, a JSON array is not a struct, the
//! Go type named in a type error is derived from what the serde visitor asks for: `int`, `main.Inner`, `[]string`,
//! `map[string]string`). Differences from Go that remain (the Rust side has serde values instead of reflection): all Rust
//! integer widths of 64 bits print as the Go `int`, map keys inside the saved JSON follow the serde field order instead
//! of Go's sorted keys, and YAML files use serde_yaml (the texts of yaml.v3 are not reproduced).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use once_cell::sync::Lazy;
use parking_lot::RwLock as PLRwLock;
use serde::de::DeserializeOwned;
use std::fmt;
use std::io::Write as _;
use std::path::Path;

mod godecode;

// ------------------------------------------------------------------------------------------------
// etcd client abstraction: Go passes `*clientv3.Client` (nil == use local files).
// ------------------------------------------------------------------------------------------------

/// The key value store a config file lives in instead of the local disk: etcd, implemented by `s3lite-etcd` (this crate
/// ranks below it).
#[async_trait::async_trait]
pub trait ConfigStore: Send + Sync {
    /// The value of a key, `None` when it does not exist.
    async fn get(&self, key: &str) -> Result<Option<Vec<u8>>>;
    async fn put(&self, key: &str, value: &[u8]) -> Result<()>;
    /// The endpoints of the store, for the error texts.
    fn endpoints(&self) -> Vec<String>;
}

/// Anything that can yield an optional etcd client (the call sites pass `&globalEtcdClient`).
pub trait EtcdClientRef {
    fn client(&self) -> Option<Arc<dyn ConfigStore>>;
}
impl EtcdClientRef for Option<Arc<dyn ConfigStore>> {
    fn client(&self) -> Option<Arc<dyn ConfigStore>> {
        self.clone()
    }
}
impl<S: ConfigStore + 'static> EtcdClientRef for Option<Arc<S>> {
    fn client(&self) -> Option<Arc<dyn ConfigStore>> {
        self.clone().map(|c| c as Arc<dyn ConfigStore>)
    }
}
impl<S: ConfigStore + 'static> EtcdClientRef for Arc<S> {
    fn client(&self) -> Option<Arc<dyn ConfigStore>> {
        Some(self.clone() as Arc<dyn ConfigStore>)
    }
}
impl<S: ConfigStore + 'static> EtcdClientRef for PLRwLock<Option<Arc<S>>> {
    fn client(&self) -> Option<Arc<dyn ConfigStore>> {
        self.read().clone().map(|c| c as Arc<dyn ConfigStore>)
    }
}
impl<T: EtcdClientRef, F> EtcdClientRef for Lazy<T, F>
where
    F: FnOnce() -> T,
{
    fn client(&self) -> Option<Arc<dyn ConfigStore>> {
        (**self).client()
    }
}

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    s3lite_rt::block_on(f)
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
    clnt: Option<Arc<dyn ConfigStore>>,
}

impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config").field("data", &self.data).finish()
    }
}

/// goStructName - the short Go-style name of a type (`pkg::Config` -> `Config`).
fn goStructName<T: ?Sized>() -> String {
    std::any::type_name::<T>().rsplit("::").next().unwrap_or("").trim_end_matches('>').to_string()
}

/// CheckData - checks the input is a struct-like value having a "version" member holding a string.
pub fn CheckData(data: &serde_json::Value) -> Result<()> {
    checkDataNamed(data, "")
}

fn checkDataNamed(data: &serde_json::Value, name: &str) -> Result<()> {
    let o = data.as_object().ok_or_else(|| anyhow!("interface must be struct type"))?;
    match o.get("version") {
        None => Err(anyhow!("struct \u{2018}{}\u{2019} must have field \u{2018}Version\u{2019}", name)),
        Some(v) if !v.is_string() => {
            Err(anyhow!("\u{2018}Version\u{2019} field in struct \u{2018}{}\u{2019} must be a string type", name))
        }
        Some(_) => Ok(()),
    }
}

/// New - instantiate a new config from the given data (must serialize to a JSON object with "version").
pub fn New<T: Serialize + ?Sized>(data: &T) -> Result<Config> {
    New_with(data, None)
}

fn New_with<T: Serialize + ?Sized>(data: &T, clnt: Option<Arc<dyn ConfigStore>>) -> Result<Config> {
    let v = serde_json::to_value(data)?;
    checkDataNamed(&v, &goStructName::<T>())?;
    Ok(Config { data: v, clnt })
}

// ------------------------------------------------------------------------------------------------
// Encodings (encoding.go): JSON (tab indented, HTML escaped like encoding/json) and YAML by file extension
// ------------------------------------------------------------------------------------------------

/// goMarshalIndent - json.MarshalIndent(v, "", "\t"): tab indentation, the HTML-safe escaping of `<`, `>`, `&`, U+2028
/// and U+2029 inside strings and Go's float64 formatting (`0`, `2.5`, `1e+21`).
pub fn goMarshalIndent(v: &serde_json::Value) -> Result<Vec<u8>> {
    let mut out = String::new();
    writeGoJSON(v, 0, &mut out)?;
    Ok(out.into_bytes())
}

fn writeGoJSON(v: &serde_json::Value, depth: usize, out: &mut String) -> Result<()> {
    use serde_json::Value;
    match v {
        Value::Object(o) if !o.is_empty() => writeGoItems(o.iter().map(|(k, v)| (Some(k.as_str()), v)), ('{', '}'), depth, out),
        Value::Array(a) if !a.is_empty() => writeGoItems(a.iter().map(|v| (None, v)), ('[', ']'), depth, out),
        Value::Object(_) => Ok(out.push_str("{}")),
        Value::Array(_) => Ok(out.push_str("[]")),
        Value::String(s) => Ok(out.push_str(&goEscape(&serde_json::to_string(s)?))),
        Value::Number(n) => Ok(out.push_str(&goNumber(n))),
        other => Ok(out.push_str(&other.to_string())),
    }
}

fn writeGoItems<'a>(
    items: impl Iterator<Item = (Option<&'a str>, &'a serde_json::Value)>,
    brackets: (char, char),
    depth: usize,
    out: &mut String,
) -> Result<()> {
    out.push(brackets.0);
    for (i, (key, v)) in items.enumerate() {
        out.push_str(if i == 0 { "\n" } else { ",\n" });
        out.push_str(&"\t".repeat(depth + 1));
        if let Some(k) = key {
            out.push_str(&goEscape(&serde_json::to_string(k)?));
            out.push_str(": ");
        }
        writeGoJSON(v, depth + 1, out)?;
    }
    out.push('\n');
    out.push_str(&"\t".repeat(depth));
    out.push(brackets.1);
    Ok(())
}

// goEscape - the HTML-safe escapes encoding/json applies inside strings (they only occur inside strings)
fn goEscape(s: &str) -> String {
    s.replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

// goNumber - encoding/json's float64 encoder: 'f' format, 'e' below 1e-6 or from 1e21 (exponent cleaned to e-7 / e+21)
fn goNumber(n: &serde_json::Number) -> String {
    let f = match n.as_f64() {
        Some(f) if n.is_f64() => f,
        _ => return n.to_string(),
    };
    let abs = f.abs();
    if abs == 0.0 || (1e-6..1e21).contains(&abs) {
        return format!("{}", f);
    }
    let e = format!("{:e}", f);
    match e.split_once('e') {
        Some((m, x)) if !x.starts_with('-') => format!("{}e+{:0>2}", m, x),
        _ => e,
    }
}

// isYAML - ext2EncFormat: yml / yaml (any case) select the YAML encoder, everything else JSON
fn isYAML(filename: &str) -> bool {
    let base = filename.rsplit(|c| c == '/' || c == std::path::MAIN_SEPARATOR).next().unwrap_or("");
    let ext = match base.rfind('.') {
        Some(i) => base[i..].to_lowercase(),
        None => String::new(),
    };
    matches!(ext.trim_start_matches('.'), "yml" | "yaml")
}

fn marshalFor(filename: &str, v: &serde_json::Value) -> Result<Vec<u8>> {
    if isYAML(filename) {
        return Ok(serde_yaml::to_string(v)?.into_bytes());
    }
    goMarshalIndent(v)
}

// terminalWidth - pb.GetTerminalWidth: the columns of the terminal on stdout (None when it is not a terminal)
#[cfg(unix)]
fn terminalWidth() -> Option<i64> {
    let mut ws = libc::winsize { ws_row: 0, ws_col: 0, ws_xpixel: 0, ws_ypixel: 0 };
    // SAFETY: ws is a valid out pointer for TIOCGWINSZ.
    let rc = unsafe { libc::ioctl(1, libc::TIOCGWINSZ, &mut ws) };
    (rc == 0 && ws.ws_col > 0).then_some(ws.ws_col as i64)
}

#[cfg(not(unix))]
fn terminalWidth() -> Option<i64> {
    None
}

// errorFmt of errorutil.go: "%5d: %s  <<<<"
fn errorLine(n: usize, line: &str) -> String {
    format!("{:>5}: {}  <<<<", n, line)
}

/// JSONKind - the JSON kind a value has in the type errors ("object", "array", "string", "number", "bool", "null").
pub fn JSONKind(v: &serde_json::Value) -> &'static str {
    godecode::kindOf(v)
}

/// FormatJSONSyntaxError - the highlighted line of the input around the JSON syntax error at `offset`.
pub fn FormatJSONSyntaxError(data: &[u8], offset: i64) -> String {
    FormatJSONSyntaxErrorWidth(data, offset, terminalWidth())
}

/// FormatJSONSyntaxErrorWidth - FormatJSONSyntaxError for a terminal of `termWidth` columns (25 when unknown).
pub fn FormatJSONSyntaxErrorWidth(data: &[u8], offset: i64, termWidth: Option<i64>) -> String {
    let termWidth: i64 = termWidth.unwrap_or(25);
    let errorShift = errorLine(1, "").len() as i64;
    let (readLine, errLine) = readErrorLine(data, offset);
    let lineLen = readLine.len() as i64;
    let mut idx = lineLen - termWidth + errorShift;
    if idx < 0 || idx > lineLen - 1 {
        idx = 0;
    }
    errorLine(errLine, &String::from_utf8_lossy(&readLine[idx as usize..]))
}

// readErrorLine - the bytes of the line holding the byte at `offset` (tabs as spaces, cut at a carriage return) and its number
fn readErrorLine(data: &[u8], offset: i64) -> (Vec<u8>, usize) {
    let mut readLine: Vec<u8> = Vec::new();
    let mut errLine = 1usize;
    for (i, &b) in data.iter().enumerate() {
        if i as i64 + 1 > offset || b == b'\r' {
            break;
        }
        match b {
            b'\n' => {
                readLine.clear();
                errLine += 1;
            }
            // Go writes the space and then falls through to write the tab byte itself
            b'\t' => readLine.extend_from_slice(b" \t"),
            _ => readLine.push(b),
        }
    }
    (readLine, errLine)
}

// jsonOffset - the byte offset encoding/json reports for a syntax error: bytes read up to and including the offending one
fn jsonOffset(b: &[u8], e: &serde_json::Error) -> i64 {
    if e.is_eof() {
        return b.len() as i64;
    }
    let lines: Vec<&[u8]> = b.split(|c| *c == b'\n').collect();
    let before: usize = lines.iter().take(e.line().saturating_sub(1)).map(|l| l.len() + 1).sum();
    let width = lines.get(e.line().saturating_sub(1)).map_or(0, |l| l.len());
    (before + e.column().min(width + 1)) as i64
}

/// goJSONError - jsonEncoding.Unmarshal's error text for a serde_json failure on `b`. Parsing into a `Value` fails
/// only with syntax errors (type errors come later, from godecode).
fn goJSONError(b: &[u8], e: serde_json::Error) -> Error {
    anyhow!("unable to parse JSON schema due to a syntax error at '{}'", FormatJSONSyntaxError(b, jsonOffset(b, &e)))
}

// dropNulls - json.Unmarshal treats a null as "leave the field alone": remove the object members that are null
fn dropNulls(v: serde_json::Value) -> serde_json::Value {
    match v {
        serde_json::Value::Object(o) => {
            serde_json::Value::Object(o.into_iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k, dropNulls(v))).collect())
        }
        serde_json::Value::Array(a) => serde_json::Value::Array(a.into_iter().map(dropNulls).collect()),
        other => other,
    }
}

/// unmarshalFor - toUnmarshaller(ext): YAML for yml / yaml files, JSON otherwise. `None` is a document that is the
/// JSON `null`, which Go decodes as a no-op.
fn unmarshalFor<T: DeserializeOwned>(filename: &str, b: &[u8], top: Option<&str>) -> Result<Option<T>> {
    if isYAML(filename) {
        return Ok(Some(serde_yaml::from_slice(b)?));
    }
    let v: serde_json::Value = serde_json::from_slice(b).map_err(|e| goJSONError(b, e))?;
    if v.is_null() {
        return Ok(None);
    }
    // encoding/json fills the value: case insensitive field names, Go's type errors
    godecode::decode(v, &godecode::Names::forType::<T>(top)).map(Some).map_err(|e| anyhow!("{}", e))
}

impl Config {
    /// String - JSON representation (tab indented) of the config data.
    pub fn String(&self) -> String {
        goMarshalIndent(&self.data).map(|b| String::from_utf8_lossy(&b).to_string()).unwrap_or_default()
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

    /// Save - writes the config to the given file (or etcd key). An existing file is first copied to `<file>.old`.
    pub fn Save(&self, filename: &str) -> Result<()> {
        if let Some(c) = &self.clnt {
            return saveFileConfigEtcd(filename, c, &marshalFor(filename, &self.data)?);
        }
        // Backup if given file exists (a missing file is ignored)
        match std::fs::read(filename) {
            Ok(old) => writeFile(&format!("{}.old", filename), &old)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        saveFileConfig(filename, &marshalFor(filename, &self.data)?)
    }

    /// Load - reads the config from the given file (or etcd key) replacing the held data.
    pub fn Load(&mut self, filename: &str) -> Result<()> {
        let b = match &self.clnt {
            Some(c) => loadFileConfigEtcd(filename, c)?,
            None => loadFileConfig(filename)?,
        };
        if let Some(v) = unmarshalFor::<serde_json::Value>(filename, &b, None)? {
            // a generic value stands for the struct Go decodes into: a null leaves the field alone
            self.data = dropNulls(v);
        }
        Ok(())
    }

    /// Diff - the fields of `self` whose name is not a field of `c` (quick.config.Diff compares names).
    pub fn Diff(&self, c: &Config) -> Result<Vec<Field>> {
        let a = self.data.as_object().ok_or_else(|| anyhow!("interface must be struct type"))?;
        let b = c.data.as_object().ok_or_else(|| anyhow!("interface must be struct type"))?;
        Ok(a.iter().filter(|(k, _)| !b.contains_key(*k)).map(|(k, v)| Field { name: k.clone(), value: v.clone() }).collect())
    }

    /// DeepDiff - the fields of `self` whose value does not appear as the value of any field of `c`
    /// (quick.config.DeepDiff matches values with reflect.DeepEqual).
    pub fn DeepDiff(&self, c: &Config) -> Result<Vec<Field>> {
        let a = self.data.as_object().ok_or_else(|| anyhow!("interface must be struct type"))?;
        let b = c.data.as_object().ok_or_else(|| anyhow!("interface must be struct type"))?;
        Ok(a.iter().filter(|(_, v)| !b.values().any(|w| w == *v)).map(|(k, v)| Field { name: k.clone(), value: v.clone() }).collect())
    }
}

// ------------------------------------------------------------------------------------------------
// File / etcd IO
// ------------------------------------------------------------------------------------------------

// writeFile - safe.CreateFile + Write + Close: parent directories 0700, a 0600 temporary file renamed into place.
fn writeFile(filename: &str, data: &[u8]) -> Result<()> {
    if let Some(dir) = Path::new(filename).parent() {
        if !dir.as_os_str().is_empty() {
            mkdirAll0700(dir)?;
        }
    }
    let base = Path::new(filename).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
    let tmp = Path::new(filename).with_file_name(format!("$tmpfile.{}.{}", base, uuid::Uuid::new_v4().simple()));
    let done = createPrivate(&tmp).and_then(|mut f| f.write_all(data)).and_then(|_| std::fs::rename(&tmp, filename));
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    Ok(done?)
}

fn mkdirAll0700(dir: &Path) -> std::io::Result<()> {
    let mut b = std::fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
    b.create(dir)
}

fn createPrivate(path: &Path) -> std::io::Result<std::fs::File> {
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    o.open(path)
}

// Windows readers expect CRLF, on disk and in etcd.
#[cfg(windows)]
fn toNative(data: &[u8]) -> Vec<u8> {
    String::from_utf8_lossy(data).replace('\n', "\r\n").into_bytes()
}

#[cfg(not(windows))]
fn toNative(data: &[u8]) -> Vec<u8> {
    data.to_vec()
}

// Remove carriage returns on Windows.
#[cfg(windows)]
fn fromNative(b: Vec<u8>) -> Vec<u8> {
    String::from_utf8_lossy(&b).replace("\r\n", "\n").into_bytes()
}

#[cfg(not(windows))]
fn fromNative(b: Vec<u8>) -> Vec<u8> {
    b
}

fn saveFileConfig(filename: &str, data: &[u8]) -> Result<()> {
    writeFile(filename, &toNative(data))
}

/// GoOpenError - os.ReadFile's error: "open <path>: <strerror in lower case>" (the io::ErrorKind is kept for IsNotExist).
pub fn GoOpenError(filename: &str, e: std::io::Error) -> Error {
    let msg = match e.kind() {
        std::io::ErrorKind::NotFound => "no such file or directory".to_string(),
        std::io::ErrorKind::PermissionDenied => "permission denied".to_string(),
        _ => {
            let t = e.to_string();
            let t = t.split(" (os error").next().unwrap_or("").to_string();
            let mut c = t.chars();
            c.next().map(|f| f.to_lowercase().collect::<String>() + c.as_str()).unwrap_or_default()
        }
    };
    std::io::Error::new(e.kind(), format!("open {}: {}", filename, msg)).into()
}

fn loadFileConfig(filename: &str) -> Result<Vec<u8>> {
    Ok(fromNative(std::fs::read(filename).map_err(|e| GoOpenError(filename, e))?))
}

// etcdError - the texts of encoding.go for a failed etcd call
fn etcdError(clnt: &Arc<dyn ConfigStore>, err: Error) -> Error {
    EtcdErrorFor(&clnt.endpoints(), err)
}

/// EtcdErrorFor - the error Load/Save report for a failed etcd call; `endpoints` print like a Go []string. A deadline
/// error means no endpoint answered.
pub fn EtcdErrorFor(endpoints: &[String], err: Error) -> Error {
    let endpoints = format!("[{}]", endpoints.join(" "));
    if err.to_string() == "context deadline exceeded" {
        return anyhow!("etcd setup is unreachable, please check your endpoints {}", endpoints);
    }
    anyhow!("unexpected error {} returned by etcd setup, please check your endpoints {}", err, endpoints)
}

fn saveFileConfigEtcd(filename: &str, clnt: &Arc<dyn ConfigStore>, data: &[u8]) -> Result<()> {
    let data = toNative(data);
    std::str::from_utf8(&data)?;
    block_on(clnt.put(filename, &data)).map_err(|e| etcdError(clnt, e))?;
    Ok(())
}

fn loadFileConfigEtcd(filename: &str, clnt: &Arc<dyn ConfigStore>) -> Result<Vec<u8>> {
    match block_on(clnt.get(filename)).map_err(|e| etcdError(clnt, e))? {
        Some(value) => Ok(fromNative(value)),
        None => Err(std::io::Error::new(std::io::ErrorKind::NotFound, "file does not exist").into()),
    }
}

// ------------------------------------------------------------------------------------------------
// Package level API
// ------------------------------------------------------------------------------------------------

/// GetVersion - extracts the "version" of the config stored in filename (file or etcd).
pub fn GetVersion<C: EtcdClientRef + ?Sized>(filename: &str, clnt: &C) -> Result<String> {
    #[derive(Serialize, Deserialize, Default)]
    struct V {
        #[serde(default, rename = "version", alias = "Version")]
        version: String,
    }
    let mut v = V::default();
    // the Go value is an anonymous struct, which is how its type shows in a type error
    let qc = loadConfigAs(filename, clnt, &mut v, Some("struct { Version string }"))?;
    Ok(qc.Version())
}

/// LoadConfig - loads json config from filename (or etcd) into `data`, returns the Config.
pub fn LoadConfig<C: EtcdClientRef + ?Sized, T: Serialize + DeserializeOwned>(
    filename: &str,
    clnt: &C,
    data: &mut T,
) -> Result<Config> {
    loadConfigAs(filename, clnt, data, None)
}

// LoadConfig; `top` names the Go type of `data` when it is not a named struct (type errors print it)
fn loadConfigAs<C: EtcdClientRef + ?Sized, T: Serialize + DeserializeOwned>(
    filename: &str,
    clnt: &C,
    data: &mut T,
    top: Option<&str>,
) -> Result<Config> {
    let c = clnt.client();
    let b = match &c {
        Some(cl) => loadFileConfigEtcd(filename, cl)?,
        None => loadFileConfig(filename)?,
    };
    if let Some(v) = unmarshalFor::<T>(filename, &b, top)? {
        *data = v;
    }
    New_with(&*data, c)
}

/// SaveConfig - saves `data` as json to filename (or etcd).
pub fn SaveConfig<C: EtcdClientRef + ?Sized, T: Serialize + ?Sized>(data: &T, filename: &str, clnt: &C) -> Result<()> {
    let cfg = New_with(data, clnt.client())?;
    cfg.Save(filename)
}
