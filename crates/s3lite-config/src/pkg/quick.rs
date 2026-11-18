//! pkg shim `quick` -- pkg/quick (v3.16.1: quick.go, encoding.go, errorutil.go)
//! Versioned JSON config file helper: load/save a config struct from a local file or from etcd.
//! Go's `Config` interface is modelled as a concrete struct (it must be `Default` + embeddable).
//!
//! Loading goes through `godecode` (encoding/json's rules: case insensitive field names, a JSON array is not a struct, the
//! Go type named in a type error is derived from what the serde visitor asks for: `int`, `main.Inner`, `[]string`,
//! `map[string]string`). Differences from Go that remain (the Rust side has serde values instead of reflection): all Rust
//! integer widths of 64 bits print as the Go `int`, map keys inside the saved JSON follow the serde field order instead
//! of Go's sorted keys, and YAML files use serde_yaml_ng (the texts of yaml.v3 are not reproduced).
#![warn(unused_must_use)]
use crate::prelude::*;
use std::sync::LazyLock;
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
        self.clone().map(|store| store as Arc<dyn ConfigStore>)
    }
}
impl<S: ConfigStore + 'static> EtcdClientRef for Arc<S> {
    fn client(&self) -> Option<Arc<dyn ConfigStore>> {
        Some(self.clone() as Arc<dyn ConfigStore>)
    }
}
impl<S: ConfigStore + 'static> EtcdClientRef for PLRwLock<Option<Arc<S>>> {
    fn client(&self) -> Option<Arc<dyn ConfigStore>> {
        self.read().clone().map(|store| store as Arc<dyn ConfigStore>)
    }
}
impl<T: EtcdClientRef, F> EtcdClientRef for LazyLock<T, F>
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
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn value(&self) -> &serde_json::Value {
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
fn go_struct_name<T: ?Sized>() -> String {
    std::any::type_name::<T>().rsplit("::").next().unwrap_or("").trim_end_matches('>').to_string()
}

/// CheckData - checks the input is a struct-like value having a "version" member holding a string.
pub fn check_data(data: &serde_json::Value) -> Result<()> {
    check_data_named(data, "")
}

fn check_data_named(data: &serde_json::Value, name: &str) -> Result<()> {
    let object = data.as_object().ok_or_else(|| anyhow!("interface must be struct type"))?;
    match object.get("version") {
        None => Err(anyhow!("struct \u{2018}{}\u{2019} must have field \u{2018}Version\u{2019}", name)),
        Some(version) if !version.is_string() => {
            Err(anyhow!("\u{2018}Version\u{2019} field in struct \u{2018}{}\u{2019} must be a string type", name))
        }
        Some(_) => Ok(()),
    }
}

/// New - instantiate a new config from the given data (must serialize to a JSON object with "version").
pub fn new<T: Serialize + ?Sized>(data: &T) -> Result<Config> {
    new_with(data, None)
}

fn new_with<T: Serialize + ?Sized>(data: &T, clnt: Option<Arc<dyn ConfigStore>>) -> Result<Config> {
    let value = serde_json::to_value(data)?;
    check_data_named(&value, &go_struct_name::<T>())?;
    Ok(Config { data: value, clnt })
}

// ------------------------------------------------------------------------------------------------
// Encodings (encoding.go): JSON (tab indented, HTML escaped like encoding/json) and YAML by file extension
// ------------------------------------------------------------------------------------------------

/// goMarshalIndent - json.MarshalIndent(v, "", "\t"): tab indentation, the HTML-safe escaping of `<`, `>`, `&`, U+2028
/// and U+2029 inside strings and Go's float64 formatting (`0`, `2.5`, `1e+21`).
pub fn go_marshal_indent(value: &serde_json::Value) -> Result<Vec<u8>> {
    let mut writer = GoJsonWriter { out: String::new(), depth: 0 };
    writer.write_value(value)?;
    Ok(writer.out.into_bytes())
}

/// GoJsonWriter - the output text and the nesting depth of one `go_marshal_indent` run.
struct GoJsonWriter {
    out: String,
    depth: usize,
}

impl GoJsonWriter {
    fn write_value(&mut self, value: &serde_json::Value) -> Result<()> {
        use serde_json::Value;
        match value {
            Value::Object(object) if !object.is_empty() => self.write_items(object.iter().map(|(k, value)| (Some(k.as_str()), value)), ('{', '}')),
            Value::Array(array) if !array.is_empty() => self.write_items(array.iter().map(|value| (None, value)), ('[', ']')),
            Value::Object(_) => Ok(self.out.push_str("{}")),
            Value::Array(_) => Ok(self.out.push_str("[]")),
            Value::String(text) => Ok(self.out.push_str(&go_escape(&serde_json::to_string(text)?))),
            Value::Number(n) => Ok(self.out.push_str(&go_number(n))),
            other => Ok(self.out.push_str(&other.to_string())),
        }
    }

    fn write_items<'a>(&mut self, items: impl Iterator<Item = (Option<&'a str>, &'a serde_json::Value)>, brackets: (char, char)) -> Result<()> {
        self.out.push(brackets.0);
        self.depth += 1;
        for (i, (key, value)) in items.enumerate() {
            self.out.push_str(if i == 0 { "\n" } else { ",\n" });
            self.out.push_str(&"\t".repeat(self.depth));
            if let Some(k) = key {
                self.out.push_str(&go_escape(&serde_json::to_string(k)?));
                self.out.push_str(": ");
            }
            self.write_value(value)?;
        }
        self.depth -= 1;
        self.out.push('\n');
        self.out.push_str(&"\t".repeat(self.depth));
        self.out.push(brackets.1);
        Ok(())
    }
}

