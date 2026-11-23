use crate::internal::s3select::sql::timestamp_text::{Time, format_sql_timestamp, parse_sql_timestamp};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use crate::internal::s3select::sql::value_contrib::timestamp_compare;
use crate::internal::s3select::sql::errors::err_invalid_data_type;
use crate::internal::s3select::sql::evaluate::FLOAT_CMP_TOLERANCE;
use crate::internal::s3select::sql::value::value_data::ValueData;
use crate::internal::s3select::sql::value::value::Value;

pub(crate) fn err_arith_mismatched_types() -> Error { anyhow!("cannot perform arithmetic on mismatched types") }

pub(crate) fn err_arith_invalid_operator() -> Error { anyhow!("invalid arithmetic operator") }

pub(crate) fn err_arith_divide_by_zero() -> Error { anyhow!("cannot divide by 0") }

pub(crate) fn err_cmp_mismatched_types() -> Error { anyhow!("cannot compare values of different types") }

pub(crate) fn err_cmp_invalid_bool_operator() -> Error { anyhow!("invalid comparison operator for boolean arguments") }

// formatFloatSpecial formats NaN, the infinities and the zeros; None for every other float.
fn format_float_special(f: f64) -> Option<String> {
    if f.is_nan() {
        Some("NaN".to_string())
    } else if f.is_infinite() {
        Some(if f > 0.0 { "+Inf" } else { "-Inf" }.to_string())
    } else if f == 0.0 {
        Some(if f.is_sign_negative() { "-0" } else { "0" }.to_string())
    } else {
        None
    }
}

// formatFloatExp formats the shortest decimal digits as d.ddde+XX.
fn format_float_exp(digits: &str, exp: i32) -> String {
    let mut out = String::from(&digits[0..1]);
    if digits.len() > 1 {
        out.push('.');
        out.push_str(&digits[1..]);
    }
    out.push('e');
    out.push(if exp < 0 { '-' } else { '+' });
    out.push_str(&format!("{:02}", exp.abs()));
    out
}

// formatFloatLarge formats the digits of a number >= 1 without an exponent.
fn format_float_large(digits: &str, exp: i32) -> String {
    let ip = (exp + 1) as usize;
    if digits.len() <= ip {
        return format!("{digits}{}", "0".repeat(ip - digits.len()));
    }
    format!("{}.{}", &digits[..ip], &digits[ip..])
}

// formatFloatSmall formats the digits of a number < 1 without an exponent.
fn format_float_small(digits: &str, exp: i32) -> String {
    format!("0.{}{digits}", "0".repeat((-exp - 1) as usize))
}

// formatFloatG emulates strconv.FormatFloat(f, 'g', -1, 64) (also what fmt's %v uses for float64).
pub(crate) fn format_float_g(f: f64) -> String {
    if let Some(special) = format_float_special(f) {
        return special;
    }
    let text = format!("{:e}", f.abs());
    // ({:e} always has an exponent)
    let (mant, exp) = text.split_once('e').unwrap_or((text.as_str(), "0"));
    let exp: i32 = exp.parse().unwrap_or_default();
    let digits: String = mant.chars().filter(|character| *character != '.').collect();
    let eprec = 6;
    let body = if exp < -4 || exp >= eprec {
        format_float_exp(&digits, exp)
    } else if exp >= 0 {
        format_float_large(&digits, exp)
    } else {
        format_float_small(&digits, exp)
    };
    if f < 0.0 { format!("-{body}") } else { body }
}

// marshalArrayJSON marshals the elements as a JSON array.
pub(super) fn marshal_array_json(items: &[Value]) -> Result<Vec<u8>> {
    items.iter().map(Value::marshal_json).collect::<Result<Vec<_>>>().map(|elements| {
        let mut out = vec![b'['];
        out.extend(elements.join(&b','));
        out.push(b']');
        out
    })
}

// FromFloat creates a Value from a number
pub(crate) fn from_float(f: f64) -> Box<Value> {
    Box::new(Value { value: ValueData::Float64(f) })
}

// FromInt creates a Value from an int
pub(crate) fn from_int(f: i64) -> Box<Value> {
    Box::new(Value { value: ValueData::Int64(f) })
}

// FromString creates a Value from a string
pub(crate) fn from_string(str: &str) -> Box<Value> {
    Box::new(Value { value: ValueData::String(str.to_string()) })
}

// FromBool creates a Value from a bool
pub(crate) fn from_bool(flag: bool) -> Box<Value> {
    Box::new(Value { value: ValueData::Bool(flag) })
}

// FromTimestamp creates a Value from a timestamp
pub(crate) fn from_timestamp(timestamp: Time) -> Box<Value> {
    Box::new(Value { value: ValueData::Time(timestamp) })
}

// FromNull creates a Value with Null value
pub(crate) fn from_null() -> Box<Value> {
    Box::new(Value { value: ValueData::Nil })
}

