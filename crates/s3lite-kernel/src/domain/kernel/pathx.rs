//! Lexical path helpers with fixed, platform independent semantics.
//!
//! Object names, bucket-relative keys and on-disk layout paths are cleaned and joined purely textually (no file
//! system access, no symlink resolution): `clean("a/../b") == "b"`, `dir("x/") == "x"`, `base("") == "."`. The
//! `std::path` operations differ in exactly these corner cases (`Path::parent` of `"x/"`, `file_name` of `".."`,
//! `join` of an absolute right-hand side), so everything that ends up in an object name or a disk path goes through
//! this module.
//!
//! Two flavours exist: the free functions (`clean`, `join`, `dir`, ...) work on slash separated names, and the `*_os`
//! variants follow the separator and volume rules of the host platform. Every function is a thin wrapper over a
//! `*_in(style, ..)` function so the Windows rules can be exercised on any host.

use std::io;

/// Separator and volume rules a path is interpreted with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// `/` is the only separator, there is no volume name.
    Slash,
    /// `/` and `\` separate elements; `C:` drive and `\\host\share` volume names exist.
    Windows,
}

impl Style {
    /// The style of the platform this binary was built for.
    pub const HOST: Style = if cfg!(windows) { Style::Windows } else { Style::Slash };

    /// The preferred separator of the style.
    pub const fn separator(self) -> char {
        match self {
            Style::Slash => '/',
            Style::Windows => '\\',
        }
    }

    fn is_sep(self, c: u8) -> bool {
        c == b'/' || (self == Style::Windows && c == b'\\')
    }

    fn is_sep_char(self, c: char) -> bool {
        c == '/' || (self == Style::Windows && c == '\\')
    }

    fn names_equal(self, a: &str, b: &str) -> bool {
        match self {
            Style::Slash => a == b,
            Style::Windows => a.eq_ignore_ascii_case(b),
        }
    }
}

/// Why `rel`/`rel_in` could not express the target relative to the base.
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

// ---------------------------------------------------------------------------------------------------------------
// style aware implementation
// ---------------------------------------------------------------------------------------------------------------

/// Length in bytes of the `\\host\share` prefix of `path`, 0 when it has none.
fn unc_prefix_len(style: Style, path: &str) -> usize {
    let b = path.as_bytes();
    let sep = |i: usize| style.is_sep(b[i]);
    if b.len() < 5 || !sep(0) || !sep(1) || sep(2) || b[2] == b'.' {
        return 0;
    }
    let Some(host_end) = (3..b.len() - 1).find(|&i| sep(i)) else {
        return 0;
    };
    let share = host_end + 1;
    if sep(share) || b[share] == b'.' {
        return 0;
    }
    (share..b.len()).find(|&i| sep(i)).unwrap_or(b.len())
}

/// The volume prefix of `path` (`C:` or `\\host\share`), always empty for [`Style::Slash`].
pub fn volume_name_in(style: Style, path: &str) -> &str {
    if style == Style::Slash {
        return "";
    }
    let b = path.as_bytes();
    if b.len() >= 2 && b[1] == b':' && b[0].is_ascii_alphabetic() {
        return &path[..2];
    }
    &path[..unc_prefix_len(style, path)]
}

/// Whether `path` is rooted (slash style) or has a volume and a root (Windows style).
pub fn is_abs_in(style: Style, path: &str) -> bool {
    let vol = volume_name_in(style, path);
    if style == Style::Windows && vol.is_empty() {
        return false;
    }
    path[vol.len()..].as_bytes().first().is_some_and(|&c| style.is_sep(c))
}

/// Resolves `.`, `..` and empty elements of the part of a path behind its volume.
fn clean_elements(style: Style, rest: &str, rooted: bool) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    for seg in rest.split(|c: char| style.is_sep_char(c)) {
        match seg {
            "" | "." => {}
            ".." if out.last().is_some_and(|l| *l != "..") => {
                out.pop();
            }
            ".." if rooted => {}
            s => out.push(s),
        }
    }
    out
}

