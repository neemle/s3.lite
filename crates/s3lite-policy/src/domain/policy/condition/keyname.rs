//! KeyName: the name of a condition key (keyname.go).
use super::*;

/// KeyName - conditional key which is used to fetch values for any condition.
/// Refer https://docs.aws.amazon.com/IAM/latest/UserGuide/list_s3.html
/// for more information about available condition keys.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct KeyName(pub Cow<'static, str>);

impl From<&str> for KeyName {
    fn from(s: &str) -> KeyName {
        KeyName(Cow::Owned(s.to_string()))
    }
}
impl From<String> for KeyName {
    fn from(s: String) -> KeyName {
        KeyName(Cow::Owned(s))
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
    pub fn Name(&self) -> String {
        let name: &str = &self.0;
        match name.find(':') {
            Some(i) if TO_TRIM.contains(&&name[..i]) => name[i + 1..].to_string(),
            _ => name.to_string(),
        }
    }

    /// VarName - returns variable key name, such as "${aws:username}"
    pub fn VarName(&self) -> String {
        format!("${{{}}}", self.0)
    }

    /// ToKey - creates key from name.
    pub fn ToKey(&self) -> Key {
        NewKey(self.clone(), "")
    }

    pub fn String(&self) -> String {
        self.0.to_string()
    }

    /// IsValid - the name is one of AllSupportedKeys (keys are valid, a bare name is not checked in Go; kept as helper).
    pub fn IsValid(&self) -> bool {
        AllSupportedKeys.iter().any(|k| k == self)
    }
}

/// CommonKeysMap - CommonKeys as a lookup map.
pub static CommonKeysMap: LazyLock<HashMap<KeyName, bool>> = LazyLock::new(|| {
    let mut m = HashMap::new();
    for k in CommonKeys.iter() {
        m.insert(k.clone(), true);
    }
    m
});

/// is_common_key - CommonKeysMap[name].
pub(crate) fn is_common_key(name: &str) -> bool {
    CommonKeys.iter().any(|k| k.0 == name)
}
