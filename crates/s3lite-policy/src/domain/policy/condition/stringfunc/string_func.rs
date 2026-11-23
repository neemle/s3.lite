use base64::Engine as _;
use crate::domain::policy::condition::func::Function;
use crate::domain::policy::condition::key::Key;
use crate::domain::policy::condition::keyname::KeyName;
use crate::domain::policy::condition::keynames_gen::{
    COMMON_KEYS, S3_X_AMZ_CONTENT_SHA256, S3_X_AMZ_COPY_SOURCE, S3_X_AMZ_METADATA_DIRECTIVE,
    S3_X_AMZ_SERVER_SIDE_ENCRYPTION, S3_X_AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM,
};
use crate::domain::policy::condition::name::{
    BINARY_EQUALS, FOR_ALL_VALUES, Name, QUALIFIERS, STRING_EQUALS, STRING_EQUALS_IGNORE_CASE,
    STRING_LIKE, STRING_NOT_EQUALS, STRING_NOT_EQUALS_IGNORE_CASE, STRING_NOT_LIKE,
};
use crate::domain::policy::condition::value::{
    Value, ValueSet, get_values_by_key, new_string_value, new_value_set, path2_bucket_and_object,
};
use crate::domain::policy::gojson::{go_quote, go_string_from_bytes};
use crate::domain::policy::types::go_to_lower;
use s3lite_kernel::domain::kernel::wildcard;
use std::collections::HashMap;
use crate::domain::kernel::set::StringSet;
use crate::domain::policy::condition::stringfunc::bucket_name::check_valid_bucket_name;
use crate::domain::policy::condition::stringfunc::string_func_2::StringFunc;
use crate::domain::policy::condition::stringfunc::flags::Flags;
use crate::domain::policy::condition::stringfunc::constants::{BINARY, EQ, EQ_IGNORE_CASE, NE, NE_IGNORE_CASE};
use crate::domain::policy::condition::stringfunc::quantum::Quantum;

/// substitute - replaces the policy variables (${aws:username}, ${jwt:sub}, ...) of a condition value with the first
/// request value of the key; empty values are not supported for policy variables (Go indexes `rvalues[0]` and panics on an empty list;
/// here an empty list means no replacement).
pub(crate) fn substitute(text: &str, values: &HashMap<String, Vec<String>>) -> String {
    let mut text = text.to_string();
    for key in COMMON_KEYS.iter() {
        if let Some(first) = values.get(&key.name()).and_then(|entries| entries.first()).filter(|f| !f.is_empty()) {
            text = text.replace(&key.var_name(), first);
        }
    }
    text
}

/// like_decision - the outcome of one request value of a StringLike evaluation, if it already decides the result:
/// ForAllValues fails on the first value that does not match, any other qualifier succeeds on the first that does.
pub(super) fn like_decision(all: bool, matched: bool) -> Option<bool> {
    if all {
        (!matched).then_some(false)
    } else {
        matched.then_some(true)
    }
}

fn values_to_string_slice(n: &str, values: &ValueSet) -> std::result::Result<Vec<String>, String> {
    let mut out = Vec::new();
    for value in values.0.iter() {
        match value {
            Value::Str(text) => out.push(text.clone()),
            _ => return Err(format!("value must be a string for {} condition", n)),
        }
    }
    Ok(out)
}

fn invalid_value(text: &str, key: &KeyName, n: &str) -> String {
    format!("invalid value '{}' for '{}' for {} condition", text, key, n)
}

fn validate_copy_source(n: &str, text: &str) -> std::result::Result<(), String> {
    let (bucket, object) = path2_bucket_and_object(text);
    if object == "" {
        return Err(invalid_value(text, &S3_X_AMZ_COPY_SOURCE, n));
    }
    check_valid_bucket_name(&bucket)
}

