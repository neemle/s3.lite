//! encoding/json's way of filling a struct, as far as `quick.LoadConfig` shows it (DOS-83): JSON object keys are matched to the
//! field names case insensitively (an exact match wins), a JSON array is not a struct, and every type mismatch is an
//! `UnmarshalTypeError` whose text names the Go type: `int`, `string`, `bool`, `float64`, `main.Inner`, `[]string`,
//! `map[string]string`.
//!
//! serde has no reflection, so the Go type names come from the `Deserializer` calls the visitor makes: `deserialize_i64` is a Go
//! int, `deserialize_struct(name, ..)` a struct (qualified with the Go package derived from the Rust module path), and for a
//! slice or map the element type is learned by letting the visitor run against a recording deserializer (`Probe`).
use serde::de::{self, DeserializeSeed, Deserializer, IntoDeserializer, MapAccess, SeqAccess, Visitor};
use serde_json::Value;
use std::cell::RefCell;

#[cfg(test)]
mod tests;

/// The error of the decoder: the final message (Go's text for type errors).
#[derive(Debug)]
pub(crate) struct DeErr(pub String);

impl std::fmt::Display for DeErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for DeErr {}

impl de::Error for DeErr {
    fn custom<T: std::fmt::Display>(message: T) -> DeErr {
        DeErr(message.to_string())
    }
}

/// How struct types are named in messages: the Go package.
pub(crate) struct Names {
    pub pkg: String,
}

impl Names {
    /// The package a Rust type belongs to in the Go tree: `crate::cmd::file::T` is `cmd.T`, `crate::internal::config::T` is
    /// `config.T`, a type at the root of a crate (a test binary) is `main.T`.
    pub(crate) fn for_type<T: ?Sized>() -> Names {
        Names::of_path(std::any::type_name::<T>())
    }

    /// The package of the type with the (module) path `path`.
    fn of_path(path: &str) -> Names {
        let segs: Vec<&str> = path.split("::").collect();
        let pkg = match segs.as_slice() {
            // crate::internal::config::T: the package is the module below `internal`
            [_, "internal" | "pkg" | "vendor", package, _, ..] => (*package).to_string(),
            [_, package, _, ..] => (*package).to_string(),
            _ => "main".to_string(),
        };
        Names { pkg }
    }

    fn struct_name(&self, name: &str) -> String {
        format!("{}.{}", self.pkg, name)
    }
}

pub(crate) fn kind_of(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "bool",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

/// The Go type of a slice or a map whose element type the probe learned (`interface {}` when it learned none).
fn container_type(prefix: &str, element: &str) -> String {
    format!("{prefix}{}", if element.is_empty() { "interface {}" } else { element })
}

// the Go name of the type a visitor wants, learned by running it against the recording deserializer
fn wanted<F: FnOnce(Probe<'_>)>(names: &Names, ask: F) -> String {
    let out = RefCell::new(String::new());
    ask(Probe { out: &out, names });
    // every Probe entry point that the callers use records a name before it fails
    out.into_inner()
}

fn type_err(value: &str, ty: &str) -> DeErr {
    DeErr(format!("unable to parse JSON, type '{}' cannot be converted into the Go '{}' type", value, ty))
}

/// Decode `value` into T the way encoding/json decodes into a Go value.
pub fn decode<T: de::DeserializeOwned>(value: Value, names: &Names) -> Result<T, DeErr> {
    T::deserialize(GoDe { value, names })
}

struct GoDe<'n> {
    value: Value,
    names: &'n Names,
}

impl<'n> GoDe<'n> {
    /// The signed integer of the Go type `go_type` this JSON value is (a null leaves the zero value); the JSON number has to
    /// be an integer within `min..=max`.
    fn go_signed(&self, go_type: &str, min: i64, max: i64) -> Result<i64, DeErr> {
        match &self.value {
            Value::Number(number) => match number.as_i64() {
                Some(integer) if (min..=max).contains(&integer) => Ok(integer),
                _ => Err(type_err(&format!("number {}", number), go_type)),
            },
            Value::Null => Ok(0),
            other => Err(type_err(kind_of(other), go_type)),
        }
    }

    /// The unsigned integer of the Go type `go_type` this JSON value is: an integer within `0..=max`.
    fn go_unsigned(&self, go_type: &str, max: u64) -> Result<u64, DeErr> {
        match &self.value {
            Value::Number(number) => match number.as_u64() {
                Some(integer) if integer <= max => Ok(integer),
                _ => Err(type_err(&format!("number {}", number), go_type)),
            },
            Value::Null => Ok(0),
            other => Err(type_err(kind_of(other), go_type)),
        }
    }
}

