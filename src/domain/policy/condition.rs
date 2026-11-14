//! condition - IAM policy condition keys, values and functions (silo-pkg/v3/policy/condition).
use crate::domain::kernel::{set, wildcard};
use crate::prelude::*;
use once_cell::sync::Lazy;
use serde::de::{self, Deserializer};
use serde::ser::Serializer;
use std::borrow::Cow;
use std::collections::BTreeSet;
use std::fmt;
use std::io::Read;
use std::ops::{Deref, DerefMut};

use super::*;

// ---- KeyName ----

/// KeyName - conditional key which is used to fetch values for any condition.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct KeyName(pub Cow<'static, str>);

const fn kn(s: &'static str) -> KeyName {
    KeyName(Cow::Borrowed(s))
}

pub const S3XAmzCopySource: KeyName = kn("s3:x-amz-copy-source");
pub const S3XAmzServerSideEncryption: KeyName = kn("s3:x-amz-server-side-encryption");
pub const S3XAmzServerSideEncryptionCustomerAlgorithm: KeyName =
    kn("s3:x-amz-server-side-encryption-customer-algorithm");
pub const S3XAmzMetadataDirective: KeyName = kn("s3:x-amz-metadata-directive");
pub const S3XAmzContentSha256: KeyName = kn("s3:x-amz-content-sha256");
pub const S3XAmzStorageClass: KeyName = kn("s3:x-amz-storage-class");
pub const S3XAmzServerSideEncryptionAwsKmsKeyID: KeyName = kn("s3:x-amz-server-side-encryption-aws-kms-key-id");
pub const S3LocationConstraint: KeyName = kn("s3:LocationConstraint");
pub const S3Prefix: KeyName = kn("s3:prefix");
pub const S3Delimiter: KeyName = kn("s3:delimiter");
pub const S3MaxKeys: KeyName = kn("s3:max-keys");
pub const S3VersionID: KeyName = kn("s3:versionid");
pub const S3ObjectLockRemainingRetentionDays: KeyName = kn("s3:object-lock-remaining-retention-days");
pub const S3ObjectLockMode: KeyName = kn("s3:object-lock-mode");
pub const S3ObjectLockRetainUntilDate: KeyName = kn("s3:object-lock-retain-until-date");
pub const S3ObjectLockLegalHold: KeyName = kn("s3:object-lock-legal-hold");
pub const S3SignatureAge: KeyName = kn("s3:signatureAge");
pub const S3AuthType: KeyName = kn("s3:authType");
pub const S3SignatureVersion: KeyName = kn("s3:signatureversion");
pub const ExistingObjectTag: KeyName = kn("s3:ExistingObjectTag");
pub const RequestObjectTagKeys: KeyName = kn("s3:RequestObjectTagKeys");
pub const RequestObjectTag: KeyName = kn("s3:RequestObjectTag");

pub const AWSReferer: KeyName = kn("aws:Referer");
pub const AWSSourceIP: KeyName = kn("aws:SourceIp");
pub const AWSUserAgent: KeyName = kn("aws:UserAgent");
pub const AWSSecureTransport: KeyName = kn("aws:SecureTransport");
pub const AWSCurrentTime: KeyName = kn("aws:CurrentTime");
pub const AWSEpochTime: KeyName = kn("aws:EpochTime");
pub const AWSPrincipalType: KeyName = kn("aws:principaltype");
pub const AWSUserID: KeyName = kn("aws:userid");
pub const AWSUsername: KeyName = kn("aws:username");
pub const AWSGroups: KeyName = kn("aws:groups");

pub const LDAPUser: KeyName = kn("ldap:user");
pub const LDAPUsername: KeyName = kn("ldap:username");
pub const LDAPGroups: KeyName = kn("ldap:groups");

pub const JWTSub: KeyName = kn("jwt:sub");
pub const JWTIss: KeyName = kn("jwt:iss");
pub const JWTAud: KeyName = kn("jwt:aud");
pub const JWTJti: KeyName = kn("jwt:jti");
pub const JWTUpn: KeyName = kn("jwt:upn");
pub const JWTName: KeyName = kn("jwt:name");
pub const JWTGroups: KeyName = kn("jwt:groups");
pub const JWTRoles: KeyName = kn("jwt:roles");
pub const JWTPreferredUsername: KeyName = kn("jwt:preferred_username");
pub const JWTGivenName: KeyName = kn("jwt:given_name");
pub const JWTFamilyName: KeyName = kn("jwt:family_name");
pub const JWTEmail: KeyName = kn("jwt:email");
pub const JWTAge: KeyName = kn("jwt:age");

pub const STSDurationSeconds: KeyName = kn("sts:DurationSeconds");
pub const SVCDurationSeconds: KeyName = kn("svc:DurationSeconds");