/// Shortest equivalent of `path` by purely lexical processing.
pub fn clean_in(style: Style, path: &str) -> String {
    let vol = volume_name_in(style, path);
    let rest = &path[vol.len()..];
    if rest.is_empty() {
        let host_only = vol.len() > 1 && vol.as_bytes()[1] != b':';
        return if host_only { from_slash_in(style, vol) } else { format!("{vol}.") };
    }
    let rooted = style.is_sep(rest.as_bytes()[0]);
    let elems = clean_elements(style, rest, rooted);
    let mut res = String::with_capacity(path.len());
    res.push_str(vol);
    if rooted {
        res.push(style.separator());
    }
    res.push_str(&elems.join(&style.separator().to_string()));
    if res.len() == vol.len() {
        res.push('.');
    }
    res
}

/// Joins the non-empty elements with the separator and cleans the result; empty when every element is empty.
pub fn join_in<S: AsRef<str>>(style: Style, elems: &[S]) -> String {
    let parts: Vec<&str> = elems.iter().map(AsRef::as_ref).filter(|s| !s.is_empty()).collect();
    if parts.is_empty() {
        return String::new();
    }
    clean_in(style, &parts.join(&style.separator().to_string()))
}

/// Splits `path` right behind its final separator into (directory with trailing separator, file name).
pub fn split_in(style: Style, path: &str) -> (&str, &str) {
    let vol_len = volume_name_in(style, path).len();
    let b = path.as_bytes();
    let mut i = path.len();
    while i > vol_len && !style.is_sep(b[i - 1]) {
        i -= 1;
    }
    path.split_at(i)
}

/// All but the last element of `path`, cleaned.
pub fn dir_in(style: Style, path: &str) -> String {
    let vol = volume_name_in(style, path);
    let (dir, _) = split_in(style, path);
    let cleaned = clean_in(style, &dir[vol.len()..]);
    if cleaned == "." && vol.len() > 2 {
        return vol.to_string(); // a bare UNC prefix
    }
    format!("{vol}{cleaned}")
}

/// The last element of `path` after removing trailing separators; `"."` for an empty path and the separator when
/// the path consists of separators only.
pub fn base_in(style: Style, path: &str) -> String {
    if path.is_empty() {
        return ".".to_string();
    }
    let mut p = path;
    while p.as_bytes().last().is_some_and(|&c| style.is_sep(c)) {
        p = &p[..p.len() - 1];
    }
    p = &p[volume_name_in(style, p).len()..];
    let name = p.rsplit(|c| style.is_sep_char(c)).next().unwrap_or(p);
    if name.is_empty() {
        return style.separator().to_string();
    }
    name.to_string()
}

/// The suffix of the last element beginning at its final dot (`".go"` for `"a/b.go"`), empty when there is none.
pub fn ext_in(style: Style, path: &str) -> &str {
    let name = path.rsplit(|c| style.is_sep_char(c)).next().unwrap_or(path);
    name.rfind('.').map_or("", |i| &name[i..])
}

/// `path` with every separator of the style replaced by `/`.
pub fn to_slash_in(style: Style, path: &str) -> String {
    match style {
        Style::Slash => path.to_string(),
        Style::Windows => path.replace('\\', "/"),
    }
}

/// `path` with every `/` replaced by the separator of the style.
pub fn from_slash_in(style: Style, path: &str) -> String {
    match style {
        Style::Slash => path.to_string(),
        Style::Windows => path.replace('/', "\\"),
    }
}

/// Whether an already cleaned path is rooted behind its volume, and its elements.
fn rel_elements(style: Style, cleaned: &str, vol_len: usize) -> (bool, Vec<&str>) {
    let rest = &cleaned[vol_len..];
    let rooted = rest.as_bytes().first().is_some_and(|&c| style.is_sep(c));
    (rooted, rest.split(|c: char| style.is_sep_char(c)).filter(|s| !s.is_empty() && *s != ".").collect())
}