macro_rules! signed_ints {
    ($($method:ident => ($go:expr_2021, $primitive:ty)),* $(,)?) => {$(
        fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeErr> {
            self.go_signed($go, i64::from(<$primitive>::MIN), i64::from(<$primitive>::MAX)).and_then(|number| visitor.visit_i64(number))
        }
    )*};
}

macro_rules! unsigned_ints {
    ($($method:ident => ($go:expr_2021, $primitive:ty)),* $(,)?) => {$(
        fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeErr> {
            self.go_unsigned($go, u64::from(<$primitive>::MAX)).and_then(|number| visitor.visit_u64(number))
        }
    )*};
}

impl<'de, 'n> Deserializer<'de> for GoDe<'n> {
    type Error = DeErr;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeErr> {
        let GoDe { value, names } = self;
        match value {
            Value::Null => visitor.visit_unit(),
            Value::Bool(flag) => visitor.visit_bool(flag),
            Value::Number(n) => match (n.as_i64(), n.as_u64()) {
                (Some(i), _) => visitor.visit_i64(i),
                (_, Some(unsigned)) => visitor.visit_u64(unsigned),
                _ => visitor.visit_f64(n.as_f64().unwrap_or(0.0)),
            },
            Value::String(text) => visitor.visit_string(text),
            Value::Array(array) => visitor.visit_seq(GoSeq { it: array.into_iter(), names }),
            Value::Object(object) => visitor.visit_map(GoMap::new(object.into_iter().collect(), names)),
        }
    }

    signed_ints! {
        deserialize_i8 => ("int8", i8), deserialize_i16 => ("int16", i16), deserialize_i32 => ("int32", i32), deserialize_i64 => ("int", i64),
    }

    unsigned_ints! {
        deserialize_u8 => ("uint8", u8), deserialize_u16 => ("uint16", u16), deserialize_u32 => ("uint32", u32), deserialize_u64 => ("uint64", u64),
    }

    fn deserialize_bool<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeErr> {
        match self.value {
            Value::Bool(flag) => visitor.visit_bool(flag),
            Value::Null => visitor.visit_bool(false),
            other => Err(type_err(kind_of(&other), "bool")),
        }
    }

    fn deserialize_f32<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeErr> {
        self.float(visitor, "float32")
    }

    fn deserialize_f64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeErr> {
        self.float(visitor, "float64")
    }

    fn deserialize_char<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeErr> {
        self.deserialize_string(visitor)
    }

    fn deserialize_str<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeErr> {
        self.deserialize_string(visitor)
    }

    fn deserialize_string<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeErr> {
        match self.value {
            Value::String(text) => visitor.visit_string(text),
            Value::Null => visitor.visit_string(String::new()),
            other => Err(type_err(kind_of(&other), "string")),
        }
    }

    fn deserialize_bytes<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeErr> {
        self.deserialize_seq(visitor)
    }

    fn deserialize_byte_buf<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeErr> {
        self.deserialize_seq(visitor)
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeErr> {
        match &self.value {
            Value::Null => visitor.visit_none(),
            _ => visitor.visit_some(self),
        }
    }

    fn deserialize_unit<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeErr> {
        match self.value {
            Value::Null => visitor.visit_unit(),
            other => Err(type_err(kind_of(&other), "struct {}")),
        }
    }

    fn deserialize_unit_struct<V: Visitor<'de>>(self, _name: &'static str, visitor: V) -> Result<V::Value, DeErr> {
        self.deserialize_unit(visitor)
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(self, _name: &'static str, visitor: V) -> Result<V::Value, DeErr> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeErr> {
        let GoDe { value, names } = self;
        match value {
            Value::Array(array) => visitor.visit_seq(GoSeq { it: array.into_iter(), names }),
            Value::Null => visitor.visit_seq(GoSeq { it: Vec::new().into_iter(), names }),
            other => {
                let want = wanted(names, |path| {
                    let _ = path.deserialize_seq(visitor);
                });
                Err(type_err(kind_of(&other), &want))
            }
        }
    }

    fn deserialize_tuple<V: Visitor<'de>>(self, _len: usize, visitor: V) -> Result<V::Value, DeErr> {
        self.deserialize_seq(visitor)
    }