// goEscape - the HTML-safe escapes encoding/json applies inside strings (they only occur inside strings)
fn go_escape(text: &str) -> String {
    text.replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

// goNumber - encoding/json's float64 encoder: 'f' format, 'e' below 1e-6 or from 1e21 (exponent cleaned to e-7 / e+21)
fn go_number(n: &serde_json::Number) -> String {
    let f = match n.as_f64() {
        Some(f) if n.is_f64() => f,
        _ => return n.to_string(),
    };
    let abs = f.abs();
    if abs == 0.0 || (1e-6..1e21).contains(&abs) {
        return format!("{}", f);
    }
    let exponent_form = format!("{:e}", f);
    match exponent_form.split_once('e') {
        Some((mantissa, x)) if !x.starts_with('-') => format!("{}e+{:0>2}", mantissa, x),
        _ => exponent_form,
    }
}

// isYAML - ext2EncFormat: yml / yaml (any case) select the YAML encoder, everything else JSON
fn is_yaml(filename: &str) -> bool {
    let base = filename.rsplit(['/', std::path::MAIN_SEPARATOR]).next().unwrap_or("");
    let ext = base.rfind('.').map_or_else(String::new, |i| base[i..].to_lowercase());
    matches!(ext.trim_start_matches('.'), "yml" | "yaml")
}

fn marshal_for(filename: &str, value: &serde_json::Value) -> Result<Vec<u8>> {
    if is_yaml(filename) {
        return Ok(serde_yaml_ng::to_string(value)?.into_bytes());
    }
    go_marshal_indent(value)
}

// terminalWidth - pb.GetTerminalWidth: the columns of the terminal on stdout (None when it is not a terminal)
fn terminal_width() -> Option<i64> {
    let mut ws = libc::winsize { ws_row: 0, ws_col: 0, ws_xpixel: 0, ws_ypixel: 0 };
    // SAFETY: ws is a valid out pointer for TIOCGWINSZ.
    let rc = unsafe { libc::ioctl(1, libc::TIOCGWINSZ, &mut ws) };
    (rc == 0 && ws.ws_col > 0).then_some(ws.ws_col as i64)
}

// errorFmt of errorutil.go: "%5d: %s  <<<<"
fn error_line(n: usize, line: &str) -> String {
    format!("{:>5}: {}  <<<<", n, line)
}

/// FormatJSONSyntaxError - the highlighted line of the input around the JSON syntax error at `offset`.
pub fn format_json_syntax_error(data: &[u8], offset: i64) -> String {
    format_json_syntax_error_width(data, offset, terminal_width())
}

/// FormatJSONSyntaxErrorWidth - FormatJSONSyntaxError for a terminal of `termWidth` columns (25 when unknown).
pub fn format_json_syntax_error_width(data: &[u8], offset: i64, term_width: Option<i64>) -> String {
    let term_width: i64 = term_width.unwrap_or(25);
    let error_shift = error_line(1, "").len() as i64;
    let (read_line, err_line) = read_error_line(data, offset);
    let line_len = read_line.len() as i64;
    let mut index = line_len - term_width + error_shift;
    if index < 0 || index > line_len - 1 {
        index = 0;
    }
    error_line(err_line, &String::from_utf8_lossy(&read_line[index as usize..]))
}

// readErrorLine - the bytes of the line holding the byte at `offset` (tabs as spaces, cut at a carriage return) and its number
fn read_error_line(data: &[u8], offset: i64) -> (Vec<u8>, usize) {
    let mut read_line: Vec<u8> = Vec::new();
    let mut err_line = 1usize;
    for (i, &byte) in data.iter().enumerate() {
        if i as i64 + 1 > offset || byte == b'\r' {
            break;
        }
        match byte {
            b'\n' => {
                read_line.clear();
                err_line += 1;
            }
            // Go writes the space and then falls through to write the tab byte itself
            b'\t' => read_line.extend_from_slice(b" \t"),
            _ => read_line.push(byte),
        }
    }
    (read_line, err_line)
}

// jsonOffset - the byte offset encoding/json reports for a syntax error: bytes read up to and including the offending one
fn json_offset(bytes: &[u8], error: &serde_json::Error) -> i64 {
    if error.is_eof() {
        return bytes.len() as i64;
    }
    let lines: Vec<&[u8]> = bytes.split(|byte| *byte == b'\n').collect();
    let before: usize = lines.iter().take(error.line().saturating_sub(1)).map(|line| line.len() + 1).sum();
    let width = lines.get(error.line().saturating_sub(1)).map_or(0, |line| line.len());
    (before + error.column().min(width + 1)) as i64
}

/// goJSONError - jsonEncoding.Unmarshal's error text for a serde_json failure on `b`. Parsing into a `Value` fails
/// only with syntax errors (type errors come later, from godecode).
fn go_json_error(bytes: &[u8], error: serde_json::Error) -> Error {
    anyhow!("unable to parse JSON schema due to a syntax error at '{}'", format_json_syntax_error(bytes, json_offset(bytes, &error)))
}

// dropNulls - json.Unmarshal treats a null as "leave the field alone": remove the object members that are null
fn drop_nulls(value: serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::Object(object) => {
            serde_json::Value::Object(object.into_iter().filter(|(_, value)| !value.is_null()).map(|(k, value)| (k, drop_nulls(value))).collect())
        }
        serde_json::Value::Array(array) => serde_json::Value::Array(array.into_iter().map(drop_nulls).collect()),
        other => other,
    }
}

