//! The Go-style decoder behind `quick::LoadConfig`: one probe type per serde `Deserializer` entry point, decoded from a
//! valid document, from a null, and (inside a slice or a map) from the wrong JSON kind, which names the Go type.
use crate::common::scratch;
use s3lite_config::pkg::quick;
use serde::de::{self, DeserializeOwned, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

type NoEtcd = Option<Arc<dyn s3lite_config::pkg::quick::ConfigStore>>;

/// A visitor that accepts whatever shape the document has.
struct Any;

impl<'de> Visitor<'de> for Any {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("anything")
    }
    fn visit_bool<E: de::Error>(self, _: bool) -> Result<(), E> {
        Ok(())
    }
    fn visit_i64<E: de::Error>(self, _: i64) -> Result<(), E> {
        Ok(())
    }
    fn visit_u64<E: de::Error>(self, _: u64) -> Result<(), E> {
        Ok(())
    }
    fn visit_f64<E: de::Error>(self, _: f64) -> Result<(), E> {
        Ok(())
    }
    fn visit_str<E: de::Error>(self, _: &str) -> Result<(), E> {
        Ok(())
    }
    fn visit_unit<E: de::Error>(self) -> Result<(), E> {
        Ok(())
    }
    fn visit_none<E: de::Error>(self) -> Result<(), E> {
        Ok(())
    }
    fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
        IgnoredAny::deserialize(d).map(|_| ())
    }
    fn visit_newtype_struct<D: Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
        IgnoredAny::deserialize(d).map(|_| ())
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<(), A::Error> {
        while a.next_element::<IgnoredAny>()?.is_some() {}
        Ok(())
    }
    fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<(), A::Error> {
        while a.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
        Ok(())
    }
    fn visit_enum<A: de::EnumAccess<'de>>(self, a: A) -> Result<(), A::Error> {
        use de::VariantAccess;
        let (_, v) = a.variant::<IgnoredAny>()?;
        v.unit_variant()
    }
}

/// A visitor that never looks at a sequence: the probe cannot learn an element type.
struct Lazy;

impl<'de> Visitor<'de> for Lazy {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a sequence")
    }
    fn visit_seq<A: SeqAccess<'de>>(self, _: A) -> Result<(), A::Error> {
        Ok(())
    }
}

/// A map visitor that only reads keys (the probe refuses the second key).
struct KeysOnly;

impl<'de> Visitor<'de> for KeysOnly {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a map")
    }
    fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<(), A::Error> {
        while a.next_key::<IgnoredAny>()?.is_some() {}
        Ok(())
    }
}

macro_rules! kind {
    ($name:ident, |$d:ident| $call:expr_2021) => {
        #[derive(Debug, Default, PartialEq)]
        pub struct $name;
        impl Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.serialize_unit()
            }
        }
        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>($d: D) -> Result<Self, D::Error> {
                $call.map(|_| $name)
            }
        }
    };
}

kind!(KAny, |d| d.deserialize_any(Any));
kind!(KBool, |d| d.deserialize_bool(Any));
kind!(KI8, |d| d.deserialize_i8(Any));
kind!(KI16, |d| d.deserialize_i16(Any));
kind!(KI32, |d| d.deserialize_i32(Any));
kind!(KI64, |d| d.deserialize_i64(Any));
kind!(KU8, |d| d.deserialize_u8(Any));
kind!(KU16, |d| d.deserialize_u16(Any));
kind!(KU32, |d| d.deserialize_u32(Any));
kind!(KU64, |d| d.deserialize_u64(Any));
kind!(KF32, |d| d.deserialize_f32(Any));
kind!(KF64, |d| d.deserialize_f64(Any));
kind!(KChar, |d| d.deserialize_char(Any));
kind!(KStr, |d| d.deserialize_str(Any));
kind!(KString, |d| d.deserialize_string(Any));
kind!(KBytes, |d| d.deserialize_bytes(Any));
kind!(KByteBuf, |d| d.deserialize_byte_buf(Any));
kind!(KOption, |d| d.deserialize_option(Any));
kind!(KUnit, |d| d.deserialize_unit(Any));
kind!(KUnitStruct, |d| d.deserialize_unit_struct("Marker", Any));
kind!(KNewtype, |d| d.deserialize_newtype_struct("Wrapper", Any));
kind!(KSeq, |d| d.deserialize_seq(Any));
kind!(KLazySeq, |d| d.deserialize_seq(Lazy));
kind!(KTuple, |d| d.deserialize_tuple(2, Any));
kind!(KTupleStruct, |d| d.deserialize_tuple_struct("Pair", 2, Any));
kind!(KMap, |d| d.deserialize_map(Any));
kind!(KMapKeys, |d| d.deserialize_map(KeysOnly));
kind!(KStruct, |d| d.deserialize_struct("Inner", &["a"], Any));
kind!(KEnum, |d| d.deserialize_enum("Color", &["Red"], Any));
kind!(KIdentifier, |d| d.deserialize_identifier(Any));
kind!(KIgnored, |d| d.deserialize_ignored_any(Any));

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Holder<K> {
    version: String,
    f: K,
}

