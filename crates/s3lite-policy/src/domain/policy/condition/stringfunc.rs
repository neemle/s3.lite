//! String condition functions: StringEquals, StringNotEquals, ...IgnoreCase, StringLike, StringNotLike, BinaryEquals
//! (stringfunc.go).
use super::*;
use crate::domain::kernel::set::StringSet;

/// substitute - replaces the policy variables (${aws:username}, ${jwt:sub}, ...) of a condition value with the first
/// request value of the key; empty values are not supported for policy variables (Go indexes `rvalues[0]` and panics on an empty list;
/// here an empty list means no replacement).
pub fn substitute(v: &str, values: &HashMap<String, Vec<String>>) -> String {
    let mut v = v.to_string();
    for key in CommonKeys.iter() {
        if let Some(first) = values.get(&key.Name()).and_then(|r| r.first()).filter(|f| !f.is_empty()) {
            v = v.replace(&key.VarName(), first);
        }
    }
    v
}

/// like_decision - the outcome of one request value of a StringLike evaluation, if it already decides the result:
/// ForAllValues fails on the first value that does not match, any other qualifier succeeds on the first that does.
fn like_decision(all: bool, matched: bool) -> Option<bool> {
    if all {
        (!matched).then_some(false)
    } else {
        matched.then_some(true)
    }
}

/// StringFunc - the string conditions share this representation; `like` selects the wildcard evaluation.
#[derive(Clone, Debug, PartialEq)]
pub struct StringFunc {
    pub n: Name,
    pub k: Key,
    pub values: StringSet,
    pub ignoreCase: bool,
    pub base64: bool,
    pub negate: bool,
    pub like: bool,
}

impl StringFunc {
    fn eval_set(&self, values: &HashMap<String, Vec<String>>) -> bool {
        let mut rvalues = StringSet(getValuesByKey(values, &self.k).into_iter().collect());
        let mut fvalues = self.values.ApplyFunc(|v| substitute(v, values));
        if self.ignoreCase {
            rvalues = rvalues.ApplyFunc(go_to_lower);
            fvalues = fvalues.ApplyFunc(go_to_lower);
        }
        let ivalues = rvalues.Intersection(&fvalues);
        if self.n.qualifier == forAllValues {
            return rvalues.IsEmpty() || rvalues.Equals(&ivalues);
        }
        !ivalues.IsEmpty()
    }

    fn eval_like(&self, values: &HashMap<String, Vec<String>>) -> bool {
        let rvalues = getValuesByKey(values, &self.k);
        let fvalues = self.values.ApplyFunc(|v| substitute(v, values));
        let all = self.n.qualifier == forAllValues;
        for v in rvalues.iter() {
            let matched = !fvalues.FuncMatch(wildcard::Match, v).IsEmpty();
            if let Some(result) = like_decision(all, matched) {
                return result;
            }
        }
        all
    }

    /// evaluate - evaluates this condition function with given values.
    pub fn evaluate(&self, values: &HashMap<String, Vec<String>>) -> bool {
        let result = if self.like { self.eval_like(values) } else { self.eval_set(values) };
        if self.negate {
            return !result;
        }
        result
    }

    /// String - string representation (equality and statement hashing use it).
    pub fn String(&self) -> String {
        let quoted: Vec<String> = self.values.0.iter().map(|v| go_quote(v)).collect();
        format!("{}:{}:[{}]", self.n, self.k, quoted.join(" "))
    }

    /// toMap - map representation of this function.
    pub fn toMap(&self) -> HashMap<Key, ValueSet> {
        let mut m = HashMap::new();
        if !self.k.IsValid() {
            return m;
        }
        let mut values = NewValueSet(std::iter::empty());
        for value in self.values.0.iter() {
            if self.base64 {
                values.Add(NewStringValue(&base64::engine::general_purpose::STANDARD.encode(value.as_bytes())));
            } else {
                values.Add(NewStringValue(value));
            }
        }
        m.insert(self.k.clone(), values);
        m
    }
}

fn valuesToStringSlice(n: &str, values: &ValueSet) -> std::result::Result<Vec<String>, String> {
    let mut out = Vec::new();
    for value in values.0.iter() {
        match value {
            Value::Str(s) => out.push(s.clone()),
            _ => return Err(format!("value must be a string for {} condition", n)),
        }
    }
    Ok(out)
}