/// unmarshalFor - toUnmarshaller(ext): YAML for yml / yaml files, JSON otherwise. `None` is a document that is the
/// JSON `null`, which Go decodes as a no-op.
fn unmarshal_for<T: DeserializeOwned>(filename: &str, bytes: &[u8], top: Option<&str>) -> Result<Option<T>> {
    if is_yaml(filename) {
        return Ok(Some(serde_yaml_ng::from_slice(bytes)?));
    }
    let parsed: serde_json::Value = serde_json::from_slice(bytes).map_err(|error| go_json_error(bytes, error))?;
    if parsed.is_null() {
        return Ok(None);
    }
    // encoding/json fills the value: case insensitive field names, Go's type errors
    godecode::decode(parsed, &godecode::Names::for_type::<T>(top)).map(Some).map_err(|error| anyhow!("{}", error))
}

impl Config {
    /// String - JSON representation (tab indented) of the config data.
    pub fn string(&self) -> String {
        go_marshal_indent(&self.data).map(|bytes| String::from_utf8_lossy(&bytes).to_string()).unwrap_or_default()
    }

    /// Version - returns the current config version.
    pub fn version(&self) -> String {
        self.data
            .get("version")
            .and_then(|value| value.as_str())
            .unwrap_or("")
            .to_string()
    }