fn load<K: Serialize + DeserializeOwned + Default>(field_json: &str) -> Result<(), String> {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!("s3l_godecode_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join(format!("case{}.json", N.fetch_add(1, std::sync::atomic::Ordering::SeqCst)));
    std::fs::write(&file, format!(r#"{{"version":"1","f":{field_json}}}"#)).unwrap();
    let mut h: Holder<K> = Holder::default();
    quick::LoadConfig(&file.to_string_lossy(), &NoEtcd::None, &mut h).map(|_| ()).map_err(|e| e.to_string())
}

fn wants(err: Result<(), String>, go_type: &str) {
    let e = err.unwrap_err();
    assert!(e.contains(&format!("Go '{go_type}' type")), "want {go_type}: {e}");
}

#[test]
fn every_entry_point_accepts_its_json_kind() {
    assert!(load::<KAny>("[1,{\"a\":null},\"s\",true,null,1.5,18446744073709551615]").is_ok());
    assert!(load::<KBool>("true").is_ok() && load::<KBool>("null").is_ok());
    assert!(load::<KI8>("5").is_ok() && load::<KI16>("5").is_ok() && load::<KI32>("5").is_ok() && load::<KI64>("5").is_ok());
    assert!(load::<KU8>("5").is_ok() && load::<KU16>("5").is_ok() && load::<KU32>("5").is_ok() && load::<KU64>("5").is_ok());
    assert!(load::<KI64>("null").is_ok(), "a null integer is zero");
    assert!(load::<KF32>("1.5").is_ok() && load::<KF64>("2").is_ok() && load::<KF64>("null").is_ok());
    assert!(load::<KChar>("\"x\"").is_ok() && load::<KStr>("\"x\"").is_ok() && load::<KString>("null").is_ok());
    assert!(load::<KBytes>("[1,2]").is_ok() && load::<KByteBuf>("[1,2]").is_ok() && load::<KBytes>("null").is_ok());
    assert!(load::<KOption>("null").is_ok() && load::<KOption>("5").is_ok());
    assert!(load::<KUnit>("null").is_ok() && load::<KUnitStruct>("null").is_ok());
    assert!(load::<KNewtype>("5").is_ok());
    assert!(load::<KSeq>("[1]").is_ok() && load::<KSeq>("null").is_ok());
    assert!(load::<KTuple>("[1,2]").is_ok() && load::<KTupleStruct>("[1,2]").is_ok());
    assert!(load::<KMap>("{\"a\":1}").is_ok() && load::<KMap>("null").is_ok());
    assert!(load::<KStruct>("{\"a\":1,\"b\":null}").is_ok() && load::<KStruct>("null").is_ok());
    assert!(load::<KEnum>("\"Red\"").is_ok());
    assert!(load::<KIdentifier>("\"name\"").is_ok() && load::<KIgnored>("[1]").is_ok());
    assert!(load::<KLazySeq>("[1]").is_ok());
}

#[test]
fn wrong_kinds_name_the_go_type_of_the_field() {
    wants(load::<KBool>("1"), "bool");
    wants(load::<KI8>("\"x\""), "int8");
    wants(load::<KI16>("\"x\""), "int16");
    wants(load::<KI32>("\"x\""), "int32");
    wants(load::<KI64>("\"x\""), "int");
    wants(load::<KU8>("true"), "uint8");
    wants(load::<KU16>("true"), "uint16");
    wants(load::<KU32>("true"), "uint32");
    wants(load::<KU64>("true"), "uint64");
    wants(load::<KF32>("\"x\""), "float32");
    wants(load::<KF64>("[]"), "float64");
    wants(load::<KChar>("1"), "string");
    wants(load::<KStr>("1"), "string");
    wants(load::<KString>("{}"), "string");
    wants(load::<KUnit>("1"), "struct {}");
    wants(load::<KUnitStruct>("1"), "struct {}");
    wants(load::<KStruct>("[1]"), "godecode.Inner");
}

#[test]
fn numbers_out_of_range_are_type_errors() {
    wants(load::<KU8>("-1"), "uint8");
    wants(load::<KU64>("-5"), "uint64");
    wants(load::<KI64>("18446744073709551615"), "int");
    wants(load::<KI64>("1.5"), "int");
    assert!(load::<KU64>("18446744073709551615").is_ok());
    let h: Result<(), String> = {
        let dir = scratch("godecode_range");
        let f = dir.join("c.json");
        std::fs::write(&f, r#"{"version":"1","f":300}"#).unwrap();
        let mut h: Holder<i8> = Holder::default();
        quick::LoadConfig(&f.to_string_lossy(), &NoEtcd::None, &mut h).map(|_| ()).map_err(|e| e.to_string())
    };
    wants(h, "int8");
}

#[test]
fn slices_name_the_element_type_the_visitor_asks_for() {
    // the document holds an object where a slice is expected: the error names `[]<element>`
    let cases: Vec<(Result<(), String>, &str)> = vec![
        (load::<Vec<KBool>>("{}"), "[]bool"),
        (load::<Vec<KI8>>("{}"), "[]int8"),
        (load::<Vec<KI16>>("{}"), "[]int16"),
        (load::<Vec<KI32>>("{}"), "[]int32"),
        (load::<Vec<KI64>>("{}"), "[]int"),
        (load::<Vec<KU8>>("{}"), "[]uint8"),
        (load::<Vec<KU16>>("{}"), "[]uint16"),
        (load::<Vec<KU32>>("{}"), "[]uint32"),
        (load::<Vec<KU64>>("{}"), "[]uint64"),
        (load::<Vec<KF32>>("{}"), "[]float32"),
        (load::<Vec<KF64>>("{}"), "[]float64"),
        (load::<Vec<KChar>>("{}"), "[]int32"),
        (load::<Vec<KStr>>("{}"), "[]string"),
        (load::<Vec<KString>>("{}"), "[]string"),
        (load::<Vec<KBytes>>("{}"), "[][]uint8"),
        (load::<Vec<KByteBuf>>("{}"), "[][]uint8"),
        (load::<Vec<KUnit>>("{}"), "[]struct {}"),
        (load::<Vec<KIdentifier>>("{}"), "[]string"),
        (load::<Vec<KIgnored>>("{}"), "[]interface {}"),
        (load::<Vec<KAny>>("{}"), "[]interface {}"),
        (load::<Vec<KEnum>>("{}"), "[]interface {}"),
        (load::<Vec<KOption>>("{}"), "[]interface {}"),
        (load::<Vec<KNewtype>>("{}"), "[]interface {}"),
        (load::<Vec<KSeq>>("{}"), "[][]interface {}"),
        (load::<Vec<KTuple>>("{}"), "[][]interface {}"),
        (load::<Vec<KTupleStruct>>("{}"), "[][]interface {}"),
        (load::<Vec<KMap>>("{}"), "[]map[string]interface {}"),
        (load::<Vec<KMapKeys>>("{}"), "[]map[string]interface {}"),
        (load::<Vec<KLazySeq>>("{}"), "[][]interface {}"),
        (load::<Vec<KUnitStruct>>("{}"), "[]godecode.Marker"),
        (load::<Vec<KStruct>>("{}"), "[]godecode.Inner"),
    ];
    for (i, (r, want)) in cases.into_iter().enumerate() {
        let e = r.unwrap_err();
        assert!(e.contains(&format!("Go '{want}' type")) || e.contains(want), "case {i}: want {want}: {e}");
    }
}

#[test]
fn options_and_newtypes_are_named_after_what_they_hold() {
    wants(load::<Vec<Option<i64>>>("{}"), "[]int");
    wants(load::<Vec<Option<String>>>("{}"), "[]string");
    #[derive(Serialize, Deserialize, Default)]
    struct Id(i64);
    wants(load::<Vec<Id>>("{}"), "[]int");
}

#[test]
fn maps_name_the_value_type() {
    wants(load::<BTreeMap<String, bool>>("[]"), "map[string]bool");
    wants(load::<BTreeMap<String, Vec<i64>>>("[]"), "map[string][]int");
    wants(load::<BTreeMap<String, KLazySeq>>("[]"), "map[string][]interface {}");
    wants(load::<BTreeMap<String, KAny>>("[]"), "map[string]interface {}");
    wants(load::<BTreeMap<String, KMap>>("5"), "map[string]map[string]interface {}");
    // an empty visitor learns nothing
    #[derive(Serialize, Default)]
    struct Quiet;
    impl<'de> Deserialize<'de> for Quiet {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            struct V;
            impl<'de> Visitor<'de> for V {
                type Value = Quiet;
                fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                    f.write_str("a map")
                }
                fn visit_map<A: MapAccess<'de>>(self, _: A) -> Result<Quiet, A::Error> {
                    Ok(Quiet)
                }
            }
            d.deserialize_map(V)
        }
    }
    wants(load::<Quiet>("5"), "map[string]interface {}");
}

#[test]
fn generic_values_keep_every_json_number_and_kind() {
    assert!(load::<serde_json::Value>(r#"[18446744073709551615, 1.5, -3, null, true, "s", {"a": []}]"#).is_ok());
}

#[test]
fn nulls_in_sequences_are_the_zero_value_of_every_kind() {
    assert!(load::<Vec<KBool>>("[null]").is_ok());
    assert!(load::<Vec<KUnit>>("[null]").is_ok());
    assert!(load::<Vec<KSeq>>("[null]").is_ok());
    assert!(load::<Vec<KMap>>("[null]").is_ok());
    assert!(load::<Vec<KF64>>("[null]").is_ok());
    assert!(load::<Vec<KString>>("[null]").is_ok());
}

#[test]
fn nulls_in_collections_decode_as_zero_values() {
    assert!(load::<Vec<KI64>>("[null,1]").is_ok());
    assert!(load::<Vec<Option<i64>>>("[null,1]").is_ok());
    assert!(load::<BTreeMap<String, i64>>("{\"a\":null}").is_ok());
    assert!(load::<Vec<KStruct>>("[null]").is_ok());
}

#[test]
fn field_names_match_case_insensitively_and_duplicates_merge() {
    #[derive(Serialize, Deserialize, Default, Debug, PartialEq)]
    #[serde(default)]
    struct Names {
        version: String,
        #[serde(rename = "Name")]
        name: String,
        inner: BTreeMap<String, i64>,
        n: i64,
    }
    let dir = scratch("godecode_names");
    let f = dir.join("c.json");
    std::fs::write(&f, r#"{"version":"1","NAME":"x","name":"y","INNER":{"a":1},"inner":{"b":2},"N":3,"n":4}"#).unwrap();
    let mut v = Names::default();
    quick::LoadConfig(&f.to_string_lossy(), &NoEtcd::None, &mut v).unwrap();
    assert_eq!(v.version, "1");
    assert_eq!(v.n, 4, "the later duplicate replaces a scalar");
    assert_eq!(v.inner.len(), 2, "objects merge");
    assert_eq!(v.name, "y");
}

#[test]
fn enum_values_and_tuple_lengths_report_serde_errors() {
    wants_any(load::<KEnumBad>("\"Blue\""), "Blue");
    #[derive(Serialize, Deserialize, Default)]
    struct Pair(i64, i64);
    let e = load::<Pair>("[1]").unwrap_err();
    assert!(e.contains("invalid length"), "{e}");
    #[derive(Serialize, Deserialize, Default)]
    struct Unit;
    assert!(load::<Unit>("null").is_ok());
}

fn wants_any(r: Result<(), String>, text: &str) {
    let e = r.unwrap_err();
    assert!(e.contains(text), "{text}: {e}");
}

#[derive(Debug, Default, Serialize, Deserialize)]
enum KEnumBad {
    #[default]
    Red,
}

/// An integer visitor that fails with its own message (not serde's "invalid value").
struct Fails;

impl<'de> Visitor<'de> for Fails {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a number")
    }
    fn visit_i64<E: de::Error>(self, _: i64) -> Result<(), E> {
        Err(E::custom("the visitor refused the number"))
    }
}

kind!(KFailing, |d| d.deserialize_i64(Fails));

#[test]
fn visitor_errors_other_than_range_errors_pass_through() {
    let e = load::<KFailing>("5").unwrap_err();
    assert!(e.contains("the visitor refused the number"), "{e}");
}

#[test]
fn json_kinds_are_named_for_type_errors() {
    use serde_json::json;
    let kinds = [(json!(null), "null"), (json!(true), "bool"), (json!(1), "number"), (json!("s"), "string"), (json!([]), "array"), (json!({}), "object")];
    for (v, want) in kinds {
        assert_eq!(quick::JSONKind(&v), want);
    }
}
