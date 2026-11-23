//! KeyName: the name of a condition key (keyname.go).
use crate::domain::policy::condition::name;
use crate::domain::policy::condition::key::{Key, new_key};
use crate::domain::policy::condition::keynames_gen::{ALL_SUPPORTED_KEYS, COMMON_KEYS};
use std::fmt;
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::LazyLock;
use base64::Engine as _;
use std::fmt::Write as _;

/// KeyName - conditional key which is used to fetch values for any condition.
/// Refer https://docs.aws.amazon.com/IAM/latest/UserGuide/list_s3.html
/// for more information about available condition keys.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct KeyName(pub Cow<'static, str>);

impl From<&str> for KeyName {
    fn from(text: &str) -> KeyName {
        KeyName(Cow::Owned(text.to_string()))
    }
}
impl From<String> for KeyName {
    fn from(text: String) -> KeyName {
        KeyName(Cow::Owned(text))
    }
}
impl fmt::Display for KeyName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// toTrim - the prefixes `Name` strips from key names.
const TO_TRIM: [&str; 7] = ["aws", "jwt", "ldap", "sts", "svc", "s3", "s3tables"];

impl KeyName {
    /// Name - returns key name which is stripped value of prefixes "aws:", "s3:", "jwt:" and "ldap:"
    pub fn name(&self) -> String {
        let name: &str = &self.0;
        match name.find(':') {
            Some(i) if TO_TRIM.contains(&&name[..i]) => name[i + 1..].to_string(),
            _ => name.to_string(),
        }
    }

    /// VarName - returns variable key name, such as "${aws:username}"
    pub fn var_name(&self) -> String {
        format!("${{{}}}", self.0)
    }

    /// ToKey - creates key from name.
    pub fn to_key(&self) -> Key {
        new_key(self.clone(), "")
    }

    pub fn string(&self) -> String {
        self.0.to_string()
    }

    /// IsValid - the name is one of AllSupportedKeys (keys are valid, a bare name is not checked in Go; kept as helper).
    pub fn is_valid(&self) -> bool {
        ALL_SUPPORTED_KEYS.iter().any(|k| k == self)
    }
}

/// CommonKeysMap - CommonKeys as a lookup map.
pub static COMMON_KEYS_MAP: LazyLock<HashMap<KeyName, bool>> = LazyLock::new(|| {
    let mut keys = HashMap::new();
    for k in COMMON_KEYS.iter() {
        keys.insert(k.clone(), true);
    }
    keys
});

/// is_common_key - CommonKeysMap[name].
pub(crate) fn is_common_key(name: &str) -> bool {
    COMMON_KEYS.iter().any(|k| k.0 == name)
}
