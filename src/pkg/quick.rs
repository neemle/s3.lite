//! silo-pkg shim `quick` -- github.com/pgsty/silo-pkg/v3/quick (v3.16.1: quick.go, encoding.go, errorutil.go)
//! Versioned JSON config file helper: load/save a config struct from a local file or from etcd.
//! Go's `Config` interface is modelled as a concrete struct (it must be `Default` + embeddable).
//!
//! Differences from Go that remain (the Rust side has serde values instead of reflection): the Go type named in a
//! JSON type error is derived from the serde "expected" text (int / string / bool / float64 only), map keys inside the
//! saved JSON follow the serde field order instead of Go's sorted keys, and YAML files use serde_yaml (the texts of
//! yaml.v3 are not reproduced).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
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
    crate::vendor::util::block_on(f)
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

fn New_with<T: Serialize + ?Sized>(data: &T, clnt: Option<Arc<etcd::Client>>) -> Result<Config> {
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
    (rc == 0 && ws.ws_col > 0).then(|| ws.ws_col as i64)
}

#[cfg(not(unix))]
fn terminalWidth() -> Option<i64> {
    None
}

// errorFmt of errorutil.go: "%5d: %s  <<<<"
fn errorLine(n: usize, line: &str) -> String {
    format!("{:>5}: {}  <<<<", n, line)
}

/// FormatJSONSyntaxError - the highlighted line of the input around the JSON syntax error at `offset`.
pub fn FormatJSONSyntaxError(data: &[u8], offset: i64) -> String {
    // termWidth defaults to 25 when the terminal width cannot be determined
    let termWidth: i64 = terminalWidth().unwrap_or(25);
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
    let mut off = 0usize;
    for (i, line) in b.split(|c| *c == b'\n').enumerate() {
        if i + 1 == e.line() {
            return (off + e.column().min(line.len() + 1)) as i64;
        }
        off += line.len() + 1;
    }
    b.len() as i64
}

// goTypeOf - the Go type name behind a serde "expected ..." text (best effort: int / string / bool / float64)
fn goTypeOf(expected: &str) -> String {
    match expected.split_whitespace().last().unwrap_or("") {
        "i8" | "i16" | "i32" | "i64" | "isize" | "u8" | "u16" | "u32" | "u64" | "usize" => "int".to_string(),
        "f32" | "f64" => "float64".to_string(),
        "boolean" | "bool" => "bool".to_string(),
        "string" | "str" => "string".to_string(),
        other => other.to_string(),
    }
}

/// goJSONError - jsonEncoding.Unmarshal's error texts for a serde_json failure on `b`.
fn goJSONError(b: &[u8], e: serde_json::Error) -> Error {
    if e.is_syntax() || e.is_eof() {
        return anyhow!("unable to parse JSON schema due to a syntax error at '{}'", FormatJSONSyntaxError(b, jsonOffset(b, &e)));
    }
    let msg = e.to_string();
    if let Some(rest) = msg.strip_prefix("invalid type: ") {
        let (got, want) = rest.split_once(", expected ").unwrap_or((rest, ""));
        let want = want.split(" at line").next().unwrap_or("");
        return anyhow!("unable to parse JSON, type '{}' cannot be converted into the Go '{}' type", goKindOf(got, want), goTypeOf(want));
    }
    anyhow!("{}", msg)
}