/// A relative path that leads from `base` to `target` lexically (`..` steps up, never touches the file system).
pub fn rel_in(style: Style, base: &str, target: &str) -> Result<String, RelError> {
    let fail = || RelError { base: base.to_string(), target: target.to_string() };
    let (base_vol, target_vol) = (volume_name_in(style, base), volume_name_in(style, target));
    let (base_clean, target_clean) = (clean_in(style, base), clean_in(style, target));
    if style.names_equal(&base_clean, &target_clean) {
        return Ok(".".to_string());
    }
    let (base_rooted, base_elems) = rel_elements(style, &base_clean, base_vol.len());
    let (target_rooted, target_elems) = rel_elements(style, &target_clean, target_vol.len());
    if base_rooted != target_rooted || !style.names_equal(base_vol, target_vol) {
        return Err(fail());
    }
    let common = base_elems.iter().zip(&target_elems).take_while(|(a, b)| style.names_equal(a, b)).count();
    if base_elems[common..].contains(&"..") {
        return Err(fail());
    }
    let ups = std::iter::repeat("..").take(base_elems.len() - common);
    let steps: Vec<&str> = ups.chain(target_elems[common..].iter().copied()).collect();
    if steps.is_empty() {
        return Ok(".".to_string());
    }
    Ok(steps.join(&style.separator().to_string()))
}

// ---------------------------------------------------------------------------------------------------------------
// slash separated names (object names, URL paths)
// ---------------------------------------------------------------------------------------------------------------

/// Shortest equivalent of the slash separated `path` by purely lexical processing (`""` becomes `"."`).
pub fn clean(path: &str) -> String {
    clean_in(Style::Slash, path)
}

/// Joins the non-empty elements with `/` and cleans the result; `""` when every element is empty.
pub fn join<S: AsRef<str>>(elems: &[S]) -> String {
    join_in(Style::Slash, elems)
}

/// Splits right behind the final `/` into (directory with trailing slash, file name).
pub fn split(path: &str) -> (&str, &str) {
    split_in(Style::Slash, path)
}

/// All but the last element of `path`, cleaned (`dir("a/b/") == "a/b"`, `dir("abc") == "."`).
pub fn dir(path: &str) -> String {
    dir_in(Style::Slash, path)
}

/// The last element of `path` without trailing slashes (`base("") == "."`, `base("///") == "/"`).
pub fn base(path: &str) -> String {
    base_in(Style::Slash, path)
}

/// The suffix of the last element beginning at its final dot, empty when there is none.
pub fn ext(path: &str) -> &str {
    ext_in(Style::Slash, path)
}

/// Whether the slash separated `path` starts at the root.
pub fn is_abs(path: &str) -> bool {
    is_abs_in(Style::Slash, path)
}

// ---------------------------------------------------------------------------------------------------------------
// host platform paths
// ---------------------------------------------------------------------------------------------------------------

/// [`clean_in`] with the rules of the host platform.
pub fn clean_os(path: &str) -> String {
    clean_in(Style::HOST, path)
}

/// [`join_in`] with the rules of the host platform.
pub fn join_os(elems: &[&str]) -> String {
    join_in(Style::HOST, elems)
}

/// [`dir_in`] with the rules of the host platform.
pub fn dir_os(path: &str) -> String {
    dir_in(Style::HOST, path)
}

/// [`base_in`] with the rules of the host platform.
pub fn base_os(path: &str) -> String {
    base_in(Style::HOST, path)
}

/// [`is_abs_in`] with the rules of the host platform.
pub fn is_abs_os(path: &str) -> bool {
    is_abs_in(Style::HOST, path)
}

/// [`volume_name_in`] with the rules of the host platform (`""` on Unix).
pub fn volume_name(path: &str) -> &str {
    volume_name_in(Style::HOST, path)
}

/// [`to_slash_in`] with the rules of the host platform.
pub fn to_slash(path: &str) -> String {
    to_slash_in(Style::HOST, path)
}

/// [`from_slash_in`] with the rules of the host platform.
pub fn from_slash(path: &str) -> String {
    from_slash_in(Style::HOST, path)
}

/// [`rel_in`] with the rules of the host platform.
pub fn rel(base: &str, target: &str) -> Result<String, RelError> {
    rel_in(Style::HOST, base, target)
}

/// The cleaned absolute form of `path`: relative paths are resolved against the working directory, `..` elements
/// are folded lexically (the file system is not consulted, so symlinks are not followed).
pub fn abs(path: &str) -> io::Result<String> {
    let path = if path.is_empty() { "." } else { path };
    let absolute = std::path::absolute(path)?;
    Ok(clean_os(&absolute.to_string_lossy()))
}