/// S3Keys - all s3: keys.
pub static S3Keys: Lazy<Vec<KeyName>> = Lazy::new(|| {
    vec![
        S3XAmzCopySource,
        S3XAmzServerSideEncryption,
        S3XAmzServerSideEncryptionCustomerAlgorithm,
        S3XAmzMetadataDirective,
        S3XAmzContentSha256,
        S3XAmzStorageClass,
        S3XAmzServerSideEncryptionAwsKmsKeyID,
        S3LocationConstraint,
        S3Prefix,
        S3Delimiter,
        S3MaxKeys,
        S3VersionID,
        S3ObjectLockRemainingRetentionDays,
        S3ObjectLockMode,
        S3ObjectLockRetainUntilDate,
        S3ObjectLockLegalHold,
        S3SignatureAge,
        S3AuthType,
        S3SignatureVersion,
        ExistingObjectTag,
        RequestObjectTagKeys,
        RequestObjectTag,
    ]
});

/// JWTKeys - JWT claim keys.
pub static JWTKeys: Lazy<Vec<KeyName>> = Lazy::new(|| {
    vec![
        JWTSub,
        JWTIss,
        JWTAud,
        JWTJti,
        JWTUpn,
        JWTName,
        JWTGroups,
        JWTRoles,
        JWTPreferredUsername,
        JWTGivenName,
        JWTFamilyName,
        JWTEmail,
        JWTAge,
    ]
});

/// LDAPKeys - LDAP keys.
pub static LDAPKeys: Lazy<Vec<KeyName>> = Lazy::new(|| vec![LDAPUser, LDAPUsername, LDAPGroups]);

/// AWSKeys - aws: keys.
pub static AWSKeys: Lazy<Vec<KeyName>> = Lazy::new(|| {
    vec![
        AWSReferer,
        AWSSourceIP,
        AWSUserAgent,
        AWSSecureTransport,
        AWSCurrentTime,
        AWSEpochTime,
        AWSPrincipalType,
        AWSUserID,
        AWSUsername,
        AWSGroups,
    ]
});

/// CommonKeys - keys usable as policy variables (${key}) and in every policy type.
pub static CommonKeys: Lazy<Vec<KeyName>> = Lazy::new(|| {
    let mut v: Vec<KeyName> = Vec::new();
    v.extend(AWSKeys.iter().cloned());
    v.extend(LDAPKeys.iter().cloned());
    v.extend(JWTKeys.iter().cloned());
    v
});

/// CommonKeysMap - CommonKeys as a lookup map.
pub static CommonKeysMap: Lazy<HashMap<KeyName, bool>> = Lazy::new(|| {
    let mut m = HashMap::new();
    for k in CommonKeys.iter() {
        m.insert(k.clone(), true);
    }
    m
});

/// AllSupportedKeys - every supported condition key.
pub static AllSupportedKeys: Lazy<Vec<KeyName>> = Lazy::new(|| {
    let mut v: Vec<KeyName> = Vec::new();
    v.extend(S3Keys.iter().cloned());
    v.extend(CommonKeys.iter().cloned());
    v.push(STSDurationSeconds);
    v.push(SVCDurationSeconds);
    v
});

static CANONICAL_KEYS: Lazy<HashMap<String, KeyName>> = Lazy::new(|| {
    let mut m = HashMap::new();
    for k in AllSupportedKeys.iter() {
        m.insert(k.0.to_ascii_lowercase(), k.clone());
    }
    m
});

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

impl KeyName {
    /// IsValid - checks if key name is valid or not.
    pub fn IsValid(&self) -> bool {
        AllSupportedKeys.iter().any(|k| k == self)
    }

    /// Name - returns key name which is stripped value of prefixes "aws:", "s3:", "jwt:", ...
    pub fn Name(&self) -> String {
        let name: &str = &self.0;
        match name.find(':') {
            Some(i) => name[i + 1..].to_string(),
            None => name.to_string(),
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
}

// ---- Key ----

/// Key - conditional key which is used to fetch values for any condition.
/// Examples are `aws:SourceIp`, `s3:ExistingObjectTag/tag-key`.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct Key {
    pub name: KeyName,
    pub variable: String,
}

/// NewKey - creates new key with name and variable.
pub fn NewKey(name: KeyName, variable: &str) -> Key {
    Key {
        name,
        variable: variable.to_string(),
    }
}

/// ParseKey - parses a key string such as `s3:prefix` or `s3:ExistingObjectTag/foo` (silo-pkg condition.parseKey:
/// the part before the first '/' has to be exactly one of the supported key names, the variable is not checked).
pub fn ParseKey(s: &str) -> Result<Key> {
    let (name, variable) = match s.find('/') {
        Some(i) => (&s[..i], &s[i + 1..]),
        None => (s, ""),
    };
    match AllSupportedKeys.iter().find(|k| k.0 == name) {
        Some(k) => Ok(Key {
            name: k.clone(),
            variable: variable.to_string(),
        }),
        None => Err(perr!("invalid condition key '{}'", s)),
    }
}

/// keySetDifference - KeySet.Difference: keys of `a` that `b` neither contains verbatim nor by their bare key name.
pub fn keySetDifference(a: &KeySet, b: &KeySet) -> KeySet {
    let mut out = KeySet::default();
    for k in a.0.iter() {
        if !b.0.contains(k) && !b.0.contains(&k.name.ToKey()) {
            out.Add(k.clone());
        }
    }
    out
}

/// keySetGoFmt - Go's `%v` of a KeySet (slice form, sorted here since Go's map order is random).
pub fn keySetGoFmt(s: &KeySet) -> String {
    let v: Vec<String> = s.0.iter().map(|k| k.String()).collect();
    format!("[{}]", v.join(" "))
}

impl Key {
    /// Is - checks if this key has same key name or not.
    pub fn Is(&self, name: KeyName) -> bool {
        self.name == name
    }

