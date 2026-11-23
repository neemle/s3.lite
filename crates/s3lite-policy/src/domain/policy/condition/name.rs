//! Condition operator names and set qualifiers (name.go).
use crate::domain::policy::condition::name;
use std::fmt;
use base64::Engine as _;
use std::fmt::Write as _;

pub const STRING_EQUALS: &str = "StringEquals";
pub(crate) const STRING_NOT_EQUALS: &str = "StringNotEquals";
pub(crate) const STRING_EQUALS_IGNORE_CASE: &str = "StringEqualsIgnoreCase";
pub(crate) const STRING_NOT_EQUALS_IGNORE_CASE: &str = "StringNotEqualsIgnoreCase";
pub const STRING_LIKE: &str = "StringLike";
pub(crate) const STRING_NOT_LIKE: &str = "StringNotLike";
pub(crate) const BINARY_EQUALS: &str = "BinaryEquals";
pub(crate) const IP_ADDRESS: &str = "IpAddress";
pub(crate) const NOT_IP_ADDRESS: &str = "NotIpAddress";
pub(crate) const NULL: &str = "Null";
pub(crate) const BOOLEAN: &str = "Bool";
pub(crate) const NUMERIC_EQUALS: &str = "NumericEquals";
pub(crate) const NUMERIC_NOT_EQUALS: &str = "NumericNotEquals";
pub(crate) const NUMERIC_LESS_THAN: &str = "NumericLessThan";
pub(crate) const NUMERIC_LESS_THAN_EQUALS: &str = "NumericLessThanEquals";
pub(crate) const NUMERIC_GREATER_THAN: &str = "NumericGreaterThan";
pub(crate) const NUMERIC_GREATER_THAN_IF_EXISTS: &str = "NumericGreaterThanIfExists";
pub(crate) const NUMERIC_GREATER_THAN_EQUALS: &str = "NumericGreaterThanEquals";
pub(crate) const DATE_EQUALS: &str = "DateEquals";
pub(crate) const DATE_NOT_EQUALS: &str = "DateNotEquals";
pub(crate) const DATE_LESS_THAN: &str = "DateLessThan";
pub(crate) const DATE_LESS_THAN_EQUALS: &str = "DateLessThanEquals";
pub(crate) const DATE_GREATER_THAN: &str = "DateGreaterThan";
pub const DATE_GREATER_THAN_EQUALS: &str = "DateGreaterThanEquals";

/// refer https://docs.aws.amazon.com/IAM/latest/UserGuide/reference_policies_multi-value-conditions.html
pub const FOR_ALL_VALUES: &str = "ForAllValues";
pub const FOR_ANY_VALUE: &str = "ForAnyValue";

/// Names - list of all supported condition names.
pub static NAMES: &[&str] = &[
    STRING_EQUALS,
    STRING_NOT_EQUALS,
    STRING_EQUALS_IGNORE_CASE,
    STRING_NOT_EQUALS_IGNORE_CASE,
    BINARY_EQUALS,
    STRING_LIKE,
    STRING_NOT_LIKE,
    IP_ADDRESS,
    NOT_IP_ADDRESS,
    NULL,
    BOOLEAN,
    NUMERIC_EQUALS,
    NUMERIC_NOT_EQUALS,
    NUMERIC_LESS_THAN,
    NUMERIC_LESS_THAN_EQUALS,
    NUMERIC_GREATER_THAN,
    NUMERIC_GREATER_THAN_IF_EXISTS,
    NUMERIC_GREATER_THAN_EQUALS,
    DATE_EQUALS,
    DATE_NOT_EQUALS,
    DATE_LESS_THAN,
    DATE_LESS_THAN_EQUALS,
    DATE_GREATER_THAN,
    DATE_GREATER_THAN_EQUALS,
];

/// Qualifiers - list of all supported condition qualifiers.
pub static QUALIFIERS: &[&str] = &[FOR_ALL_VALUES, FOR_ANY_VALUE];

/// Name - a condition name with its optional set qualifier.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Name {
    pub qualifier: String,
    pub name: String,
}

impl Name {
    pub fn plain(name: &str) -> Name {
        Name { qualifier: String::new(), name: name.to_string() }
    }

    /// String - "qualifier:name" or "name".
    pub fn string(&self) -> String {
        if self.qualifier != "" {
            return format!("{}:{}", self.qualifier, self.name);
        }
        self.name.clone()
    }

    /// IsValid - checks if name is valid or not.
    pub fn is_valid(&self) -> bool {
        if self.qualifier != "" && !QUALIFIERS.contains(&self.qualifier.as_str()) {
            return false;
        }
        NAMES.contains(&self.name.as_str())
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.string())
    }
}

/// parseName - parses "[qualifier:]name".
pub fn parse_name(text: &str) -> std::result::Result<Name, String> {
    let tokens: Vec<&str> = text.split(':').collect();
    let n = match tokens.len() {
        1 => Name { qualifier: String::new(), name: text.to_string() },
        2 => Name { qualifier: tokens[0].to_string(), name: tokens[1].to_string() },
        _ => return Err(format!("invalid condition name '{}'", text)),
    };
    if n.is_valid() {
        return Ok(n);
    }
    Err(format!("invalid condition name '{}'", text))
}
