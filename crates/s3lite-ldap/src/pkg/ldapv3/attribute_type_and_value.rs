use std::fmt;
use crate::pkg::ldapv3::error_fold::{encode_string, fold_string, wire_equal_fold};

// ------------------------------------------------------------------------------------------------
// DN
// ------------------------------------------------------------------------------------------------

/// AttributeTypeAndValue - a single attribute type / value pair in an RDN.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct AttributeTypeAndValue {
    /// Type is the attribute type
    pub type_: String,
    /// Value is the attribute value
    pub value: String,
}

impl AttributeTypeAndValue {
/// Equal returns true if the AttributeTypeAndValue is equivalent to the specified AttributeTypeAndValue.
    /// Case of the attribute type is not significant, the value is compared exactly.
    pub fn equal(&self, other: &AttributeTypeAndValue) -> bool {
        wire_equal_fold(&self.type_, &other.type_) && self.value == other.value
    }

/// EqualFold returns true if the AttributeTypeAndValue is equivalent to the specified
    /// AttributeTypeAndValue. Case of the attribute type and value is not significant.
    pub fn equal_fold(&self, other: &AttributeTypeAndValue) -> bool {
        wire_equal_fold(&self.type_, &other.type_) && wire_equal_fold(&self.value, &other.value)
    }

pub fn string(&self) -> String {
        format!("{}={}", encode_string(&fold_string(&self.type_), false), encode_string(&self.value, true))
    }
}

impl fmt::Display for AttributeTypeAndValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.string())
    }
}