fn invalid_value(s: &str, key: &KeyName, n: &str) -> String {
    format!("invalid value '{}' for '{}' for {} condition", s, key, n)
}

fn validate_copy_source(n: &str, s: &str) -> std::result::Result<(), String> {
    let (bucket, object) = path2BucketAndObject(s);
    if object == "" {
        return Err(invalid_value(s, &S3XAmzCopySource, n));
    }
    check_valid_bucket_name(&bucket)
}

fn validate_exact_values(n: &str, key: &Key, s: &str) -> std::result::Result<(), String> {
    let bad = if key.Is(S3XAmzServerSideEncryptionCustomerAlgorithm) {
        (s != "AES256").then_some(S3XAmzServerSideEncryptionCustomerAlgorithm)
    } else if key.Is(S3XAmzServerSideEncryption) {
        (s != "AES256" && s != "aws:kms").then_some(S3XAmzServerSideEncryption)
    } else if key.Is(S3XAmzMetadataDirective) {
        (s != "COPY" && s != "REPLACE").then_some(S3XAmzMetadataDirective)
    } else {
        None
    };
    if let Some(k) = bad {
        return Err(invalid_value(s, &k, n));
    }
    if key.Is(S3XAmzContentSha256) && s == "" {
        return Err(format!("invalid empty value for '{}' for {} condition", S3XAmzContentSha256, n));
    }
    Ok(())
}

fn validateStringValues(n: &str, key: &Key, values: &StringSet) -> std::result::Result<(), String> {
    for s in values.0.iter() {
        if key.Is(S3XAmzCopySource) {
            validate_copy_source(n, s)?;
        }
        if n == stringLike || n == stringNotLike {
            continue;
        }
        validate_exact_values(n, key, s)?;
    }
    Ok(())
}

/// Flags - how a string condition compares: ignoring case, over base64 decoded values, negating the result.
#[derive(Clone, Copy)]
struct Flags {
    ignoreCase: bool,
    base64: bool,
    negate: bool,
}

const EQ: Flags = Flags { ignoreCase: false, base64: false, negate: false };
const NE: Flags = Flags { ignoreCase: false, base64: false, negate: true };
const EQ_IGNORE_CASE: Flags = Flags { ignoreCase: true, base64: false, negate: false };
const NE_IGNORE_CASE: Flags = Flags { ignoreCase: true, base64: false, negate: true };
const BINARY: Flags = Flags { ignoreCase: false, base64: true, negate: false };

fn newStringFunc(n: &str, key: Key, values: &ValueSet, qualifier: &str, flags: Flags) -> std::result::Result<StringFunc, String> {
    let valueStrings = valuesToStringSlice(n, values)?;
    let sset = StringSet(valueStrings.into_iter().collect());
    validateStringValues(n, &key, &sset)?;
    if qualifier != "" && !Qualifiers.contains(&qualifier) {
        return Err(format!("set qualifier must be {} or {}", forAllValues, forAllValues));
    }
    Ok(StringFunc {
        n: Name { name: n.to_string(), qualifier: qualifier.to_string() },
        k: key,
        values: sset,
        ignoreCase: flags.ignoreCase,
        base64: flags.base64,
        negate: flags.negate,
        like: n == stringLike || n == stringNotLike,
    })
}

fn string_values(values: &[String]) -> ValueSet {
    NewValueSet(values.iter().map(|v| Value::Str(v.clone())))
}

/// newStringEqualsFunc - returns new StringEquals function.
pub fn newStringEqualsFunc(key: Key, values: &ValueSet, qualifier: &str) -> std::result::Result<Function, String> {
    newStringFunc(stringEquals, key, values, qualifier, EQ).map(Function::Str)
}

/// newStringNotEqualsFunc - returns new StringNotEquals function.
pub fn newStringNotEqualsFunc(key: Key, values: &ValueSet, qualifier: &str) -> std::result::Result<Function, String> {
    newStringFunc(stringNotEquals, key, values, qualifier, NE).map(Function::Str)
}

/// newStringEqualsIgnoreCaseFunc - returns new StringEqualsIgnoreCase function.
pub fn newStringEqualsIgnoreCaseFunc(key: Key, values: &ValueSet, qualifier: &str) -> std::result::Result<Function, String> {
    newStringFunc(stringEqualsIgnoreCase, key, values, qualifier, EQ_IGNORE_CASE).map(Function::Str)
}

