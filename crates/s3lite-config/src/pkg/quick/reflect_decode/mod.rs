//! encoding/json's way of filling a struct, as far as `quick.LoadConfig` shows it (DOS-83): JSON object keys are matched to the
//! field names case insensitively (an exact match wins), a JSON array is not a struct, and every type mismatch is an
//! `UnmarshalTypeError` whose text names the Go type: `int`, `string`, `bool`, `float64`, `main.Inner`, `[]string`,
//! `map[string]string`.
//!
//! serde has no reflection, so the Go type names come from the `Deserializer` calls the visitor makes: `deserialize_i64` is a Go
//! int, `deserialize_struct(name, ..)` a struct (qualified with the Go package derived from the Rust module path), and for a
//! slice or map the element type is learned by letting the visitor run against a recording deserializer (`Probe`).

macro_rules! signed_ints {
    ($($method:ident => ($type_name:expr_2021, $primitive:ty)),* $(,)?) => {$(
        fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeErr> {
            self.wire_signed($type_name, i64::from(<$primitive>::MIN), i64::from(<$primitive>::MAX)).and_then(|number| visitor.visit_i64(number))
        }
    )*};
}

macro_rules! unsigned_ints {
    ($($method:ident => ($type_name:expr_2021, $primitive:ty)),* $(,)?) => {$(
        fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeErr> {
            self.wire_unsigned($type_name, u64::from(<$primitive>::MAX)).and_then(|number| visitor.visit_u64(number))
        }
    )*};
}

macro_rules! probes {
    ($($method:ident => $type_name:expr_2021),* $(,)?) => {$(
        fn $method<V: Visitor<'de>>(self, _visitor: V) -> Result<V::Value, DeErr> {
            self.say($type_name)
        }
    )*};
}

#[cfg(test)]
mod tests;

mod de_err;
mod names;
mod kind_type;
mod wire_de;
mod wire_seq;
mod wire_map;
mod probe;
mod probe_seq;
mod probe_map;

pub(crate) use de_err::DeErr;
pub(crate) use names::Names;
#[cfg(test)]
pub(crate) use kind_type::kind_of;
pub use kind_type::decode;

