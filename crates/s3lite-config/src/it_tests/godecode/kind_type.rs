use crate::it_tests::godecode::KAny;
use crate::it_tests::godecode::KBool;
use crate::it_tests::godecode::KByteBuf;
use crate::it_tests::godecode::KBytes;
use crate::it_tests::godecode::KChar;
use crate::it_tests::godecode::KEnum;
use crate::it_tests::godecode::KF32;
use crate::it_tests::godecode::KF64;
use crate::it_tests::godecode::KFailing;
use crate::it_tests::godecode::KI16;
use crate::it_tests::godecode::KI32;
use crate::it_tests::godecode::KI64;
use crate::it_tests::godecode::KI8;
use crate::it_tests::godecode::KIdentifier;
use crate::it_tests::godecode::KIgnored;
use crate::it_tests::godecode::KLazySeq;
use crate::it_tests::godecode::KMap;
use crate::it_tests::godecode::KMapKeys;
use crate::it_tests::godecode::KNewtype;
use crate::it_tests::godecode::KOption;
use crate::it_tests::godecode::KSeq;
use crate::it_tests::godecode::KStr;
use crate::it_tests::godecode::KString;
use crate::it_tests::godecode::KStruct;
use crate::it_tests::godecode::KTuple;
use crate::it_tests::godecode::KTupleStruct;
use crate::it_tests::godecode::KU16;
use crate::it_tests::godecode::KU32;
use crate::it_tests::godecode::KU64;
use crate::it_tests::godecode::KU8;
use crate::it_tests::godecode::KUnit;
use crate::it_tests::godecode::KUnitStruct;
use crate::it_tests::common::scratch;
use crate::pkg::quick;
use serde::{Deserialize, Serialize};
use serde::de::DeserializeOwned;
use std::collections::BTreeMap;
use crate::it_tests::godecode::no_etcd::NoEtcd;
use crate::it_tests::godecode::holder::Holder;
use crate::it_tests::godecode::slice_case::SliceCase;
use crate::it_tests::godecode::quiet::Quiet;
use crate::it_tests::godecode::k_enum_bad::KEnumBad;

fn load<K: Serialize + DeserializeOwned + Default>(field_json: &str) -> Result<(), String> {
    static COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let directory = std::env::temp_dir().join(format!("s3l_godecode_{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let file = directory.join(format!("case{}.json", COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst)));
    std::fs::write(&file, format!(r#"{{"version":"1","f":{field_json}}}"#)).unwrap();
    let mut holder: Holder<K> = Holder::default();
    quick::load_config(&file.to_string_lossy(), &NoEtcd::None, &mut holder).map(|_| ()).map_err(|error| error.to_string())
}

fn wants(error: Result<(), String>, go_type: &str) {
    let test_error = error.unwrap_err();
    assert!(test_error.contains(&format!("Go '{go_type}' type")), "want {go_type}: {test_error}");
}

#[test]
fn every_entry_point_accepts_its_json_kind() {
    assert!(load::<KAny>("[1,{\"a\":null},\"s\",true,null,1.5,18446744073709551615]").is_ok());
    assert!(load::<KBool>("true").is_ok() && load::<KBool>("null").is_ok());
    assert!(load::<KI8>("5").is_ok() && load::<KI16>("5").is_ok() && load::<KI32>("5").is_ok() && load::<KI64>("5").is_ok());
    assert!(load::<KU8>("5").is_ok() && load::<KU16>("5").is_ok() && load::<KU32>("5").is_ok() && load::<KU64>("5").is_ok());
    assert!(load::<KI64>("null").is_ok(), "a null integer is zero");
    assert!(load::<Vec<KU8>>("[null]").is_ok() && load::<Vec<KU64>>("[null]").is_ok(), "a null element is a zero unsigned integer");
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
    wants(load::<KU8>("256"), "uint8");
    wants(load::<KU64>("-5"), "uint64");
    wants(load::<KI64>("18446744073709551615"), "int");
    wants(load::<KI64>("1.5"), "int");
    assert!(load::<KU64>("18446744073709551615").is_ok());
    let holder: Result<(), String> = {
        let directory = scratch("godecode_range");
        let f = directory.join("c.json");
        std::fs::write(&f, r#"{"version":"1","f":300}"#).unwrap();
        let mut holder: Holder<i8> = Holder::default();
        quick::load_config(&f.to_string_lossy(), &NoEtcd::None, &mut holder).map(|_| ()).map_err(|error| error.to_string())
    };
    wants(holder, "int8");
}

/// Slices of the scalar kinds, then of the kinds that learn nothing more specific.
fn scalar_slice_cases() -> Vec<SliceCase> {
    vec![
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
    ]
}

/// Slices of the enum, option, newtype, sequence, tuple, map and struct kinds.
fn composite_slice_cases() -> Vec<SliceCase> {
    vec![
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
    ]
}

#[test]
fn slices_name_the_element_type_the_visitor_asks_for() {
    // the document holds an object where a slice is expected: the error names `[]<element>`
    let mut cases = scalar_slice_cases();
    cases.extend(composite_slice_cases());
    for (i, (result, want)) in cases.into_iter().enumerate() {
        let error = result.unwrap_err();
        assert!(error.contains(&format!("Go '{want}' type")) || error.contains(want), "case {i}: want {want}: {error}");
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
    let directory = scratch("godecode_names");
    let f = directory.join("c.json");
    std::fs::write(&f, r#"{"version":"1","NAME":"x","name":"y","INNER":{"a":1},"inner":{"b":2},"N":3,"n":4}"#).unwrap();
    let mut names = Names::default();
    quick::load_config(&f.to_string_lossy(), &NoEtcd::None, &mut names).unwrap();
    assert_eq!(names.version, "1");
    assert_eq!(names.n, 4, "the later duplicate replaces a scalar");
    assert_eq!(names.inner.len(), 2, "objects merge");
    assert_eq!(names.name, "y");
}

#[test]
fn enum_values_and_tuple_lengths_report_serde_errors() {
    wants_any(load::<KEnumBad>("\"Blue\""), "Blue");
    #[derive(Serialize, Deserialize, Default)]
    struct Pair(i64, i64);
    let error = load::<Pair>("[1]").unwrap_err();
    assert!(error.contains("invalid length"), "{error}");
    #[derive(Serialize, Deserialize, Default)]
    struct Unit;
    assert!(load::<Unit>("null").is_ok());
}

fn wants_any(result: Result<(), String>, text: &str) {
    let error = result.unwrap_err();
    assert!(error.contains(text), "{text}: {error}");
}

#[test]
fn visitor_errors_other_than_range_errors_pass_through() {
    let error = load::<KFailing>("5").unwrap_err();
    assert!(error.contains("the visitor refused the number"), "{error}");
}

#[test]
fn a_slice_and_a_map_inside_a_slice_read_their_json_kind_or_null_or_name_the_go_type() {
    assert!(load::<Vec<Vec<u64>>>("[[1,2]]").is_ok() && load::<Vec<Vec<u64>>>("[null]").is_ok());
    wants(load::<Vec<Vec<u64>>>("[5]"), "[]uint64");
    assert!(load::<Vec<BTreeMap<String, u64>>>("[{\"a\":1}]").is_ok() && load::<Vec<BTreeMap<String, u64>>>("[null]").is_ok());
    wants(load::<Vec<BTreeMap<String, u64>>>("[5]"), "map[string]uint64");
}