/// newStringNotEqualsIgnoreCaseFunc - returns new StringNotEqualsIgnoreCase function.
pub fn newStringNotEqualsIgnoreCaseFunc(key: Key, values: &ValueSet, qualifier: &str) -> std::result::Result<Function, String> {
    newStringFunc(stringNotEqualsIgnoreCase, key, values, qualifier, NE_IGNORE_CASE).map(Function::Str)
}

/// newStringLikeFunc - returns new StringLike function.
pub fn newStringLikeFunc(key: Key, values: &ValueSet, qualifier: &str) -> std::result::Result<Function, String> {
    newStringFunc(stringLike, key, values, qualifier, EQ).map(Function::Str)
}

/// newStringNotLikeFunc - returns new StringNotLike function.
pub fn newStringNotLikeFunc(key: Key, values: &ValueSet, qualifier: &str) -> std::result::Result<Function, String> {
    newStringFunc(stringNotLike, key, values, qualifier, NE).map(Function::Str)
}

/// newBinaryEqualsFunc - returns new BinaryEquals function.
pub fn newBinaryEqualsFunc(key: Key, values: &ValueSet, qualifier: &str) -> std::result::Result<Function, String> {
    let valueStrings = valuesToStringSlice(binaryEquals, values)?;
    NewBinaryEqualsFunc(qualifier, key, &valueStrings)
}

/// NewBinaryEqualsFunc - returns new BinaryEquals function.
pub fn NewBinaryEqualsFunc(qualifier: &str, key: Key, values: &[String]) -> std::result::Result<Function, String> {
    let mut vset = NewValueSet(std::iter::empty());
    for value in values {
        let data = go_base64_decode(value).map_err(|n| format!("illegal base64 data at input byte {}", n))?;
        vset.Add(Value::Str(go_string_from_bytes(&data)));
    }
    newStringFunc(binaryEquals, key, &vset, qualifier, BINARY).map(Function::Str)
}

