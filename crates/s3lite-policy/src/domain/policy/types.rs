//! policy.Error, ID, Effect, the string-typed Action newtypes and the small Go helpers (path.Clean,
//! http.CanonicalHeaderKey) the policy engine needs.
use super::*;
use std::sync::LazyLock;
use serde::de::Deserializer;
use serde::ser::Serializer;
use std::fmt;

macro_rules! perr {
    ($($t:tt)*) => { errorf(&format!($($t)*)) };
}

macro_rules! str_newtype {
    ($name:ident) => {
        #[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Default)]
        pub struct $name(pub &'static str);

        impl $name {
            pub fn string(&self) -> String {
                self.0.to_string()
            }
            pub fn as_str(&self) -> &'static str {
                self.0
            }
        }
        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}", self.0)
            }
        }
        impl From<&str> for $name {
            fn from(text: &str) -> $name {
                $name(intern(text))
            }
        }
        impl From<String> for $name {
            fn from(text: String) -> $name {
                $name(intern(&text))
            }
        }
        impl PartialEq<str> for $name {
            fn eq(&self, other: &str) -> bool {
                self.0 == other
            }
        }
        impl<'a> PartialEq<&'a str> for $name {
            fn eq(&self, other: &&'a str) -> bool {
                self.0 == *other
            }
        }
        impl serde::Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
                serializer.serialize_str(self.0)
            }
        }
        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<$name, D::Error> {
                let text = String::deserialize(deserializer)?;
                Ok($name(intern(&text)))
            }
        }
    };
}

pub(super) static INTERNED: LazyLock<parking_lot::Mutex<HashSet<&'static str>>> =
    LazyLock::new(|| parking_lot::Mutex::new(HashSet::new()));

/// intern - returns a `&'static str` equal to `s` (leaks each distinct string once).
pub fn intern(text: &str) -> &'static str {
    let mut interned = INTERNED.lock();
    if let Some(interned_text) = interned.get(text) {
        return interned_text;
    }
    let leaked: &'static str = Box::leak(text.to_string().into_boxed_str());
    interned.insert(leaked);
    leaked
}

/// pop_parent_segment - handles a ".." segment of path_clean: drops the previous segment, or keeps ".." when relative.
fn pop_parent_segment(out: &mut Vec<&str>, rooted: bool) {
    if matches!(out.last(), Some(last) if *last != "..") {
        out.pop();
        return;
    }
    if !rooted {
        out.push("..");
    }
}

/// path_clean - Go path.Clean.
pub(super) fn path_clean(path: &str) -> String {
    if path.is_empty() {
        return ".".to_string();
    }
    let rooted = path.starts_with('/');
    let mut out: Vec<&str> = Vec::new();
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => pop_parent_segment(&mut out, rooted),
            segment => out.push(segment),
        }
    }
    let mut res = out.join("/");
    if rooted {
        res = format!("/{}", res);
    }
    if res.is_empty() {
        res = ".".to_string();
    }
    res
}

/// is_token_byte - a valid HTTP header field name byte (RFC 7230 token).
fn is_token_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
        || matches!(
            byte,
            b'!' | b'#' | b'$' | b'%' | b'&' | b'\'' | b'*' | b'+' | b'-' | b'.' | b'^' | b'_' | b'`' | b'|' | b'~'
        )
}

/// canonical_header_key - Go net/http.CanonicalHeaderKey.
pub(super) fn canonical_header_key(text: &str) -> String {
    let valid = !text.is_empty() && text.bytes().all(is_token_byte);
    if !valid {
        return text.to_string();
    }
    let mut upper = true;
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        if upper {
            out.push(character.to_ascii_uppercase());
        } else {
            out.push(character.to_ascii_lowercase());
        }
        upper = character == '-';
    }
    out
}

/// go_to_lower - strings.ToLower: the simple (one rune to one rune) lower case mapping.
pub(super) fn go_to_lower(text: &str) -> String {
    text.chars()
        .map(|character| if character == '\u{130}' { 'i' } else { character.to_lowercase().next().unwrap_or(character) })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Error
// ---------------------------------------------------------------------------------------------

/// Error is the typed policy error (policy.Error).
#[derive(Debug, Clone)]
pub struct Error {
    pub(super) err: String,
}

impl Error {
    pub fn error(&self) -> String {
        self.err.clone()
    }
    pub fn unwrap(&self) -> String {
        self.err.clone()
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.err)
    }
}

impl std::error::Error for Error {}

/// Errorf - formats the message into a policy `Error` (boxed in an anyhow error so callers can
/// `downcast_ref::<Error>()`).
pub fn errorf(message: &str) -> anyhow::Error {
    anyhow::Error::new(Error { err: message.to_string() })
}

// ---------------------------------------------------------------------------------------------
// ID / Effect
// ---------------------------------------------------------------------------------------------

/// ID - policy ID / statement ID.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ID(pub String);

impl ID {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn is_blank(&self) -> bool {
        self.0.is_empty()
    }
    /// IsValid - checks if ID is valid or not (utf8.ValidString: a Rust String is always valid).
    pub fn is_valid(&self) -> bool {
        true
    }
    pub fn string(&self) -> String {
        self.0.clone()
    }
}

impl fmt::Display for ID {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}
impl PartialEq<str> for ID {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}
impl<'a> PartialEq<&'a str> for ID {
    fn eq(&self, other: &&'a str) -> bool {
        self.0 == *other
    }
}
impl PartialEq<String> for ID {
    fn eq(&self, other: &String) -> bool {
        &self.0 == other
    }
}
impl From<&str> for ID {
    fn from(text: &str) -> ID {
        ID(text.to_string())
    }
}
impl From<String> for ID {
    fn from(text: String) -> ID {
        ID(text)
    }
}

/// Effect - policy statement effect Allow or Deny.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct Effect(pub &'static str);

/// Allow - allow effect.
pub const ALLOW: Effect = Effect("Allow");
/// Deny - deny effect.
pub const DENY: Effect = Effect("Deny");

impl Default for Effect {
    fn default() -> Effect {
        Effect("")
    }
}

impl Effect {
    /// IsAllowed - returns if given check is allowed or not.
    pub fn is_allowed(&self, flag: bool) -> bool {
        if *self == ALLOW {
            flag
        } else {
            !flag
        }
    }
    /// IsValid - checks if Effect is valid or not
    pub fn is_valid(&self) -> bool {
        *self == ALLOW || *self == DENY
    }
    pub fn string(&self) -> String {
        self.0.to_string()
    }
}

impl fmt::Display for Effect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl From<&str> for Effect {
    fn from(text: &str) -> Effect {
        Effect(intern(text))
    }
}

str_newtype!(Action);
str_newtype!(AdminAction);

/// KMSAction - KMS actions.  The Go constants are untyped and are accepted both as KMSAction and AdminAction.
pub type KMSAction = AdminAction;

impl From<AdminAction> for Action {
    fn from(admin_action: AdminAction) -> Action {
        Action(admin_action.0)
    }
}
impl From<Action> for AdminAction {
    fn from(action: Action) -> AdminAction {
        AdminAction(action.0)
    }
}