fn validate_exact_values(n: &str, key: &Key, text: &str) -> std::result::Result<(), String> {
    let bad = if key.is(S3_X_AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM) {
        (text != "AES256").then_some(S3_X_AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM)
    } else if key.is(S3_X_AMZ_SERVER_SIDE_ENCRYPTION) {
        (text != "AES256" && text != "aws:kms").then_some(S3_X_AMZ_SERVER_SIDE_ENCRYPTION)
    } else if key.is(S3_X_AMZ_METADATA_DIRECTIVE) {
        (text != "COPY" && text != "REPLACE").then_some(S3_X_AMZ_METADATA_DIRECTIVE)
    } else {
        None
    };
    if let Some(k) = bad {
        return Err(invalid_value(text, &k, n));
    }
    if key.is(S3_X_AMZ_CONTENT_SHA256) && text == "" {
        return Err(format!("invalid empty value for '{}' for {} condition", S3_X_AMZ_CONTENT_SHA256, n));
    }
    Ok(())
}

fn validate_string_values(n: &str, key: &Key, values: &StringSet) -> std::result::Result<(), String> {
    for text in values.0.iter() {
        if key.is(S3_X_AMZ_COPY_SOURCE) {
            validate_copy_source(n, text)?;
        }
        if n == STRING_LIKE || n == STRING_NOT_LIKE {
            continue;
        }
        validate_exact_values(n, key, text)?;
    }
    Ok(())
}

fn new_string_func(n: &str, key: Key, values: &ValueSet, qualifier: &str, flags: Flags) -> std::result::Result<StringFunc, String> {
    let value_strings = values_to_string_slice(n, values)?;
    let sset = StringSet(value_strings.into_iter().collect());
    validate_string_values(n, &key, &sset)?;
    if qualifier != "" && !QUALIFIERS.contains(&qualifier) {
        return Err(format!("set qualifier must be {} or {}", FOR_ALL_VALUES, FOR_ALL_VALUES));
    }
    Ok(StringFunc {
        n: Name { name: n.to_string(), qualifier: qualifier.to_string() },
        k: key,
        values: sset,
        ignore_case: flags.ignore_case,
        base64: flags.base64,
        negate: flags.negate,
        like: n == STRING_LIKE || n == STRING_NOT_LIKE,
    })
}

pub(super) fn string_values(values: &[String]) -> ValueSet {
    new_value_set(values.iter().map(|text| Value::Str(text.clone())))
}

/// newStringEqualsFunc - returns new StringEquals function.
pub fn parse_string_equals_func(key: Key, values: &ValueSet, qualifier: &str) -> std::result::Result<Function, String> {
    new_string_func(STRING_EQUALS, key, values, qualifier, EQ).map(Function::Str)
}

/// newStringNotEqualsFunc - returns new StringNotEquals function.
pub fn parse_string_not_equals_func(key: Key, values: &ValueSet, qualifier: &str) -> std::result::Result<Function, String> {
    new_string_func(STRING_NOT_EQUALS, key, values, qualifier, NE).map(Function::Str)
}

/// newStringEqualsIgnoreCaseFunc - returns new StringEqualsIgnoreCase function.
pub fn parse_string_equals_ignore_case_func(key: Key, values: &ValueSet, qualifier: &str) -> std::result::Result<Function, String> {
    new_string_func(STRING_EQUALS_IGNORE_CASE, key, values, qualifier, EQ_IGNORE_CASE).map(Function::Str)
}

/// newStringNotEqualsIgnoreCaseFunc - returns new StringNotEqualsIgnoreCase function.
pub fn parse_string_not_equals_ignore_case_func(key: Key, values: &ValueSet, qualifier: &str) -> std::result::Result<Function, String> {
    new_string_func(STRING_NOT_EQUALS_IGNORE_CASE, key, values, qualifier, NE_IGNORE_CASE).map(Function::Str)
}

/// newStringLikeFunc - returns new StringLike function.
pub fn parse_string_like_func(key: Key, values: &ValueSet, qualifier: &str) -> std::result::Result<Function, String> {
    new_string_func(STRING_LIKE, key, values, qualifier, EQ).map(Function::Str)
}

/// newStringNotLikeFunc - returns new StringNotLike function.
pub fn parse_string_not_like_func(key: Key, values: &ValueSet, qualifier: &str) -> std::result::Result<Function, String> {
    new_string_func(STRING_NOT_LIKE, key, values, qualifier, NE).map(Function::Str)
}