    /// Data - returns the underlying data.
    pub fn data(&self) -> &serde_json::Value {
        &self.data
    }

    /// Save - writes the config to the given file (or etcd key). An existing file is first copied to `<file>.old`.
    pub fn save(&self, filename: &str) -> Result<()> {
        if let Some(client) = &self.clnt {
            return save_file_config_etcd(filename, client, &marshal_for(filename, &self.data)?);
        }
        // Backup if given file exists (a missing file is ignored)
        match std::fs::read(filename) {
            Ok(old) => write_file(&format!("{}.old", filename), &old)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        save_file_config(filename, &marshal_for(filename, &self.data)?)
    }

    /// Load - reads the config from the given file (or etcd key) replacing the held data.
    pub fn load(&mut self, filename: &str) -> Result<()> {
        let contents = match &self.clnt {
            Some(client) => load_file_config_etcd(filename, client)?,
            None => load_file_config(filename)?,
        };
        if let Some(value) = unmarshal_for::<serde_json::Value>(filename, &contents, None)? {
            // a generic value stands for the struct Go decodes into: a null leaves the field alone
            self.data = drop_nulls(value);
        }
        Ok(())
    }

    /// Diff - the fields of `self` whose name is not a field of `c` (quick.config.Diff compares names).
    pub fn diff(&self, other: &Config) -> Result<Vec<Field>> {
        let ours = self.data.as_object().ok_or_else(|| anyhow!("interface must be struct type"))?;
        let theirs = other.data.as_object().ok_or_else(|| anyhow!("interface must be struct type"))?;
        Ok(ours.iter().filter(|(k, _)| !theirs.contains_key(*k)).map(|(k, value)| Field { name: k.clone(), value: value.clone() }).collect())
    }

    /// DeepDiff - the fields of `self` whose value does not appear as the value of any field of `c`
    /// (quick.config.DeepDiff matches values with reflect.DeepEqual).
    pub fn deep_diff(&self, other: &Config) -> Result<Vec<Field>> {
        let ours = self.data.as_object().ok_or_else(|| anyhow!("interface must be struct type"))?;
        let theirs = other.data.as_object().ok_or_else(|| anyhow!("interface must be struct type"))?;
        Ok(ours.iter().filter(|(_, value)| !theirs.values().any(|w| w == *value)).map(|(k, value)| Field { name: k.clone(), value: value.clone() }).collect())
    }
}

// ------------------------------------------------------------------------------------------------
// File / etcd IO
// ------------------------------------------------------------------------------------------------

// writeFile - safe.CreateFile + Write + Close: parent directories 0700, a 0600 temporary file renamed into place.
fn write_file(filename: &str, data: &[u8]) -> Result<()> {
    if let Some(directory) = Path::new(filename).parent()
        && !directory.as_os_str().is_empty() {
            mkdir_all0700(directory)?;
        }
    let base = Path::new(filename).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
    let temporary = Path::new(filename).with_file_name(format!("$tmpfile.{}.{}", base, uuid::Uuid::new_v4().simple()));
    let done = create_private(&temporary).and_then(|mut f| f.write_all(data)).and_then(|_| std::fs::rename(&temporary, filename));
    if done.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    Ok(done?)
}

fn mkdir_all0700(directory: &Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(directory)
}

fn create_private(path: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

fn save_file_config(filename: &str, data: &[u8]) -> Result<()> {
    write_file(filename, data)
}

/// GoOpenError - os.ReadFile's error: "open <path>: <strerror in lower case>" (the io::ErrorKind is kept for IsNotExist).
pub fn go_open_error(filename: &str, error: std::io::Error) -> Error {
    let message = match error.kind() {
        std::io::ErrorKind::NotFound => "no such file or directory".to_string(),
        std::io::ErrorKind::PermissionDenied => "permission denied".to_string(),
        _ => {
            let text = error.to_string();
            let text = text.split(" (os error").next().unwrap_or("").to_string();
            let mut chars = text.chars();
            chars.next().map(|f| f.to_lowercase().collect::<String>() + chars.as_str()).unwrap_or_default()
        }
    };
    std::io::Error::new(error.kind(), format!("open {}: {}", filename, message)).into()
}

fn load_file_config(filename: &str) -> Result<Vec<u8>> {
    Ok(std::fs::read(filename).map_err(|error| go_open_error(filename, error))?)
}

// etcdError - the texts of encoding.go for a failed etcd call
fn etcd_error(clnt: &Arc<dyn ConfigStore>, err: Error) -> Error {
    etcd_error_for(&clnt.endpoints(), err)
}

/// EtcdErrorFor - the error Load/Save report for a failed etcd call; `endpoints` print like a Go []string. A deadline
/// error means no endpoint answered.
pub fn etcd_error_for(endpoints: &[String], err: Error) -> Error {
    let endpoints = format!("[{}]", endpoints.join(" "));
    if err.to_string() == "context deadline exceeded" {
        return anyhow!("etcd setup is unreachable, please check your endpoints {}", endpoints);
    }
    anyhow!("unexpected error {} returned by etcd setup, please check your endpoints {}", err, endpoints)
}

fn save_file_config_etcd(filename: &str, clnt: &Arc<dyn ConfigStore>, data: &[u8]) -> Result<()> {
    std::str::from_utf8(data)?;
    block_on(clnt.put(filename, data)).map_err(|error| etcd_error(clnt, error))?;
    Ok(())
}

fn load_file_config_etcd(filename: &str, clnt: &Arc<dyn ConfigStore>) -> Result<Vec<u8>> {
    block_on(clnt.get(filename))
        .map_err(|error| etcd_error(clnt, error))?
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "file does not exist").into())
}

