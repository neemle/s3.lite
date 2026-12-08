//! pkg shim `quick` -- pkg/quick (v3.16.1: quick.go, encoding.go, errorutil.go)
//! Versioned JSON config file helper: load a config struct from a local file or from etcd. The server only reads
//! the legacy config files this way (the migration to the current format), so nothing here writes a file.
//!
//! Loading goes through `reflect_decode` (encoding/json's rules: case insensitive field names, a JSON array is not a struct, the
//! Go type named in a type error is derived from what the serde visitor asks for: `int`, `main.Inner`, `[]string`,
//! `map[string]string`). Differences from Go that remain (the Rust side has serde values instead of reflection): all Rust
//! integer widths of 64 bits print as the Go `int`.
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::Serialize;
use std::sync::Arc;
use serde::de::DeserializeOwned;

mod reflect_decode;
#[cfg(test)]
mod tests;

// ------------------------------------------------------------------------------------------------
// etcd client abstraction: Go passes `*clientv3.Client` (nil == use local files).
// ------------------------------------------------------------------------------------------------

/// The key value store a config file lives in instead of the local disk: etcd, implemented by `s3lite-etcd` (this crate
/// ranks below it).
#[async_trait::async_trait]
pub trait ConfigStore: Send + Sync {
    /// The value of a key, `None` when it does not exist.
    async fn get(&self, key: &str) -> Result<Option<Vec<u8>>>;
    /// The endpoints of the store, for the error texts.
    fn endpoints(&self) -> Vec<String>;
}

/// goStructName - the short Go-style name of a type (`pkg::Config` -> `Config`).
fn wire_struct_name<T: ?Sized>() -> String {
    let path = std::any::type_name::<T>();
    path.rsplit("::").next().unwrap_or(path).trim_end_matches('>').to_string()
}

/// CheckData - checks the value is a struct-like object having a "version" member holding a string; `name` is the
/// struct's name in the error texts.
fn check_version(data: &serde_json::Value, name: &str) -> Result<()> {
    let object = data.as_object().ok_or_else(|| anyhow!("interface must be struct type"))?;
    match object.get("version") {
        None => Err(anyhow!("struct \u{2018}{}\u{2019} must have field \u{2018}Version\u{2019}", name)),
        Some(version) if !version.is_string() => {
            Err(anyhow!("\u{2018}Version\u{2019} field in struct \u{2018}{}\u{2019} must be a string type", name))
        }
        Some(_) => Ok(()),
    }
}

// ------------------------------------------------------------------------------------------------
// JSON syntax errors (errorutil.go)
// ------------------------------------------------------------------------------------------------

// terminalWidth - pb.GetTerminalWidth: the columns of the terminal on stdout (None when it is not a terminal)
fn terminal_width() -> Option<i64> {
    let mut size = libc::winsize { ws_row: 0, ws_col: 0, ws_xpixel: 0, ws_ypixel: 0 };
    // SAFETY: size is a valid out pointer for TIOCGWINSZ.
    let rc = unsafe { libc::ioctl(1, libc::TIOCGWINSZ, &mut size) };
    terminal_columns(rc, size.ws_col)
}

fn terminal_columns(status: libc::c_int, columns: u16) -> Option<i64> {
    (status == 0 && columns > 0).then_some(i64::from(columns))
}

// errorFmt of errorutil.go: "%5d: %s  <<<<"
fn error_line(number: usize, line: &str) -> String {
    format!("{:>5}: {}  <<<<", number, line)
}

/// FormatJSONSyntaxError - the highlighted line of the input around the JSON syntax error at `offset`, cut to the width
/// of the terminal (25 columns when stdout is not a terminal).
fn format_json_syntax_error(data: &[u8], offset: i64) -> String {
    format_json_syntax_error_width(data, offset, terminal_width())
}