    /// VarName - returns variable key name, such as "${aws:username}"
    pub fn VarName(&self) -> String {
        self.name.VarName()
    }

    /// Name - returns key name which is stripped value of prefixes "aws:" and "s3:"
    pub fn Name(&self) -> String {
        let name = self.name.Name();
        if self.variable != "" {
            return format!("{}/{}", name, self.variable);
        }
        name
    }

    /// String - returns string representation of the key.
    pub fn String(&self) -> String {
        if self.variable != "" {
            return format!("{}/{}", self.name.0, self.variable);
        }
        self.name.0.to_string()
    }

    pub fn IsValid(&self) -> bool {
        true
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.String())
    }
}

impl serde::Serialize for Key {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(&self.String())
    }
}

impl<'de> serde::Deserialize<'de> for Key {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Key, D::Error> {
        let s = String::deserialize(d)?;
        ParseKey(&s).map_err(|e| de::Error::custom(e.to_string()))
    }
}

// ---- KeySet ----

/// KeySet - set of keys.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeySet(pub BTreeSet<Key>);

impl Deref for KeySet {
    type Target = BTreeSet<Key>;
    fn deref(&self) -> &BTreeSet<Key> {
        &self.0
    }
}
impl DerefMut for KeySet {
    fn deref_mut(&mut self) -> &mut BTreeSet<Key> {
        &mut self.0
    }
}
impl<'a> IntoIterator for &'a KeySet {
    type Item = &'a Key;
    type IntoIter = std::collections::btree_set::Iter<'a, Key>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}
impl IntoIterator for KeySet {
    type Item = Key;
    type IntoIter = std::collections::btree_set::IntoIter<Key>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

impl KeySet {
    pub fn Add(&mut self, key: Key) {
        self.0.insert(key);
    }
    pub fn IsEmpty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn Contains(&self, key: &Key) -> bool {
        self.0.contains(key)
    }
    /// Difference - returns keys available in this set but not in other.
    pub fn Difference(&self, other: &KeySet) -> KeySet {
        KeySet(self.0.difference(&other.0).cloned().collect())
    }
    pub fn Intersection(&self, other: &KeySet) -> KeySet {
        KeySet(self.0.intersection(&other.0).cloned().collect())
    }
    pub fn Union(&self, other: &KeySet) -> KeySet {
        KeySet(self.0.union(&other.0).cloned().collect())
    }
    pub fn ToSlice(&self) -> Vec<Key> {
        self.0.iter().cloned().collect()
    }
    pub fn Clone(&self) -> KeySet {
        self.clone()
    }
}

// ---- Value / ValueSet ----

/// Value - is a tagged union of string, int and bool.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Value {
    Str(String),
    Int(i64),
    Bool(bool),
}

/// NewStringValue - returns new string value.
pub fn NewStringValue(s: &str) -> Value {
    Value::Str(s.to_string())
}
/// NewIntValue - returns new int value.
pub fn NewIntValue(i: i64) -> Value {
    Value::Int(i)
}
/// NewBoolValue - returns new bool value.
pub fn NewBoolValue(b: bool) -> Value {
    Value::Bool(b)
}

impl Value {
    /// String - returns string representation of value.
    pub fn String(&self) -> String {
        match self {
            Value::Str(s) => s.clone(),
            Value::Int(i) => i.to_string(),
            Value::Bool(b) => b.to_string(),
        }
    }
    /// GetString - returns the string if this value is a string.
    pub fn GetString(&self) -> Result<String> {
        match self {
            Value::Str(s) => Ok(s.clone()),
            _ => Err(anyhow!("not a string Value")),
        }
    }
    /// GetInt - returns the int if this value is an int.
    pub fn GetInt(&self) -> Result<i64> {
        match self {
            Value::Int(i) => Ok(*i),
            _ => Err(anyhow!("not a int Value")),
        }
    }
    /// GetBool - returns the bool if this value is a bool.
    pub fn GetBool(&self) -> Result<bool> {
        match self {
            Value::Bool(b) => Ok(*b),
            _ => Err(anyhow!("not a bool Value")),
        }
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.String())
    }
}

impl From<&str> for Value {
    fn from(s: &str) -> Value {
        Value::Str(s.to_string())
    }
}
impl From<String> for Value {
    fn from(s: String) -> Value {
        Value::Str(s)
    }
}
impl From<bool> for Value {
    fn from(b: bool) -> Value {
        Value::Bool(b)
    }
}
impl From<i64> for Value {
    fn from(i: i64) -> Value {
        Value::Int(i)
    }
}