macro_rules! string_ctor {
    ($(#[$m:meta])* $fname:ident, $ctor:ident) => {
        $(#[$m])*
        pub fn $fname(qualifier: &str, key: Key, values: &[String]) -> std::result::Result<Function, String> {
            $ctor(key, &string_values(values), qualifier)
        }
    };
}

string_ctor!(
    /// NewStringEqualsFunc - returns new StringEquals function.
    NewStringEqualsFunc,
    newStringEqualsFunc
);
string_ctor!(
    /// NewStringNotEqualsFunc - returns new StringNotEquals function.
    NewStringNotEqualsFunc,
    newStringNotEqualsFunc
);
string_ctor!(
    /// NewStringEqualsIgnoreCaseFunc - returns new StringEqualsIgnoreCase function.
    NewStringEqualsIgnoreCaseFunc,
    newStringEqualsIgnoreCaseFunc
);
string_ctor!(
    /// NewStringNotEqualsIgnoreCaseFunc - returns new StringNotEqualsIgnoreCase function.
    NewStringNotEqualsIgnoreCaseFunc,
    newStringNotEqualsIgnoreCaseFunc
);
string_ctor!(
    /// NewStringLikeFunc - returns new StringLike function.
    NewStringLikeFunc,
    newStringLikeFunc
);
string_ctor!(
    /// NewStringNotLikeFunc - returns new StringNotLike function.
    NewStringNotLikeFunc,
    newStringNotLikeFunc
);

/// go_base64_decode - base64.StdEncoding.DecodeString; the error is the CorruptInputError offset.
pub fn go_base64_decode(s: &str) -> std::result::Result<Vec<u8>, usize> {
    let src = s.as_bytes();
    let mut out = Vec::with_capacity(src.len() / 4 * 3);
    let mut si = 0usize;
    while si < src.len() {
        si = decode_quantum(src, si, &mut out)?;
    }
    Ok(out)
}

fn b64_val(c: u8) -> Option<u32> {
    match c {
        b'A'..=b'Z' => Some((c - b'A') as u32),
        b'a'..=b'z' => Some((c - b'a') as u32 + 26),
        b'0'..=b'9' => Some((c - b'0') as u32 + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

fn skip_newlines(src: &[u8], mut si: usize) -> usize {
    while si < src.len() && (src[si] == b'\n' || src[si] == b'\r') {
        si += 1;
    }
    si
}

/// Quantum - up to four base64 symbols read from the input: their values, how many there were and where the
/// input went on (and whether garbage follows the padding).
struct Quantum {
    dbuf: [u32; 4],
    dlen: usize,
    si: usize,
    trailing: Option<usize>,
}

/// read_padding - after the first '=' of a quantum that has `j` symbols: the rest of the padding; the position
/// after it and where trailing garbage starts.
fn read_padding(src: &[u8], mut si: usize, j: usize) -> std::result::Result<(usize, Option<usize>), usize> {
    match j {
        0 | 1 => return Err(si - 1),
        2 => {
            si = skip_newlines(src, si);
            if si == src.len() {
                return Err(src.len());
            }
            if src[si] != b'=' {
                return Err(si - 1);
            }
            si += 1;
        }
        _ => {}
    }
    si = skip_newlines(src, si);
    Ok((si, (si < src.len()).then_some(si)))
}

/// read_quantum - Go's decodeQuantum up to the conversion: the symbols of the next quantum (StdEncoding, padded).
fn read_quantum(src: &[u8], mut si: usize) -> std::result::Result<Quantum, usize> {
    let mut q = Quantum { dbuf: [0; 4], dlen: 4, si, trailing: None };
    let mut j = 0usize;
    while j < 4 {
        if si == src.len() {
            return if j == 0 { Ok(Quantum { dlen: 0, si, ..q }) } else { Err(si - j) };
        }
        let c = src[si];
        si += 1;
        if let Some(v) = b64_val(c) {
            q.dbuf[j] = v;
            j += 1;
        } else if c == b'\n' || c == b'\r' {
            continue;
        } else if c != b'=' {
            return Err(si - 1);
        } else {
            let (next, trailing) = read_padding(src, si, j)?;
            return Ok(Quantum { dlen: j, si: next, trailing, ..q });
        }
    }
    q.si = si;
    Ok(q)
}

/// decode_quantum - Go's (*Encoding).decodeQuantum for StdEncoding (padding, not strict): appends up to 3 bytes.
fn decode_quantum(src: &[u8], si: usize, out: &mut Vec<u8>) -> std::result::Result<usize, usize> {
    let q = read_quantum(src, si)?;
    if q.dlen == 0 {
        return Ok(q.si);
    }
    let val = (q.dbuf[0] << 18) | (q.dbuf[1] << 12) | (q.dbuf[2] << 6) | q.dbuf[3];
    let bytes = [(val >> 16) as u8, (val >> 8) as u8, val as u8];
    out.extend_from_slice(&bytes[..q.dlen - 1]);
    match q.trailing {
        Some(e) => Err(e),
        None => Ok(q.si),
    }
}

/// check_valid_bucket_name - s3utils.CheckValidBucketName of S3 client (the error is its message).
pub fn check_valid_bucket_name(bucketName: &str) -> std::result::Result<(), String> {
    static VALID: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"^[A-Za-z0-9][A-Za-z0-9.\-_:]{1,61}[A-Za-z0-9]$").unwrap());
    static IP: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^([0-9]+\.){3}[0-9]+$").unwrap());
    if bucketName.trim() == "" {
        return Err("Bucket name cannot be empty".to_string());
    }
    if bucketName.contains('/') || bucketName.contains('\\') {
        return Err("Bucket name cannot contain path separators".to_string());
    }
    if bucketName == "." || bucketName == ".." {
        return Err("Bucket name cannot be a relative path element".to_string());
    }
    if bucketName.len() < 3 {
        return Err("Bucket name cannot be shorter than 3 characters".to_string());
    }
    if bucketName.len() > 63 {
        return Err("Bucket name cannot be longer than 63 characters".to_string());
    }
    if IP.is_match(bucketName) {
        return Err("Bucket name cannot be an ip address".to_string());
    }
    if bucketName.contains("..") || bucketName.contains(".-") || bucketName.contains("-.") {
        return Err("Bucket name contains invalid characters".to_string());
    }
    if !VALID.is_match(bucketName) {
        return Err("Bucket name contains invalid characters".to_string());
    }
    Ok(())
}