/// FormatJSONSyntaxErrorWidth - FormatJSONSyntaxError for a terminal of `term_width` columns (25 when unknown).
fn format_json_syntax_error_width(data: &[u8], offset: i64, term_width: Option<i64>) -> String {
    let term_width: i64 = term_width.unwrap_or(25);
    let error_shift = error_line(1, "").len() as i64;
    let (read_line, err_line) = read_error_line(data, offset);
    let line_len = read_line.len() as i64;
    let mut index = line_len - term_width + error_shift;
    if index < 0 || index >= line_len {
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
/// only with syntax errors (type errors come later, from reflect_decode).
fn wire_json_error(bytes: &[u8], error: serde_json::Error) -> Error {
    anyhow!("unable to parse JSON schema due to a syntax error at '{}'", format_json_syntax_error(bytes, json_offset(bytes, &error)))
}

/// unmarshal - json.Unmarshal into a `T`. `None` is a document that is the JSON `null`, which Go decodes as a no-op.
fn unmarshal<T: DeserializeOwned>(bytes: &[u8]) -> Result<Option<T>> {
    let parsed: serde_json::Value = serde_json::from_slice(bytes).map_err(|error| wire_json_error(bytes, error))?;
    if parsed.is_null() {
        return Ok(None);
    }
    // encoding/json fills the value: case insensitive field names, Go's type errors
    reflect_decode::decode(parsed, &reflect_decode::Names::for_type::<T>()).map(Some).map_err(|error| anyhow!("{}", error))
}

// ------------------------------------------------------------------------------------------------
// File / etcd IO
// ------------------------------------------------------------------------------------------------

/// The text of an `os` error the way Go prints it: lower case, without the `(os error N)` suffix.
fn wire_error_text(error: &std::io::Error) -> String {
    match error.kind() {
        std::io::ErrorKind::NotFound => "no such file or directory".to_string(),
        std::io::ErrorKind::PermissionDenied => "permission denied".to_string(),
        _ => {
            let text = error.to_string();
            let text = text.split(" (os error").next().unwrap_or(&text);
            let first_len = text.chars().next().map_or(0, char::len_utf8);
            let (first, rest) = text.split_at(first_len);
            first.to_lowercase() + rest
        }
    }
}

/// GoOpenError - os.ReadFile's error: "open <path>: <strerror in lower case>" (the io::ErrorKind is kept for IsNotExist).
fn wire_open_error(filename: &str, error: std::io::Error) -> Error {
    std::io::Error::new(error.kind(), format!("open {}: {}", filename, wire_error_text(&error))).into()
}

fn load_file_config(filename: &str) -> Result<Vec<u8>> {
    Ok(std::fs::read(filename).map_err(|error| wire_open_error(filename, error))?)
}

/// EtcdErrorFor - the error Load reports for a failed etcd call; `endpoints` print like a Go []string. A deadline
/// error means no endpoint answered.
fn etcd_error_for(endpoints: &[String], err: &Error) -> Error {
    let endpoints = format!("[{}]", endpoints.join(" "));
    if err.to_string() == "context deadline exceeded" {
        return anyhow!("etcd setup is unreachable, please check your endpoints {}", endpoints);
    }
    anyhow!("unexpected error {} returned by etcd setup, please check your endpoints {}", err, endpoints)
}

fn load_file_config_etcd<S: ConfigStore + ?Sized>(filename: &str, store: &S) -> Result<Vec<u8>> {
    s3lite_rt::block_on(store.get(filename))
        .map_err(|error| etcd_error_for(&store.endpoints(), &error))?
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "file does not exist").into())
}

// ------------------------------------------------------------------------------------------------
// Package level API
// ------------------------------------------------------------------------------------------------

/// LoadConfig - loads the json config from filename (or from the store, when there is one) into `data`. The loaded
/// value must be a struct with a string "version" member.
pub fn load_config<S: ConfigStore + ?Sized, T: Serialize + DeserializeOwned>(
    filename: &str,
    store: &Option<Arc<S>>,
    data: &mut T,
) -> Result<()> {
    let contents = match store {
        Some(store) => load_file_config_etcd(filename, store.as_ref())?,
        None => load_file_config(filename)?,
    };
    if let Some(value) = unmarshal::<T>(&contents)? {
        *data = value;
    }
    // the structures of the configuration files have string keys only: they always become a JSON value
    check_version(&serde_json::to_value(&*data).unwrap_or_default(), &wire_struct_name::<T>())
}