impl serde::Serialize for Value {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        match self {
            Value::Str(v) => s.serialize_str(v),
            Value::Int(v) => s.serialize_i64(*v),
            Value::Bool(v) => s.serialize_bool(*v),
        }
    }
}

impl<'de> serde::Deserialize<'de> for Value {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Value, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            B(bool),
            I(i64),
            S(String),
        }
        match Raw::deserialize(d) {
            Ok(Raw::B(b)) => Ok(Value::Bool(b)),
            Ok(Raw::I(i)) => Ok(Value::Int(i)),
            Ok(Raw::S(s)) => Ok(Value::Str(s)),
            Err(_) => Err(de::Error::custom("unknown value kind")),
        }
    }
}

/// ValueSet - unique list of values.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ValueSet(pub BTreeSet<Value>);

impl Deref for ValueSet {
    type Target = BTreeSet<Value>;
    fn deref(&self) -> &BTreeSet<Value> {
        &self.0
    }
}
impl DerefMut for ValueSet {
    fn deref_mut(&mut self) -> &mut BTreeSet<Value> {
        &mut self.0
    }
}
impl<'a> IntoIterator for &'a ValueSet {
    type Item = &'a Value;
    type IntoIter = std::collections::btree_set::Iter<'a, Value>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

/// NewValueSet - creates new value set.
pub fn NewValueSet(values: impl IntoIterator<Item = Value>) -> ValueSet {
    ValueSet(values.into_iter().collect())
}

impl ValueSet {
    pub fn Add(&mut self, v: Value) {
        self.0.insert(v);
    }
    pub fn IsEmpty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn ToSlice(&self) -> Vec<Value> {
        self.0.iter().cloned().collect()
    }
    pub fn Clone(&self) -> ValueSet {
        self.clone()
    }
}

impl serde::Serialize for ValueSet {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.collect_seq(self.0.iter())
    }
}

impl<'de> serde::Deserialize<'de> for ValueSet {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<ValueSet, D::Error> {
        let v = OneOrMany::<Value>::deserialize(d)?.into_vec();
        if v.is_empty() {
            return Err(de::Error::custom("no values"));
        }
        Ok(ValueSet(v.into_iter().collect()))
    }
}

// ---- operators ----

/// Op - condition operator.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub enum Op {
    StringEquals,
    StringNotEquals,
    StringEqualsIgnoreCase,
    StringNotEqualsIgnoreCase,
    StringLike,
    StringNotLike,
    BinaryEquals,
    IpAddress,
    NotIpAddress,
    Null,
    Bool,
    NumericEquals,
    NumericNotEquals,
    NumericLessThan,
    NumericLessThanEquals,
    NumericGreaterThan,
    NumericGreaterThanEquals,
    DateEquals,
    DateNotEquals,
    DateLessThan,
    DateLessThanEquals,
    DateGreaterThan,
    DateGreaterThanEquals,
    ArnEquals,
    ArnNotEquals,
    ArnLike,
    ArnNotLike,
}

const ALL_OPS: [(Op, &str); 27] = [
    (Op::StringEquals, "StringEquals"),
    (Op::StringNotEquals, "StringNotEquals"),
    (Op::StringEqualsIgnoreCase, "StringEqualsIgnoreCase"),
    (Op::StringNotEqualsIgnoreCase, "StringNotEqualsIgnoreCase"),
    (Op::StringLike, "StringLike"),
    (Op::StringNotLike, "StringNotLike"),
    (Op::BinaryEquals, "BinaryEquals"),
    (Op::IpAddress, "IpAddress"),
    (Op::NotIpAddress, "NotIpAddress"),
    (Op::Null, "Null"),
    (Op::Bool, "Bool"),
    (Op::NumericEquals, "NumericEquals"),
    (Op::NumericNotEquals, "NumericNotEquals"),
    (Op::NumericLessThan, "NumericLessThan"),
    (Op::NumericLessThanEquals, "NumericLessThanEquals"),
    (Op::NumericGreaterThan, "NumericGreaterThan"),
    (Op::NumericGreaterThanEquals, "NumericGreaterThanEquals"),
    (Op::DateEquals, "DateEquals"),
    (Op::DateNotEquals, "DateNotEquals"),
    (Op::DateLessThan, "DateLessThan"),
    (Op::DateLessThanEquals, "DateLessThanEquals"),
    (Op::DateGreaterThan, "DateGreaterThan"),
    (Op::DateGreaterThanEquals, "DateGreaterThanEquals"),
    (Op::ArnEquals, "ArnEquals"),
    (Op::ArnNotEquals, "ArnNotEquals"),
    (Op::ArnLike, "ArnLike"),
    (Op::ArnNotLike, "ArnNotLike"),
];

