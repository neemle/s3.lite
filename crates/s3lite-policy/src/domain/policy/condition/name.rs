//! Condition operator names and set qualifiers (name.go).
use super::*;

pub const stringEquals: &str = "StringEquals";
pub(crate) const stringNotEquals: &str = "StringNotEquals";
pub(crate) const stringEqualsIgnoreCase: &str = "StringEqualsIgnoreCase";
pub(crate) const stringNotEqualsIgnoreCase: &str = "StringNotEqualsIgnoreCase";
pub const stringLike: &str = "StringLike";
pub(crate) const stringNotLike: &str = "StringNotLike";
pub(crate) const binaryEquals: &str = "BinaryEquals";
pub const ipAddress: &str = "IpAddress";
pub(crate) const notIPAddress: &str = "NotIpAddress";
pub const null: &str = "Null";
pub const boolean: &str = "Bool";
pub(crate) const numericEquals: &str = "NumericEquals";
pub(crate) const numericNotEquals: &str = "NumericNotEquals";
pub(crate) const numericLessThan: &str = "NumericLessThan";
pub(crate) const numericLessThanEquals: &str = "NumericLessThanEquals";
pub(crate) const numericGreaterThan: &str = "NumericGreaterThan";
pub(crate) const numericGreaterThanIfExists: &str = "NumericGreaterThanIfExists";
pub(crate) const numericGreaterThanEquals: &str = "NumericGreaterThanEquals";
pub(crate) const dateEquals: &str = "DateEquals";
pub(crate) const dateNotEquals: &str = "DateNotEquals";
pub(crate) const dateLessThan: &str = "DateLessThan";
pub(crate) const dateLessThanEquals: &str = "DateLessThanEquals";
pub(crate) const dateGreaterThan: &str = "DateGreaterThan";
pub const dateGreaterThanEquals: &str = "DateGreaterThanEquals";

/// refer https://docs.aws.amazon.com/IAM/latest/UserGuide/reference_policies_multi-value-conditions.html
pub const forAllValues: &str = "ForAllValues";
pub const forAnyValue: &str = "ForAnyValue";

/// Names - list of all supported condition names.
pub static Names: &[&str] = &[
    stringEquals,
    stringNotEquals,
    stringEqualsIgnoreCase,
    stringNotEqualsIgnoreCase,
    binaryEquals,
    stringLike,
    stringNotLike,
    ipAddress,
    notIPAddress,
    null,
    boolean,
    numericEquals,
    numericNotEquals,
    numericLessThan,
    numericLessThanEquals,
    numericGreaterThan,
    numericGreaterThanIfExists,
    numericGreaterThanEquals,
    dateEquals,
    dateNotEquals,
    dateLessThan,
    dateLessThanEquals,
    dateGreaterThan,
    dateGreaterThanEquals,
];

/// Qualifiers - list of all supported condition qualifiers.
pub static Qualifiers: &[&str] = &[forAllValues, forAnyValue];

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
    pub fn String(&self) -> String {
        if self.qualifier != "" {
            return format!("{}:{}", self.qualifier, self.name);
        }
        self.name.clone()
    }

    /// IsValid - checks if name is valid or not.
    pub fn IsValid(&self) -> bool {
        if self.qualifier != "" && !Qualifiers.contains(&self.qualifier.as_str()) {
            return false;
        }
        Names.contains(&self.name.as_str())
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.String())
    }
}

/// parseName - parses "[qualifier:]name".
pub fn parseName(s: &str) -> std::result::Result<Name, String> {
    let tokens: Vec<&str> = s.split(':').collect();
    let n = match tokens.len() {
        1 => Name { qualifier: String::new(), name: s.to_string() },
        2 => Name { qualifier: tokens[0].to_string(), name: tokens[1].to_string() },
        _ => return Err(format!("invalid condition name '{}'", s)),
    };
    if n.IsValid() {
        return Ok(n);
    }
    Err(format!("invalid condition name '{}'", s))
}
