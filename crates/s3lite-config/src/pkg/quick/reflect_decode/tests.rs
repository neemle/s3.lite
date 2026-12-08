//! Unit tests of the reference naming helpers of the decoder.
use serde::{Deserialize, de};
use serde_json::Value;
use std::collections::BTreeMap;

use super::*;
use serde_json::json;

#[test]
fn every_json_kind_has_its_reference_name() {
    assert_eq!(kind_of(&Value::Null), "null");
    assert_eq!(kind_of(&json!(true)), "bool");
    assert_eq!(kind_of(&json!(1.5)), "number");
    assert_eq!(kind_of(&json!("s")), "string");
    assert_eq!(kind_of(&json!([])), "array");
    assert_eq!(kind_of(&json!({})), "object");
}

#[test]
fn the_reference_package_comes_from_the_rust_module_path() {
    struct Local;
    // crate::pkg::quick::reflect_decode::tests::<fn>::Local: below `pkg` the next module names the package
    assert_eq!(Names::for_type::<Local>().pkg, "quick");
    // crate::internal::config::<file>::Err
    assert_eq!(Names::for_type::<crate::internal::config::Err>().pkg, "config");
    // a path of three segments names its second one, shorter ones are the main package
    assert_eq!(Names::for_type::<std::string::String>().pkg, "string");
    assert_eq!(Names::for_type::<u8>().pkg, "main");
    assert_eq!(Names::for_type::<(u8, u8)>().pkg, "main");
    assert_eq!(Names::for_type::<Names>().pkg, "quick");
}

fn read<T: de::DeserializeOwned>(value: Value) -> Result<T, DeErr> {
    // Field types are qualified by the package of their enclosing configuration.
    decode(value, &Names::for_type::<LegacySite>())
}

fn type_error<T: de::DeserializeOwned + std::fmt::Debug>(value: Value, kind: &str, expected: &str) {
    let error = read::<T>(value).unwrap_err();
    assert_eq!(
        error.to_string(),
        format!("unable to parse JSON, type '{kind}' cannot be converted into the Go '{expected}' type")
    );
}

#[test]
fn numeric_fields_keep_their_declared_width_and_reject_overflow() {
    assert_eq!(
        read::<(i8, i16, i32, i64)>(json!([-128, -32768, -2147483648i64, i64::MIN])).unwrap(),
        (i8::MIN, i16::MIN, i32::MIN, i64::MIN)
    );
    assert_eq!(
        read::<(u8, u16, u32, u64)>(json!([255, 65535, 4294967295u64, u64::MAX])).unwrap(),
        (u8::MAX, u16::MAX, u32::MAX, u64::MAX)
    );
    assert_eq!(read::<(i8, u16)>(json!([null, null])).unwrap(), (0, 0));
    type_error::<i8>(json!(128), "number 128", "int8");
    type_error::<i16>(json!(true), "bool", "int16");
    type_error::<u8>(json!(256), "number 256", "uint8");
    type_error::<u32>(json!(-1), "number -1", "uint32");
    type_error::<u64>(json!("10"), "string", "uint64");
}

#[test]
fn floats_booleans_and_strings_follow_reference_zero_values_and_type_errors() {
    assert_eq!(
        read::<(f32, f64, bool, String)>(json!([0.5, 12, true, "enabled"])).unwrap(),
        (0.5, 12.0, true, "enabled".into())
    );
    assert_eq!(
        read::<(f32, f64, bool, String)>(json!([null, null, null, null])).unwrap(),
        (0.0, 0.0, false, String::new())
    );
    type_error::<f32>(json!("0.5"), "string", "float32");
    type_error::<f64>(json!(true), "bool", "float64");
    type_error::<bool>(json!([]), "array", "bool");
    assert_eq!(read::<char>(json!("λ")).unwrap(), 'λ');
    assert_eq!(read::<std::net::IpAddr>(json!("192.0.2.4")).unwrap().to_string(), "192.0.2.4");
}

#[test]
fn interface_values_keep_nested_scalars_arrays_and_objects() {
    let config = json!({
        "null": null, "enabled": true, "offset": -2, "bytes": u64::MAX,
        "ratio": 0.25, "label": "west", "peers": ["west-1", "west-2"],
        "replication": {"enabled": false}
    });
    assert_eq!(read::<Value>(config.clone()).unwrap(), config);
    assert_eq!(read::<Vec<String>>(Value::Null).unwrap(), Vec::<String>::new());
    assert_eq!(read::<BTreeMap<String, u8>>(Value::Null).unwrap(), BTreeMap::new());
}

#[derive(Debug, Deserialize, PartialEq)]
struct Coordinator;

#[derive(Debug, Deserialize, PartialEq)]
struct SiteNumber(u16);

#[derive(Debug, Deserialize, PartialEq)]
struct DriveBand(u8, u8);