impl Op {
    pub fn name(&self) -> &'static str {
        for (o, n) in ALL_OPS.iter() {
            if o == self {
                return *n;
            }
        }
        ""
    }

    fn parse(s: &str) -> Option<Op> {
        for (o, n) in ALL_OPS.iter() {
            if *n == s {
                return Some(*o);
            }
        }
        None
    }

    /// negated - operators that succeed when the value does NOT match.
    fn negated(&self) -> bool {
        matches!(
            self,
            Op::StringNotEquals
                | Op::StringNotEqualsIgnoreCase
                | Op::StringNotLike
                | Op::NotIpAddress
                | Op::NumericNotEquals
                | Op::DateNotEquals
                | Op::ArnNotEquals
                | Op::ArnNotLike
        )
    }
}

/// Qualifier - set operator prefix (ForAnyValue / ForAllValues).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub enum Qualifier {
    None,
    ForAnyValue,
    ForAllValues,
}

impl Qualifier {
    fn parse(s: &str) -> Result<Qualifier> {
        match s {
            "" => Ok(Qualifier::None),
            "ForAnyValue" => Ok(Qualifier::ForAnyValue),
            "ForAllValues" => Ok(Qualifier::ForAllValues),
            _ => Err(perr!("invalid qualifier '{}'", s)),
        }
    }
    fn prefix(&self) -> &'static str {
        match self {
            Qualifier::None => "",
            Qualifier::ForAnyValue => "ForAnyValue:",
            Qualifier::ForAllValues => "ForAllValues:",
        }
    }
}

// ---- value helpers ----

/// getValuesByKey - resolves the request values of a condition key: exact name first, then the canonical MIME form.
fn getValuesByKey(values: &HashMap<String, Vec<String>>, key: &str) -> Vec<String> {
    if let Some(v) = values.get(key) {
        return v.clone();
    }
    let ck = canonical_header_key(key);
    if let Some(v) = values.get(&ck) {
        return v.clone();
    }
    Vec::new()
}

/// substitute policy variables (${aws:username} ...) with request values.
pub(in crate::domain::policy) fn substitute(s: &str, values: &HashMap<String, Vec<String>>) -> String {
    if !s.contains("${") {
        return s.to_string();
    }
    let mut s = s.to_string();
    for key in CommonKeys.iter() {
        // Empty values are not supported for policy variables.
        if let Some(rvalues) = values.get(&key.Name()) {
            if rvalues.len() > 0 && rvalues[0] != "" {
                s = s.replace(&key.VarName(), &rvalues[0]);
            }
        }
    }
    s
}

fn parse_time(s: &str) -> Option<i128> {
    if let Ok(t) = chrono::DateTime::parse_from_rfc3339(s) {
        return Some(t.timestamp() as i128 * 1_000_000_000 + t.timestamp_subsec_nanos() as i128);
    }
    if let Ok(n) = s.trim().parse::<i64>() {
        return Some(n as i128 * 1_000_000_000);
    }
    if let Ok(f) = s.trim().parse::<f64>() {
        return Some((f * 1e9) as i128);
    }
    None
}

fn parse_f64(s: &str) -> Option<f64> {
    s.trim().parse::<f64>().ok()
}

fn ip_in(rv: &str, fv: &str) -> bool {
    let ip: std::net::IpAddr = match rv.trim().parse() {
        Ok(ip) => ip,
        Err(_) => return false,
    };
    if fv.contains('/') {
        match fv.trim().parse::<ipnet::IpNet>() {
            Ok(n) => n.contains(&ip),
            Err(_) => false,
        }
    } else {
        match fv.trim().parse::<std::net::IpAddr>() {
            Ok(a) => a == ip,
            Err(_) => false,
        }
    }
}

// ---- Function ----

/// Function - condition function: (qualifier:)operator(IfExists) { key: values }.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Function {
    pub qualifier: Qualifier,
    pub ifExists: bool,
    pub op: Op,
    pub key: Key,
    pub values: ValueSet,
}

/// NewFunction - creates a condition function from its parts and validates the values.
pub fn NewFunction(qualifier: &str, ifExists: bool, op: Op, key: Key, values: ValueSet) -> Result<Function> {
    let f = Function {
        qualifier: Qualifier::parse(qualifier)?,
        ifExists,
        op,
        key,
        values,
    };
    f.validate()?;
    Ok(f)
}

fn strings_to_values<I, S>(values: I) -> ValueSet
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    ValueSet(values.into_iter().map(|s| Value::Str(s.into())).collect())
}

macro_rules! string_func_ctor {
    ($fname:ident, $op:expr, $ifexists:expr) => {
        pub fn $fname<I, S>(qualifier: &str, key: Key, values: I) -> Result<Function>
        where
            I: IntoIterator<Item = S>,
            S: Into<String>,
        {
            NewFunction(qualifier, $ifexists, $op, key, strings_to_values(values))
        }
    };
}

