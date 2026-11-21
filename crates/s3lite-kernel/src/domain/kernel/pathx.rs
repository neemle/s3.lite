//! Lexical path helpers with fixed semantics: `/` is the only separator and there are no volume names.
//!
//! Object names, bucket-relative keys and on-disk layout paths are cleaned and joined purely textually (no file
//! system access, no symlink resolution): `clean("a/../b") == "b"`, `dir("x/") == "x"`, `base("") == "."`. The
//! `std::path` operations differ in exactly these corner cases (`Path::parent` of `"x/"`, `file_name` of `".."`,
//! `join` of an absolute right-hand side), so everything that ends up in an object name or a disk path goes through
//! this module.

use std::io;

/// Why `rel` could not express the target relative to the base.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelError {
    /// The base path as given.
    pub base: String,
    /// The target path as given.
    pub target: String,
}

impl std::fmt::Display for RelError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "can't make {} relative to {}", self.target, self.base)
    }
}

impl std::error::Error for RelError {}

/// Resolves `.`, `..` and empty elements of a path.
fn clean_elements(path: &str, rooted: bool) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." if out.last().is_some_and(|last| *last != "..") => {
                out.pop();
            }
            ".." if rooted => {}
            segment => out.push(segment),
        }
    }
    out
}

/// Shortest equivalent of the slash separated `path` by purely lexical processing (`""` becomes `"."`).
pub fn clean(path: &str) -> String {
    if path.is_empty() {
        return ".".to_string();
    }
    let rooted = path.starts_with('/');
    let joined = clean_elements(path, rooted).join("/");
    match (rooted, joined.is_empty()) {
        (true, _) => format!("/{joined}"),
        (false, true) => ".".to_string(),
        (false, false) => joined,
    }
}

/// Joins the non-empty elements with `/` and cleans the result; `""` when every element is empty.
pub fn join<S: AsRef<str>>(elems: &[S]) -> String {
    let parts: Vec<&str> = elems.iter().map(AsRef::as_ref).filter(|part| !part.is_empty()).collect();
    if parts.is_empty() {
        return String::new();
    }
    clean(&parts.join("/"))
}

/// Splits right behind the final `/` into (directory with trailing slash, file name).
pub fn split(path: &str) -> (&str, &str) {
    path.split_at(path.rfind('/').map_or(0, |i| i + 1))
}

/// All but the last element of `path`, cleaned (`dir("a/b/") == "a/b"`, `dir("abc") == "."`).
pub fn dir(path: &str) -> String {
    clean(split(path).0)
}

/// The last element of `path` without trailing slashes (`base("") == "."`, `base("///") == "/"`).
pub fn base(path: &str) -> String {
    if path.is_empty() {
        return ".".to_string();
    }
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        return "/".to_string();
    }
    trimmed.rsplit('/').next().unwrap_or(trimmed).to_string()
}

/// The suffix of the last element beginning at its final dot, empty when there is none.
pub fn ext(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.rfind('.').map_or("", |i| &name[i..])
}

/// Whether the slash separated `path` starts at the root.
pub fn is_abs(path: &str) -> bool {
    path.starts_with('/')
}

/// The elements of an already cleaned path.
fn rel_elements(cleaned: &str) -> Vec<&str> {
    cleaned.split('/').filter(|part| !part.is_empty() && *part != ".").collect()
}

/// A relative path that leads from `base` to `target` lexically (`..` steps up, never touches the file system).
pub fn rel(base: &str, target: &str) -> Result<String, RelError> {
    let fail = || RelError { base: base.to_string(), target: target.to_string() };
    let (base_clean, target_clean) = (clean(base), clean(target));
    if base_clean == target_clean {
        return Ok(".".to_string());
    }
    if is_abs(&base_clean) != is_abs(&target_clean) {
        return Err(fail());
    }
    let (base_elems, target_elems) = (rel_elements(&base_clean), rel_elements(&target_clean));
    let common = base_elems.iter().zip(&target_elems).take_while(|(left, right)| left == right).count();
    if base_elems[common..].contains(&"..") {
        return Err(fail());
    }
    let ups = std::iter::repeat_n("..", base_elems.len() - common);
    let steps: Vec<&str> = ups.chain(target_elems[common..].iter().copied()).collect();
    Ok(steps.join("/"))
}

/// The cleaned absolute form of `path`: relative paths are resolved against the working directory, `..` elements
/// are folded lexically (the file system is not consulted, so symlinks are not followed).
pub fn abs(path: &str) -> io::Result<String> {
    abs_in(path, &mut std::env::current_dir)
}

/// [`abs`] with the working directory passed in (it is only asked for when `path` is relative).
pub fn abs_in(path: &str, working_directory: &mut dyn FnMut() -> io::Result<std::path::PathBuf>) -> io::Result<String> {
    if is_abs(path) {
        return Ok(clean(path));
    }
    let working_directory = working_directory()?;
    Ok(clean(&working_directory.join(path).to_string_lossy()))
}
