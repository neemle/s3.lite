//! The JSON of the gates: the data files they read and the baselines they write.

use serde_json::Value;
use std::path::Path;

use crate::files;

/// The document of `path`, `None` when there is no such file.
pub fn load(path: &Path) -> Result<Option<Value>, String> {
    if !path.exists() {
        return Ok(None);
    }
    serde_json::from_slice(&files::read(path)?).map(Some).map_err(|error| format!("{}: {error}", path.display()))
}

/// One space of indentation and a final line break, the form the baselines are committed in.
pub fn pretty(value: &Value) -> String {
    let two = serde_json::to_string_pretty(value).expect("a value serializes");
    let mut out = String::new();
    // a string of JSON has no raw line break, so leading spaces are always indentation
    for line in two.lines() {
        let text = line.trim_start_matches(' ');
        out.extend(std::iter::repeat_n(' ', (line.len() - text.len()) / 2));
        out.push_str(text);
        out.push('\n');
    }
    out
}