string_func_ctor!(NewStringEqualsFunc, Op::StringEquals, false);
string_func_ctor!(NewStringNotEqualsFunc, Op::StringNotEquals, false);
string_func_ctor!(NewStringEqualsIgnoreCaseFunc, Op::StringEqualsIgnoreCase, false);
string_func_ctor!(NewStringNotEqualsIgnoreCaseFunc, Op::StringNotEqualsIgnoreCase, false);
string_func_ctor!(NewStringLikeFunc, Op::StringLike, false);
string_func_ctor!(NewStringNotLikeFunc, Op::StringNotLike, false);
string_func_ctor!(NewBinaryEqualsFunc, Op::BinaryEquals, false);
string_func_ctor!(NewStringEqualsIfExistsFunc, Op::StringEquals, true);
string_func_ctor!(NewStringLikeIfExistsFunc, Op::StringLike, true);

/// NewIPAddressFunc - returns new IP address function.
pub fn NewIPAddressFunc(key: Key, ipNets: &[ipnet::IpNet]) -> Result<Function> {
    NewFunction(
        "",
        false,
        Op::IpAddress,
        key,
        strings_to_values(ipNets.iter().map(|n| n.to_string())),
    )
}

/// NewNotIPAddressFunc - returns new Not IP address function.
pub fn NewNotIPAddressFunc(key: Key, ipNets: &[ipnet::IpNet]) -> Result<Function> {
    NewFunction(
        "",
        false,
        Op::NotIpAddress,
        key,
        strings_to_values(ipNets.iter().map(|n| n.to_string())),
    )
}

/// NewNullFunc - returns new Null function.
pub fn NewNullFunc(key: Key, value: bool) -> Result<Function> {
    NewFunction(
        "",
        false,
        Op::Null,
        key,
        ValueSet(std::iter::once(Value::Bool(value)).collect()),
    )
}

/// NewBoolFunc - returns new Bool function.
pub fn NewBoolFunc(key: Key, value: &str) -> Result<Function> {
    NewFunction("", false, Op::Bool, key, strings_to_values(vec![value.to_string()]))
}

/// validate_parsed - `ok` tells whether the value parsed as the kind of value (`what`) the operator needs.
fn validate_parsed(ok: bool, what: &str, v: &Value) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(perr!("invalid {} '{}'", what, v))
    }
}

/// validate_ip_value - an IP address or a CIDR network.
fn validate_ip_value(s: &str) -> Result<()> {
    let ok = if s.contains('/') {
        s.parse::<ipnet::IpNet>().is_ok()
    } else {
        s.parse::<std::net::IpAddr>().is_ok()
    };
    if ok {
        Ok(())
    } else {
        Err(perr!("invalid IP address '{}'", s))
    }
}

/// validate_true_false - the `Null` / `Bool` operators accept only "true" or "false".
fn validate_true_false(what: &str, s: &str) -> Result<()> {
    if s == "true" || s == "false" {
        Ok(())
    } else {
        Err(perr!("invalid {} value '{}'", what, s))
    }
}

/// binary_equals - the policy value is base64; compares its decoded bytes with the request value.
fn binary_equals(rv: &str, fv: &str) -> bool {
    use base64::Engine;
    match base64::engine::general_purpose::STANDARD.decode(fv) {
        Ok(d) => d == rv.as_bytes(),
        Err(_) => false,
    }
}

/// bool_equals - both values are "true"/"false" (case-insensitive, trimmed) and equal.
fn bool_equals(rv: &str, fv: &str) -> bool {
    let a = rv.trim().to_ascii_lowercase();
    let b = fv.trim().to_ascii_lowercase();
    (a == "true" || a == "false") && a == b
}

/// cmp_numbers - applies `f` when both values parse as numbers, false otherwise.
fn cmp_numbers(rv: &str, fv: &str, f: impl Fn(f64, f64) -> bool) -> bool {
    match (parse_f64(rv), parse_f64(fv)) {
        (Some(a), Some(b)) => f(a, b),
        _ => false,
    }
}

/// cmp_times - applies `f` when both values parse as timestamps, false otherwise.
fn cmp_times(rv: &str, fv: &str, f: impl Fn(i128, i128) -> bool) -> bool {
    match (parse_time(rv), parse_time(fv)) {
        (Some(a), Some(b)) => f(a, b),
        _ => false,
    }
}

impl Function {
    fn validate(&self) -> Result<()> {
        if self.values.is_empty() {
            return Err(perr!("condition {} for key {} must have values", self.name(), self.key));
        }
        for v in self.values.iter() {
            self.validate_value(v)?;
        }
        Ok(())
    }

    /// validate_value - checks one policy value against the syntax required by the operator.
    fn validate_value(&self, v: &Value) -> Result<()> {
        match self.op {
            Op::IpAddress | Op::NotIpAddress => validate_ip_value(&v.String()),
            Op::Null => validate_true_false("Null", &v.String()),
            Op::Bool => validate_true_false("Bool", &v.String()),
            Op::NumericEquals
            | Op::NumericNotEquals
            | Op::NumericLessThan
            | Op::NumericLessThanEquals
            | Op::NumericGreaterThan
            | Op::NumericGreaterThanEquals => validate_parsed(parse_f64(&v.String()).is_some(), "number", v),
            Op::DateEquals
            | Op::DateNotEquals
            | Op::DateLessThan
            | Op::DateLessThanEquals
            | Op::DateGreaterThan
            | Op::DateGreaterThanEquals => validate_parsed(parse_time(&v.String()).is_some(), "date", v),
            Op::BinaryEquals => {
                use base64::Engine;
                validate_parsed(
                    base64::engine::general_purpose::STANDARD.decode(v.String()).is_ok(),
                    "base64 value",
                    v,
                )
            }
            _ => Ok(()),
        }
    }