    fn deserialize_tuple_struct<V: Visitor<'de>>(self, _name: &'static str, _len: usize, visitor: V) -> Result<V::Value, DeErr> {
        self.deserialize_seq(visitor)
    }

    fn deserialize_map<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeErr> {
        let GoDe { value, names } = self;
        match value {
            Value::Object(object) => visitor.visit_map(GoMap::new(object.into_iter().collect(), names)),
            Value::Null => visitor.visit_map(GoMap::new(Vec::new(), names)),
            other => {
                let want = wanted(names, |path| {
                    let _ = path.deserialize_map(visitor);
                });
                Err(type_err(kind_of(&other), &want))
            }
        }
    }

    fn deserialize_struct<V: Visitor<'de>>(self, name: &'static str, fields: &'static [&'static str], visitor: V) -> Result<V::Value, DeErr> {
        let GoDe { value, names } = self;
        match value {
            Value::Object(object) => {
                // a null leaves a struct field alone (it keeps its zero value); in a map or a slice it is stored as the zero value
                let entries = object.into_iter().filter(|(_, value)| !value.is_null()).map(|(k, value)| (match_field(fields, k), value)).collect();
                visitor.visit_map(GoMap::new(merge_duplicates(entries), names))
            }
            Value::Null => visitor.visit_map(GoMap::new(Vec::new(), names)),
            other => Err(type_err(kind_of(&other), &names.struct_name(name))),
        }
    }

    fn deserialize_enum<V: Visitor<'de>>(self, name: &'static str, variants: &'static [&'static str], visitor: V) -> Result<V::Value, DeErr> {
        self.value.deserialize_enum(name, variants, visitor).map_err(|error| DeErr(error.to_string()))
    }

    fn deserialize_identifier<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeErr> {
        self.deserialize_string(visitor)
    }

    fn deserialize_ignored_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeErr> {
        visitor.visit_unit()
    }
}

impl<'n> GoDe<'n> {
    /// The float of the Go type `go_type` this JSON value is (a null leaves the zero value).
    fn go_float(&self, go_type: &str) -> Result<f64, DeErr> {
        match &self.value {
            Value::Number(number) => Ok(number.as_f64().unwrap_or(0.0)),
            Value::Null => Ok(0.0),
            other => Err(type_err(kind_of(other), go_type)),
        }
    }

    fn float<'de, V: Visitor<'de>>(self, visitor: V, go_type: &str) -> Result<V::Value, DeErr> {
        self.go_float(go_type).and_then(|number| visitor.visit_f64(number))
    }
}

// the key as the struct names its field: an exact match, else the first field that equals it ignoring case
fn match_field(fields: &[&str], key: String) -> String {
    if fields.contains(&key.as_str()) {
        return key;
    }
    let folded = key.to_lowercase();
    fields
        .iter()
        .find(|f| f.to_lowercase() == folded)
        .map_or(key, std::string::ToString::to_string)
}

// two keys that name the same field (`in` and `IN`) both decode into it: objects merge, any other later value replaces
fn merge_duplicates(entries: Vec<(String, Value)>) -> Vec<(String, Value)> {
    let mut out: Vec<(String, Value)> = Vec::with_capacity(entries.len());
    for (k, value) in entries {
        match out.iter_mut().find(|(ok, _)| *ok == k) {
            Some((_, old)) => match (old, value) {
                (Value::Object(existing), Value::Object(incoming)) => existing.extend(incoming),
                (old, value) => *old = value,
            },
            None => out.push((k, value)),
        }
    }
    out
}

struct GoSeq<'n> {
    it: std::vec::IntoIter<Value>,
    names: &'n Names,
}

impl<'de, 'n> SeqAccess<'de> for GoSeq<'n> {
    type Error = DeErr;

    fn next_element_seed<T: DeserializeSeed<'de>>(&mut self, seed: T) -> Result<Option<T::Value>, DeErr> {
        match self.it.next() {
            Some(value) => seed.deserialize(GoDe { value, names: self.names }).map(Some),
            None => Ok(None),
        }
    }
}

struct GoMap<'n> {
    it: std::vec::IntoIter<(String, Value)>,
    pending: Option<Value>,
    names: &'n Names,
}

impl<'n> GoMap<'n> {
    fn new(entries: Vec<(String, Value)>, names: &'n Names) -> GoMap<'n> {
        GoMap { it: entries.into_iter(), pending: None, names }
    }
}

impl<'de, 'n> MapAccess<'de> for GoMap<'n> {
    type Error = DeErr;

    fn next_key_seed<K: DeserializeSeed<'de>>(&mut self, seed: K) -> Result<Option<K::Value>, DeErr> {
        match self.it.next() {
            Some((k, value)) => {
                self.pending = Some(value);
                seed.deserialize(k.into_deserializer()).map(Some)
            }
            None => Ok(None),
        }
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, DeErr> {
        let pending = self.pending.take().unwrap_or(Value::Null);
        seed.deserialize(GoDe { value: pending, names: self.names })
    }
}

/// The recording deserializer: whatever a visitor asks for is written down as a Go type name, and the call fails.
struct Probe<'a> {
    out: &'a RefCell<String>,
    names: &'a Names,
}

