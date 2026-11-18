//! The errors of the codec and the field-path context of nested decodes.
use anyhow::Error;
use std::fmt;

/// Too few bytes are left to read the object (the decoded slice is cut short).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ShortBytes;

impl fmt::Display for ShortBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "msgp: too few bytes left to read object")
    }
}
impl std::error::Error for ShortBytes {}

pub fn err_short_bytes() -> Error {
    Error::new(ShortBytes)
}

/// A fixed-size array of the wrong size was decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArrayError {
    pub wanted: u32,
    pub got: u32,
}

impl fmt::Display for ArrayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "msgp: wanted array of size {}; got {}", self.wanted, self.got)
    }
}
impl std::error::Error for ArrayError {}

/// A decode method met an object of another type.
#[derive(Debug, Clone, PartialEq, Eq)]
struct TypeError {
    method: &'static str,
    encoded: &'static str,
}

impl fmt::Display for TypeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "msgp: attempted to decode type {:?} with method for {:?}", self.encoded, self.method)
    }
}
impl std::error::Error for TypeError {}

/// A decoded integer does not fit the requested signed type.
#[derive(Debug, Clone, PartialEq, Eq)]
struct IntOverflow {
    value: i64,
    failed_bitsize: u8,
}

impl fmt::Display for IntOverflow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "msgp: {} overflows int{}", self.value, self.failed_bitsize)
    }
}
impl std::error::Error for IntOverflow {}

/// A decoded unsigned integer does not fit the requested type.
#[derive(Debug, Clone, PartialEq, Eq)]
struct UintOverflow {
    value: u64,
    failed_bitsize: u8,
}

impl fmt::Display for UintOverflow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "msgp: {} overflows uint{}", self.value, self.failed_bitsize)
    }
}
impl std::error::Error for UintOverflow {}

/// A negative integer was decoded into an unsigned type.
#[derive(Debug, Clone, PartialEq, Eq)]
struct UintBelowZero {
    value: i64,
}

impl fmt::Display for UintBelowZero {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "msgp: attempted to cast int {} to unsigned", self.value)
    }
}
impl std::error::Error for UintBelowZero {}

/// `skip` followed the nesting deeper than the limit.
#[derive(Debug, Clone, Copy)]
struct RecursionError;

impl fmt::Display for RecursionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "msgp: recursion limit reached")
    }
}
impl std::error::Error for RecursionError {}

pub(crate) fn int_overflow(value: i64, failed_bitsize: u8) -> Error {
    Error::new(IntOverflow { value, failed_bitsize })
}

pub(crate) fn uint_overflow(value: u64, failed_bitsize: u8) -> Error {
    Error::new(UintOverflow { value, failed_bitsize })
}

pub(crate) fn uint_below_zero(value: i64) -> Error {
    Error::new(UintBelowZero { value })
}

pub(crate) fn recursion_error() -> Error {
    Error::new(RecursionError)
}

/// The message-pack type name of the object a marker byte starts.
fn type_name(marker: u8) -> &'static str {
    match marker {
        0x00..=0x7f | 0xd0..=0xd3 | 0xe0..=0xff => "int",
        0x80..=0x8f | 0xde | 0xdf => "map",
        0x90..=0x9f | 0xdc | 0xdd => "array",
        0xa0..=0xbf | 0xd9..=0xdb => "str",
        0xc0 => "nil",
        0xc2 | 0xc3 => "bool",
        0xc4..=0xc6 => "bin",
        0xc7..=0xc9 | 0xd4..=0xd8 => "ext",
        0xca => "float32",
        0xcb => "float64",
        0xcc..=0xcf => "uint",
        0xc1 => "<invalid>",
    }
}

/// The error of a decode method named `method` that met the object starting with `marker`.
pub(crate) fn type_err(method: &'static str, marker: u8) -> Error {
    Error::new(TypeError { method, encoded: type_name(marker) })
}

/// The context (field path) in which the underlying error occurred.
#[derive(Debug)]
struct WrappedError {
    cause: Error,
    context: Vec<String>,
}

impl fmt::Display for WrappedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at {}", self.cause, self.context.join("/"))
    }
}

impl std::error::Error for WrappedError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.cause.as_ref())
    }
}

/// Wraps an error with the field path it occurred in; an error that is wrapped already gets the new (outer) path in front.
pub fn wrap_error(error: Error, context: &[&str]) -> Error {
    if context.is_empty() {
        return error;
    }
    let mut path: Vec<String> = context.iter().map(ToString::to_string).collect();
    match error.downcast::<WrappedError>() {
        Ok(mut wrapped) => {
            path.append(&mut wrapped.context);
            wrapped.context = path;
            Error::new(wrapped)
        }
        Err(cause) => Error::new(WrappedError { cause, context: path }),
    }
}