    /// name - returns the full condition name, e.g. "ForAnyValue:StringLikeIfExists".
    pub fn name(&self) -> String {
        format!(
            "{}{}{}",
            self.qualifier.prefix(),
            self.op.name(),
            if self.ifExists { "IfExists" } else { "" }
        )
    }

    pub fn Name(&self) -> String {
        self.name()
    }

    /// key - returns condition key used in this function.
    pub fn key(&self) -> Key {
        self.key.clone()
    }

    pub fn Key(&self) -> Key {
        self.key.clone()
    }

    /// String - returns string representation of the function.
    pub fn String(&self) -> String {
        let mut vs: Vec<String> = self.values.iter().map(|v| v.String()).collect();
        vs.sort();
        format!("{}:{}:[{}]", self.name(), self.key, vs.join(","))
    }

    /// toMap - returns map representation of this function.
    pub fn toMap(&self) -> HashMap<Key, ValueSet> {
        let mut m = HashMap::new();
        m.insert(self.key.clone(), self.values.clone());
        m
    }

    pub fn Clone(&self) -> Function {
        self.clone()
    }

    /// positive predicate for one request value against one policy value.
    fn cmp1(&self, rv: &str, fv: &str) -> bool {
        match self.op {
            Op::StringEquals | Op::StringNotEquals | Op::ArnEquals | Op::ArnNotEquals => rv == fv,
            Op::StringEqualsIgnoreCase | Op::StringNotEqualsIgnoreCase => rv.to_lowercase() == fv.to_lowercase(),
            Op::StringLike | Op::StringNotLike | Op::ArnLike | Op::ArnNotLike => wildcard::Match(fv, rv),
            Op::BinaryEquals => binary_equals(rv, fv),
            Op::IpAddress | Op::NotIpAddress => ip_in(rv, fv),
            Op::Bool => bool_equals(rv, fv),
            Op::NumericEquals | Op::NumericNotEquals => cmp_numbers(rv, fv, |a, b| a == b),
            Op::NumericLessThan => cmp_numbers(rv, fv, |a, b| a < b),
            Op::NumericLessThanEquals => cmp_numbers(rv, fv, |a, b| a <= b),
            Op::NumericGreaterThan => cmp_numbers(rv, fv, |a, b| a > b),
            Op::NumericGreaterThanEquals => cmp_numbers(rv, fv, |a, b| a >= b),
            Op::DateEquals | Op::DateNotEquals => cmp_times(rv, fv, |a, b| a == b),
            Op::DateLessThan => cmp_times(rv, fv, |a, b| a < b),
            Op::DateLessThanEquals => cmp_times(rv, fv, |a, b| a <= b),
            Op::DateGreaterThan => cmp_times(rv, fv, |a, b| a > b),
            Op::DateGreaterThanEquals => cmp_times(rv, fv, |a, b| a >= b),
            Op::Null => false,
        }
    }

    /// evaluate - evaluates this condition function with given values.
    pub fn evaluate(&self, values: &HashMap<String, Vec<String>>) -> bool {
        let rvalues = getValuesByKey(values, &self.key.Name());

        if self.op == Op::Null {
            let want_null = self.values.iter().any(|v| v.String() == "true");
            return want_null == rvalues.is_empty();
        }
        if rvalues.is_empty() {
            return self.evaluate_absent();
        }

        let fvalues: Vec<String> = self.values.iter().map(|v| substitute(&v.String(), values)).collect();
        // P(rv): the request value matches any policy value.
        let p = |rv: &String| -> bool { fvalues.iter().any(|fv| self.cmp1(rv, fv)) };
        let negated = self.op.negated();
        match self.qualifier {
            Qualifier::None => rvalues.iter().any(|rv| p(rv)) != negated,
            Qualifier::ForAnyValue => rvalues.iter().any(|rv| p(rv) == !negated),
            Qualifier::ForAllValues => rvalues.iter().all(|rv| p(rv) == !negated),
        }
    }

    /// evaluate_absent - the result when the key is absent from the request.
    fn evaluate_absent(&self) -> bool {
        if self.ifExists {
            return true;
        }
        match self.qualifier {
            Qualifier::ForAllValues => true,
            Qualifier::ForAnyValue => false,
            Qualifier::None => self.op.negated(),
        }
    }

    /// Evaluate - public form of evaluate.
    pub fn Evaluate(&self, values: &HashMap<String, Vec<String>>) -> bool {
        self.evaluate(values)
    }
}

// ---- Functions ----

/// Functions - list of functions.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Functions(pub Vec<Function>);