/// newBinaryEqualsFunc - returns new BinaryEquals function.
pub fn parse_binary_equals_func(key: Key, values: &ValueSet, qualifier: &str) -> std::result::Result<Function, String> {
    let value_strings = values_to_string_slice(BINARY_EQUALS, values)?;
    new_binary_equals_func(qualifier, key, &value_strings)
}

/// NewBinaryEqualsFunc - returns new BinaryEquals function.
pub fn new_binary_equals_func(qualifier: &str, key: Key, values: &[String]) -> std::result::Result<Function, String> {
    let mut vset = new_value_set(std::iter::empty());
    for value in values {
        let data = go_base64_decode(value).map_err(|n| format!("illegal base64 data at input byte {}", n))?;
        vset.add_entry(Value::Str(go_string_from_bytes(&data)));
    }
    new_string_func(BINARY_EQUALS, key, &vset, qualifier, BINARY).map(Function::Str)
}

/// go_base64_decode - base64.StdEncoding.DecodeString; the error is the CorruptInputError offset.
pub fn go_base64_decode(text: &str) -> std::result::Result<Vec<u8>, usize> {
    let source = text.as_bytes();
    let mut out = Vec::with_capacity(source.len() / 4 * 3);
    let mut si = 0usize;
    while si < source.len() {
        si = decode_quantum(source, si, &mut out)?;
    }
    Ok(out)
}

fn b64_val(character: u8) -> Option<u32> {
    match character {
        b'A'..=b'Z' => Some((character - b'A') as u32),
        b'a'..=b'z' => Some((character - b'a') as u32 + 26),
        b'0'..=b'9' => Some((character - b'0') as u32 + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

fn skip_newlines(source: &[u8], mut si: usize) -> usize {
    while si < source.len() && (source[si] == b'\n' || source[si] == b'\r') {
        si += 1;
    }
    si
}

/// read_padding - after the first '=' of a quantum that has `j` symbols: the rest of the padding; the position
/// after it and where trailing garbage starts.
fn read_padding(source: &[u8], mut si: usize, j: usize) -> std::result::Result<(usize, Option<usize>), usize> {
    match j {
        0 | 1 => return Err(si - 1),
        2 => {
            si = skip_newlines(source, si);
            if si == source.len() {
                return Err(source.len());
            }
            if source[si] != b'=' {
                return Err(si - 1);
            }
            si += 1;
        }
        _ => {}
    }
    si = skip_newlines(source, si);
    Ok((si, (si < source.len()).then_some(si)))
}

/// read_quantum - Go's decodeQuantum up to the conversion: the symbols of the next quantum (StdEncoding, padded).
fn read_quantum(source: &[u8], mut si: usize) -> std::result::Result<Quantum, usize> {
    let mut quantum = Quantum { dbuf: [0; 4], dlen: 4, si, trailing: None };
    let mut j = 0usize;
    while j < 4 {
        if si == source.len() {
            return if j == 0 { Ok(Quantum { dlen: 0, si, ..quantum }) } else { Err(si - j) };
        }
        let character = source[si];
        si += 1;
        if let Some(value) = b64_val(character) {
            quantum.dbuf[j] = value;
            j += 1;
        } else if character == b'\n' || character == b'\r' {
            continue;
        } else if character != b'=' {
            return Err(si - 1);
        } else {
            let (next, trailing) = read_padding(source, si, j)?;
            return Ok(Quantum { dlen: j, si: next, trailing, ..quantum });
        }
    }
    quantum.si = si;
    Ok(quantum)
}

/// decode_quantum - Go's (*Encoding).decodeQuantum for StdEncoding (padding, not strict): appends up to 3 bytes.
fn decode_quantum(source: &[u8], si: usize, out: &mut Vec<u8>) -> std::result::Result<usize, usize> {
    let quantum = read_quantum(source, si)?;
    if quantum.dlen == 0 {
        return Ok(quantum.si);
    }
    let value = (quantum.dbuf[0] << 18) | (quantum.dbuf[1] << 12) | (quantum.dbuf[2] << 6) | quantum.dbuf[3];
    let bytes = [(value >> 16) as u8, (value >> 8) as u8, value as u8];
    out.extend_from_slice(&bytes[..quantum.dlen - 1]);
    match quantum.trailing {
        Some(error) => Err(error),
        None => Ok(quantum.si),
    }
}