#[derive(Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
struct LegacySite {
    region: String,
    rank: u64,
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum ReplicationMode {
    Async,
    Sync,
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(field_identifier, rename_all = "snake_case")]
enum SettingsField {
    Site,
    Replication,
}

#[test]
fn structured_fields_decode_through_their_serde_representation() {
    assert_eq!(read::<Option<SiteNumber>>(json!(23)).unwrap(), Some(SiteNumber(23)));
    assert_eq!(read::<Option<SiteNumber>>(Value::Null).unwrap(), None);
    assert_eq!(read::<DriveBand>(json!([4, 8])).unwrap(), DriveBand(4, 8));
    assert_eq!(read::<Coordinator>(Value::Null).unwrap(), Coordinator);
    assert_eq!(read::<()>(Value::Null).unwrap(), ());
    type_error::<Coordinator>(json!(4), "number", "struct {}");
    assert_eq!(
        read::<BTreeMap<String, LegacySite>>(json!({"primary": null})).unwrap()["primary"],
        LegacySite::default()
    );
    assert_eq!(read::<ReplicationMode>(json!("sync")).unwrap(), ReplicationMode::Sync);
    let error = read::<ReplicationMode>(json!("auto")).unwrap_err();
    assert!(error.to_string().contains("unknown variant `auto`"));
    assert_eq!(read::<SettingsField>(json!("replication")).unwrap(), SettingsField::Replication);
    let error = read::<DriveBand>(json!([4])).unwrap_err();
    assert!(error.to_string().contains("invalid length 1"));
}

#[test]
fn invalid_collections_name_the_declared_reference_element_type() {
    type_error::<Vec<LegacySite>>(json!(false), "bool", "[]quick.LegacySite");
    type_error::<Vec<Option<String>>>(json!("text"), "string", "[]string");
    type_error::<Vec<SiteNumber>>(json!(4), "number", "[]uint16");
    type_error::<Vec<Coordinator>>(json!({}), "object", "[]quick.Coordinator");
    type_error::<Vec<[u8; 2]>>(json!(4), "number", "[][]uint8");
    type_error::<Vec<DriveBand>>(json!(4), "number", "[][]uint8");
    type_error::<Vec<ReplicationMode>>(json!(4), "number", "[]interface {}");
    type_error::<[u8; 0]>(json!(4), "number", "[]interface {}");
}

#[test]
fn legacy_maps_and_records_distinguish_null_from_the_wrong_type() {
    type Endpoints = BTreeMap<String, u8>;
    assert_eq!(read::<Endpoints>(json!({"west": 3})).unwrap(), BTreeMap::from([("west".into(), 3)]));
    assert!(read::<Endpoints>(Value::Null).unwrap().is_empty());
    type_error::<Endpoints>(json!(false), "bool", "map[string]uint8");
    assert_eq!(
        read::<LegacySite>(json!({"region": "eu-west-1", "rank": 3})).unwrap(),
        LegacySite { region: "eu-west-1".into(), rank: 3 }
    );
    assert_eq!(read::<LegacySite>(Value::Null).unwrap(), LegacySite::default());
    type_error::<LegacySite>(json!(["eu-west-1", 3]), "array", "quick.LegacySite");
}

struct OctetVisitor;

impl<'de> de::Visitor<'de> for OctetVisitor {
    type Value = Vec<u8>;

    fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("an array of key identifier bytes")
    }

    fn visit_seq<S: de::SeqAccess<'de>>(self, mut source: S) -> Result<Self::Value, S::Error> {
        let mut bytes = Vec::new();
        while let Some(octet) = source.next_element::<u8>()? {
            bytes.push(octet);
        }
        Ok(bytes)
    }
}

#[test]
fn byte_arrays_honor_both_serde_entry_points() {
    let names = Names::for_type::<LegacySite>();
    for json in [json!([0, 31, 255]), Value::Null] {
        let expected = if json.is_null() { Vec::new() } else { vec![0, 31, 255] };
        let value = super::wire_de::ReflectDe { value: json.clone(), names: &names };
        assert_eq!(de::Deserializer::deserialize_bytes(value, OctetVisitor).unwrap(), expected);
        let value = super::wire_de::ReflectDe { value: json, names: &names };
        assert_eq!(de::Deserializer::deserialize_byte_buf(value, OctetVisitor).unwrap(), expected);
    }
    let value = super::wire_de::ReflectDe { value: json!([256]), names: &names };
    let error = de::Deserializer::deserialize_byte_buf(value, OctetVisitor).unwrap_err();
    assert!(error.to_string().contains("number 256"));
}

#[test]
fn map_type_probe_bounds_a_visitor_that_only_reads_keys() {
    use serde::de::MapAccess;

    let names = Names::for_type::<LegacySite>();
    let element_type = std::cell::RefCell::new(String::new());
    let mut probe = super::probe_map::ProbeMap { val: &element_type, names: &names, key_done: false };
    assert_eq!(probe.next_key::<String>().unwrap().as_deref(), Some("k"));
    assert_eq!(probe.next_key::<String>().unwrap_err().to_string(), "probe");
    assert!(element_type.into_inner().is_empty());
}