impl Deref for Functions {
    type Target = Vec<Function>;
    fn deref(&self) -> &Vec<Function> {
        &self.0
    }
}
impl DerefMut for Functions {
    fn deref_mut(&mut self) -> &mut Vec<Function> {
        &mut self.0
    }
}
impl<'a> IntoIterator for &'a Functions {
    type Item = &'a Function;
    type IntoIter = std::slice::Iter<'a, Function>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}
impl IntoIterator for Functions {
    type Item = Function;
    type IntoIter = std::vec::IntoIter<Function>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

/// IntoFunctionList - variadic helper for `NewFunctions`.
pub trait IntoFunctionList {
    fn into_function_list(self) -> Vec<Function>;
}
impl IntoFunctionList for Function {
    fn into_function_list(self) -> Vec<Function> {
        vec![self]
    }
}
impl IntoFunctionList for Vec<Function> {
    fn into_function_list(self) -> Vec<Function> {
        self
    }
}
impl IntoFunctionList for Functions {
    fn into_function_list(self) -> Vec<Function> {
        self.0
    }
}
impl<const N: usize> IntoFunctionList for [Function; N] {
    fn into_function_list(self) -> Vec<Function> {
        self.into_iter().collect()
    }
}
impl IntoFunctionList for () {
    fn into_function_list(self) -> Vec<Function> {
        Vec::new()
    }
}

/// NewFunctions - returns new functions list.
pub fn NewFunctions<T: IntoFunctionList>(functions: T) -> Functions {
    Functions(functions.into_function_list())
}

impl Functions {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn IsEmpty(&self) -> bool {
        self.0.is_empty()
    }

    /// Evaluate - evaluates all functions with given values map. Each function is evaluated
    /// sequentially and next function is called only if current function succeeds.
    pub fn Evaluate(&self, values: &HashMap<String, Vec<String>>) -> bool {
        for f in self.0.iter() {
            if !f.evaluate(values) {
                return false;
            }
        }
        true
    }

    /// Keys - returns list of keys used in all functions.
    pub fn Keys(&self) -> KeySet {
        let mut set = KeySet::default();
        for f in self.0.iter() {
            set.Add(f.key.clone());
        }
        set
    }

    pub fn Clone(&self) -> Functions {
        self.clone()
    }

    /// Add - appends a function.
    pub fn Add(&mut self, f: Function) {
        self.0.push(f);
    }

    pub fn String(&self) -> String {
        let mut v: Vec<String> = self.0.iter().map(|f| f.String()).collect();
        v.sort();
        format!("{:?}", v)
    }
}

impl serde::Serialize for Functions {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        // { name: { key: [values] } }
        let mut nm: BTreeMap<String, BTreeMap<String, ValueSet>> = BTreeMap::new();
        for f in self.0.iter() {
            let e = nm.entry(f.name()).or_default();
            let ks = f.key.String();
            match e.get_mut(&ks) {
                Some(existing) => existing.0.extend(f.values.iter().cloned()),
                None => {
                    e.insert(ks, f.values.clone());
                }
            }
        }
        serde::Serialize::serialize(&nm, s)
    }
}

/// split_function_name - splits `[ForAnyValue:|ForAllValues:]Operator[IfExists]` into its parts.
fn split_function_name<E: de::Error>(name: &str) -> std::result::Result<(Qualifier, bool, Op), E> {
    let mut n: &str = name;
    let mut qualifier = Qualifier::None;
    if let Some(rest) = n.strip_prefix("ForAnyValue:") {
        qualifier = Qualifier::ForAnyValue;
        n = rest;
    } else if let Some(rest) = n.strip_prefix("ForAllValues:") {
        qualifier = Qualifier::ForAllValues;
        n = rest;
    }
    // silo-pkg condition.Names: the only "IfExists" operator is NumericGreaterThanIfExists and there are no Arn* operators
    let mut ifExists = false;
    if n == "NumericGreaterThanIfExists" {
        ifExists = true;
        n = "NumericGreaterThan";
    }
    match Op::parse(n) {
        Some(op) if !matches!(op, Op::ArnEquals | Op::ArnNotEquals | Op::ArnLike | Op::ArnNotLike) => Ok((qualifier, ifExists, op)),
        _ => Err(E::custom(format!("invalid condition name '{}'", name))),
    }
}

impl<'de> serde::Deserialize<'de> for Functions {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Functions, D::Error> {
        let raw: BTreeMap<String, BTreeMap<String, ValueSet>> = BTreeMap::deserialize(d)?;
        let mut out: Vec<Function> = Vec::new();
        for (name, keys) in raw {
            let (qualifier, ifExists, op) = split_function_name::<D::Error>(&name)?;
            for (k, values) in keys {
                let key = ParseKey(&k).map_err(|e| de::Error::custom(e.to_string()))?;
                let f = Function {
                    qualifier,
                    ifExists,
                    op,
                    key,
                    values,
                };
                f.validate().map_err(|e| de::Error::custom(e.to_string()))?;
                out.push(f);
            }
        }
        Ok(Functions(out))
    }
}