impl<'a> Probe<'a> {
    fn say<T>(self, ty: &str) -> Result<T, DeErr> {
        *self.out.borrow_mut() = ty.to_string();
        Err(DeErr("probe".to_string()))
    }
}

macro_rules! probes {
    ($($method:ident => $go:expr_2021),* $(,)?) => {$(
        fn $method<V: Visitor<'de>>(self, _visitor: V) -> Result<V::Value, DeErr> {
            self.say($go)
        }
    )*};
}

impl<'de, 'a> Deserializer<'de> for Probe<'a> {
    type Error = DeErr;

    probes! {
        deserialize_any => "interface {}", deserialize_bool => "bool", deserialize_i8 => "int8", deserialize_i16 => "int16",
        deserialize_i32 => "int32", deserialize_i64 => "int", deserialize_u8 => "uint8", deserialize_u16 => "uint16",
        deserialize_u32 => "uint32", deserialize_u64 => "uint64", deserialize_f32 => "float32", deserialize_f64 => "float64",
        deserialize_char => "int32", deserialize_str => "string", deserialize_string => "string", deserialize_bytes => "[]uint8",
        deserialize_byte_buf => "[]uint8", deserialize_unit => "struct {}", deserialize_identifier => "string",
        deserialize_ignored_any => "interface {}",
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeErr> {
        // a pointer / nil-able value is named after what it holds
        let _ = visitor.visit_some(Probe { out: self.out, names: self.names });
        Err(DeErr("probe".to_string()))
    }

    fn deserialize_unit_struct<V: Visitor<'de>>(self, name: &'static str, _visitor: V) -> Result<V::Value, DeErr> {
        let ty = format!("{}.{}", self.names.pkg, name);
        self.say(&ty)
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(self, _name: &'static str, visitor: V) -> Result<V::Value, DeErr> {
        let _ = visitor.visit_newtype_struct(Probe { out: self.out, names: self.names });
        Err(DeErr("probe".to_string()))
    }

    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeErr> {
        let element = RefCell::new(String::new());
        let _ = visitor.visit_seq(ProbeSeq { elem: &element, names: self.names });
        let inner = element.into_inner();
        self.say(&container_type("[]", &inner))
    }

    fn deserialize_tuple<V: Visitor<'de>>(self, _len: usize, visitor: V) -> Result<V::Value, DeErr> {
        self.deserialize_seq(visitor)
    }

    fn deserialize_tuple_struct<V: Visitor<'de>>(self, _name: &'static str, _len: usize, visitor: V) -> Result<V::Value, DeErr> {
        self.deserialize_seq(visitor)
    }

    fn deserialize_map<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeErr> {
        let val = RefCell::new(String::new());
        let _ = visitor.visit_map(ProbeMap { val: &val, names: self.names, key_done: false });
        let inner = val.into_inner();
        self.say(&container_type("map[string]", &inner))
    }

    fn deserialize_struct<V: Visitor<'de>>(self, name: &'static str, _fields: &'static [&'static str], _visitor: V) -> Result<V::Value, DeErr> {
        let ty = format!("{}.{}", self.names.pkg, name);
        self.say(&ty)
    }

    fn deserialize_enum<V: Visitor<'de>>(self, _name: &'static str, _variants: &'static [&'static str], _visitor: V) -> Result<V::Value, DeErr> {
        self.say("interface {}")
    }
}

struct ProbeSeq<'a> {
    elem: &'a RefCell<String>,
    names: &'a Names,
}

impl<'de, 'a> SeqAccess<'de> for ProbeSeq<'a> {
    type Error = DeErr;

    fn next_element_seed<T: DeserializeSeed<'de>>(&mut self, seed: T) -> Result<Option<T::Value>, DeErr> {
        let _ = seed.deserialize(Probe { out: self.elem, names: self.names });
        Err(DeErr("probe".to_string()))
    }
}

struct ProbeMap<'a> {
    val: &'a RefCell<String>,
    names: &'a Names,
    key_done: bool,
}

impl<'de, 'a> MapAccess<'de> for ProbeMap<'a> {
    type Error = DeErr;

    fn next_key_seed<K: DeserializeSeed<'de>>(&mut self, seed: K) -> Result<Option<K::Value>, DeErr> {
        if self.key_done {
            return Err(DeErr("probe".to_string()));
        }
        self.key_done = true;
        seed.deserialize("k".to_string().into_deserializer()).map(Some)
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, DeErr> {
        let _ = seed.deserialize(Probe { out: self.val, names: self.names });
        Err(DeErr("probe".to_string()))
    }
}