// ------------------------------------------------------------------------------------------------
// Package level API
// ------------------------------------------------------------------------------------------------

/// GetVersion - extracts the "version" of the config stored in filename (file or etcd).
pub fn get_version<C: EtcdClientRef + ?Sized>(filename: &str, clnt: &C) -> Result<String> {
    #[derive(Serialize, Deserialize, Default)]
    struct V {
        #[serde(default, rename = "version", alias = "Version")]
        version: String,
    }
    let mut value = V::default();
    // the Go value is an anonymous struct, which is how its type shows in a type error
    let qc = load_config_as(filename, clnt, &mut value, Some("struct { Version string }"))?;
    Ok(qc.version())
}

/// LoadConfig - loads json config from filename (or etcd) into `data`, returns the Config.
pub fn load_config<C: EtcdClientRef + ?Sized, T: Serialize + DeserializeOwned>(
    filename: &str,
    clnt: &C,
    data: &mut T,
) -> Result<Config> {
    load_config_as(filename, clnt, data, None)
}

// LoadConfig; `top` names the Go type of `data` when it is not a named struct (type errors print it)
fn load_config_as<C: EtcdClientRef + ?Sized, T: Serialize + DeserializeOwned>(
    filename: &str,
    clnt: &C,
    data: &mut T,
    top: Option<&str>,
) -> Result<Config> {
    let client = clnt.client();
    let contents = match &client {
        Some(cl) => load_file_config_etcd(filename, cl)?,
        None => load_file_config(filename)?,
    };
    if let Some(value) = unmarshal_for::<T>(filename, &contents, top)? {
        *data = value;
    }
    new_with(&*data, client)
}

/// SaveConfig - saves `data` as json to filename (or etcd).
pub fn save_config<C: EtcdClientRef + ?Sized, T: Serialize + ?Sized>(data: &T, filename: &str, clnt: &C) -> Result<()> {
    let config = new_with(data, clnt.client())?;
    config.save(filename)
}