// FromMissing creates a Value with Missing value
pub(crate) fn from_missing() -> Box<Value> {
    Box::new(Value { value: ValueData::Missing })
}

// FromBytes creates a Value from a []byte
pub(crate) fn from_bytes(bytes: Vec<u8>) -> Box<Value> {
    Box::new(Value { value: ValueData::Bytes(bytes) })
}

// FromArray creates a Value from an array of values.
pub(crate) fn from_array(items: Vec<Value>) -> Box<Value> {
    Box::new(Value { value: ValueData::Array(items) })
}

// csvArrayString - the JSON form of an array, with the elements that fail to marshal left out.
pub(super) fn csv_array_string(x: &[Value]) -> String {
    // b, _ := json.Marshal(x)
    let mut out = vec![b'['];
    for (i, element) in x.iter().enumerate() {
        if i > 0 {
            out.push(b',');
        }
        if let Ok(byte) = element.marshal_json() {
            out.extend(byte);
        }
    }
    out.push(b']');
    String::from_utf8_lossy(&out).into_owned()
}

pub(crate) fn infer_types_for_cmp(left: &mut Value, right: &mut Value) -> Result<()> {
    match (left.to_bytes().is_some(), right.to_bytes().is_some()) {
        // Both Values already have types
        (false, false) => Ok(()),
        (true, true) => {
            infer_both_untyped(left, right);
            Ok(())
        }
        (true, false) => infer_untyped_against(left, right),
        // swap arguments to avoid repeating code
        (false, true) => infer_types_for_cmp(right, left),
    }
}

// inferBothUntyped - both Values are untyped so try the types in order: int, float, bool, string
fn infer_both_untyped(left: &mut Value, right: &mut Value) {
    if infer_numeric_pair(left, right) {
        return;
    }

    // Not numeric types at this point.

    // Check for bool inference
    if let (Some(b_a), Some(b_b)) = (left.bytes_to_bool(), right.bytes_to_bool()) {
        left.set_bool(b_a);
        right.set_bool(b_b);
        return;
    }

    // Fallback to string
    let s_a = left.bytes_to_string();
    let s_b = right.bytes_to_string();
    left.set_string(s_a);
    right.set_string(s_b);
}

// inferNumericPair infers numbers for two untyped values; false if they are not both numeric. (Go also has the
// combination of an int and a float: it is never reached, as everything that is an int is a float too.)
fn infer_numeric_pair(left: &mut Value, right: &mut Value) -> bool {
    // Check for numeric inference
    if let (Some(i_a), Some(i_b)) = (left.bytes_to_int(), right.bytes_to_int()) {
        left.set_int(i_a);
        right.set_int(i_b);
        return true;
    }

    if let (Some(f_a), Some(f_b)) = (left.bytes_to_float(), right.bytes_to_float()) {
        left.set_float(f_a);
        right.set_float(f_b);
        return true;
    }
    false
}

// inferUntypedAgainst - `a` is untyped (bytes), but `b` has a fixed type.
fn infer_untyped_against(left: &mut Value, right: &Value) -> Result<()> {
    match &right.value {
        ValueData::String(_) => {
            let text = left.bytes_to_string();
            left.set_string(text);
        }

        ValueData::Int64(_) | ValueData::Float64(_) => {
            if let Some(i_a) = left.bytes_to_int() {
                left.set_int(i_a);
            } else if let Some(f_a) = left.bytes_to_float() {
                left.set_float(f_a);
            } else {
                return Err(anyhow!("Could not convert {} to a number", go_bytes_string(&left.to_bytes().unwrap_or_default())));
            }
        }

        ValueData::Bool(_) => {
            let Some(b_a) = left.bytes_to_bool() else {
                return Err(anyhow!("Could not convert {} to a boolean", go_bytes_string(&left.to_bytes().unwrap_or_default())));
            };
            left.set_bool(b_a);
        }

        _ => return Err(err_cmp_mismatched_types()),
    }
    Ok(())
}

// goBytesString - fmt.Sprintf("%#v", []byte(text)).
fn go_bytes_string(bytes: &[u8]) -> String {
    let parts: Vec<String> = bytes.iter().map(|byte| format!("0x{byte:x}")).collect();
    format!("[]byte{{{}}}", parts.join(", "))
}

pub(crate) fn infer_type_for_arith_op(value: &mut Value) -> Result<()> {
    let ValueData::Bytes(bytes) = &value.value else { return Ok(()) };
    let text = String::from_utf8_lossy(bytes).into_owned();

    if let Some(i) = value.bytes_to_int() {
        value.set_int(i);
        return Ok(());
    }

    if let Some(f) = value.bytes_to_float() {
        value.set_float(f);
        return Ok(());
    }
    let error = anyhow!("Could not convert {text:?} to a number");
    Err(err_invalid_data_type(error).into())
}