// goKindOf - the Value of a Go UnmarshalTypeError for what serde calls the offending JSON value
fn goKindOf(got: &str, want: &str) -> String {
    match got.split_whitespace().next().unwrap_or("") {
        "boolean" => "bool".to_string(),
        "sequence" => "array".to_string(),
        "map" => "object".to_string(),
        "floating" if goTypeOf(want) == "int" => format!("number {}", got.split('`').nth(1).unwrap_or("")),
        "integer" | "floating" => "number".to_string(),
        other => other.to_string(),
    }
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
fn unmarshalFor<T: DeserializeOwned>(filename: &str, b: &[u8]) -> Result<Option<T>> {
    if isYAML(filename) {
        return Ok(Some(serde_yaml::from_slice(b)?));
    }
    let v: serde_json::Value = serde_json::from_slice(b).map_err(|e| goJSONError(b, e))?;
    if v.is_null() {
        return Ok(None);
    }
    serde_json::from_value(dropNulls(v)).map(Some).map_err(|e| goJSONError(b, e))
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
        if let Some(v) = unmarshalFor::<serde_json::Value>(filename, &b)? {
            self.data = v;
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
    let mut f = createPrivate(&tmp)?;
    if let Err(e) = f.write_all(data) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.into());
    }
    drop(f);
    if let Err(e) = std::fs::rename(&tmp, filename) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(())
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

fn saveFileConfig(filename: &str, data: &[u8]) -> Result<()> {
    #[cfg(windows)]
    {
        // Windows readers expect CRLF.
        let s = String::from_utf8_lossy(data).replace('\n', "\r\n");
        return writeFile(filename, s.as_bytes());
    }
    #[cfg(not(windows))]
    writeFile(filename, data)
}

// goOpenError - os.ReadFile's error: "open <path>: <strerror in lower case>" (the io::ErrorKind is kept for IsNotExist)
fn goOpenError(filename: &str, e: std::io::Error) -> Error {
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
    let mut b = std::fs::read(filename).map_err(|e| goOpenError(filename, e))?;
    #[cfg(windows)]
    {
        // Remove carriage returns on Windows.
        b = String::from_utf8_lossy(&b).replace("\r\n", "\n").into_bytes();
    }
    Ok(b)
}

// etcdError - the texts of encoding.go for a failed etcd call; `Endpoints()` prints like a Go []string
fn etcdError(clnt: &Arc<etcd::Client>, err: Error) -> Error {
    let endpoints = format!("[{}]", clnt.Endpoints().join(" "));
    if err.to_string() == "context deadline exceeded" {
        return anyhow!("etcd setup is unreachable, please check your endpoints {}", endpoints);
    }
    anyhow!("unexpected error {} returned by etcd setup, please check your endpoints {}", err, endpoints)
}

fn saveFileConfigEtcd(filename: &str, clnt: &Arc<etcd::Client>, data: &[u8]) -> Result<()> {
    let data = if cfg!(windows) { String::from_utf8_lossy(data).replace('\n', "\r\n").into_bytes() } else { data.to_vec() };
    let s = std::str::from_utf8(&data)?;
    block_on(clnt.PutKey(&(), filename, s)).map_err(|e| etcdError(clnt, e))?;
    Ok(())
}

fn loadFileConfigEtcd(filename: &str, clnt: &Arc<etcd::Client>) -> Result<Vec<u8>> {
    let resp = block_on(clnt.GetKey(&(), filename)).map_err(|e| etcdError(clnt, e))?;
    if resp.Count == 0 {
        return Err(std::io::Error::new(std::io::ErrorKind::NotFound, "file does not exist").into());
    }
    for kv in &resp.Kvs {
        if kv.Key == filename.as_bytes() {
            let v = kv.Value.clone();
            return Ok(if cfg!(windows) { String::from_utf8_lossy(&v).replace("\r\n", "\n").into_bytes() } else { v });
        }
    }
    Err(std::io::Error::new(std::io::ErrorKind::NotFound, "file does not exist").into())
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
    let qc = LoadConfig(filename, clnt, &mut v)?;
    Ok(qc.Version())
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
    if let Some(v) = unmarshalFor::<T>(filename, &b)? {
        *data = v;
    }
    New_with(&*data, c)
}

/// SaveConfig - saves `data` as json to filename (or etcd).
pub fn SaveConfig<C: EtcdClientRef + ?Sized, T: Serialize + ?Sized>(data: &T, filename: &str, clnt: &C) -> Result<()> {
    let cfg = New_with(data, clnt.client())?;
    cfg.Save(filename)
}
