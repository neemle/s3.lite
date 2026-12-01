use super::*;
use std::collections::HashMap;

#[test]
fn condition_names_and_tag_keys_keep_their_qualified_and_request_forms() {
    let name = parse_name("ForAnyValue:StringEquals").unwrap();
    assert!(name.is_valid());
    assert_eq!(name.qualifier, "ForAnyValue");
    assert_eq!(name.to_string(), "ForAnyValue:StringEquals");
    assert_eq!(parse_name("StringEquals").unwrap().string(), "StringEquals");
    for wrong in [
        "EveryValue:StringEquals",
        "ForAnyValue:UnknownOperator",
        "ForAllValues:ForAnyValue:StringEquals",
    ] {
        assert_eq!(
            parse_name(wrong).unwrap_err(),
            format!("invalid condition name '{wrong}'")
        );
    }
    let key = parse_key("s3:ExistingObjectTag/retention").unwrap();
    assert_eq!(key.name(), "ExistingObjectTag/retention");
    assert_eq!(key.to_string(), "s3:ExistingObjectTag/retention");
    assert_eq!(key.var_name(), "${s3:ExistingObjectTag}");
    assert!(key.name.is_valid());
    assert_eq!(key.name.to_string(), "s3:ExistingObjectTag");
    assert_eq!(key.name.string(), "s3:ExistingObjectTag");
    assert_eq!(KeyName::from(String::from("unqualified")).name(), "unqualified");
    assert_eq!(KeyName::from("custom:scope").name(), "custom:scope");
    assert!(!KeyName::from("custom:scope").is_valid());
    assert_eq!(
        parse_key("aws:Nonexistent").unwrap_err(),
        "invalid condition key 'aws:Nonexistent'"
    );
    assert_eq!(COMMON_KEYS_MAP.get(&AWS_USERNAME), Some(&true));
    assert!(JWT_KEYS.iter().any(|key| key.name() == "sub"));

    let base = key.name.to_key();
    let allowed = new_key_set([base.clone(), AWS_SOURCE_IP.to_key()]);
    assert_eq!(allowed.len(), 2);
    assert!(allowed.match_(&key));
    assert!(!allowed.includes(&key));
    assert!(allowed.includes(&base));
    assert!(new_key_set([key.clone()]).match_(&key));
    assert!(new_key_set([key]).difference(&allowed).is_blank());
    assert_eq!(allowed.to_slice(), [AWS_SOURCE_IP.to_key(), base]);
}

#[test]
fn request_values_preferring_exact_names_keep_the_fallback_for_canonical_headers() {
    let key = S3_PREFIX.to_key();
    let mut values = HashMap::from([("Prefix".into(), vec!["archive/".into()])]);
    assert_eq!(get_values_by_key(&values, &key), ["archive/"]);
    values.insert("prefix".into(), vec!["live/".into()]);
    assert_eq!(get_values_by_key(&values, &key), ["live/"]);
    assert!(get_values_by_key(&values, &AWS_USERNAME.to_key()).is_empty());
    assert_eq!(
        path2_bucket_and_object("/archive/releases/v1"),
        ("archive".into(), "releases/v1".into())
    );
    assert_eq!(path2_bucket_and_object("archive"), ("archive".into(), String::new()));
}

#[test]
fn condition_values_round_trip_as_their_original_scalar_types() {
    for (encoded, value) in [
        (r#""archive""#, Value::Str("archive".into())),
        ("-15", Value::Int(-15)),
        ("true", Value::Bool(true)),
    ] {
        let decoded: Value = serde_json::from_str(encoded).unwrap();
        assert_eq!(decoded, value);
        assert_eq!(serde_json::to_string(&decoded).unwrap(), encoded);
    }
    assert_eq!(new_string_value("archive").get_string().unwrap(), "archive");
    assert_eq!(
        Value::Bool(false).get_string().unwrap_err().to_string(),
        "not a string Value"
    );
    assert_eq!(Value::Int(15).to_string(), "15");
    assert_eq!(serde_json::from_str::<Value>("null").unwrap(), Value::Bool(false));
    for input in ["1.5", "9223372036854775808", "{}"] {
        assert!(
            serde_json::from_str::<Value>(input)
                .unwrap_err()
                .to_string()
                .contains("unknown json data")
        );
    }

    let mut values: ValueSet = serde_json::from_str(r#"[false,40,"archive"]"#).unwrap();
    values.add_entry(Value::Bool(false));
    assert_eq!(values.len(), 3);
    assert_eq!(values.to_slice(), (&values).into_iter().cloned().collect::<Vec<_>>());
    assert_eq!(serde_json::to_string(&values).unwrap(), r#"["archive",40,false]"#);
    assert!(values.remove(&Value::Int(40)));
    assert_eq!(serde_json::to_string(&values).unwrap(), r#"["archive",false]"#);
    assert!(!values.is_blank());
    assert!(ValueSet::default().is_blank());
    assert_eq!(
        serde_json::to_string(&ValueSet::default()).unwrap_err().to_string(),
        "invalid value set map[]"
    );
    for (input, diagnostic) in [
        ("{}", "cannot unmarshal object"),
        ("[]", "invalid value"),
        ("[1,1]", "duplicate value found '1'"),
        ("[1.5,{},true]", "unknown json data '[49 46 53]'"),
    ] {
        let error = serde_json::from_str::<ValueSet>(input).unwrap_err().to_string();
        assert!(error.contains(diagnostic), "{input}: {error}");
    }
}

#[test]
fn the_condition_codec_groups_operator_keys_and_evaluates_the_conjunction() {
    let input = r#"{"Null":{"aws:username":false,"s3:prefix":false},"StringEquals":{"s3:prefix":"archive/"}}"#;
    let functions: Functions = serde_json::from_str(input).unwrap();
    assert!(!functions.is_blank());
    assert_eq!(functions.len(), 3);
    let values = HashMap::from([
        ("username".into(), vec!["reader-01".into()]),
        ("prefix".into(), vec!["archive/".into()]),
    ]);
    assert!(functions.evaluate(&values));
    assert!(!functions.evaluate(&HashMap::new()));
    assert!(functions.key_list().includes(&AWS_USERNAME.to_key()));
    assert!(functions.key_list().includes(&S3_PREFIX.to_key()));
    assert_eq!(functions.key_list().len(), 2);
    assert!(functions.string().contains("StringEquals"));
    assert_eq!(
        serde_json::to_string(&functions).unwrap(),
        r#"{"Null":{"aws:username":[false],"s3:prefix":[false]},"StringEquals":{"s3:prefix":["archive/"]}}"#
    );

    let mut reversed = new_functions((&functions).into_iter().rev().cloned().collect::<Vec<_>>());
    assert!(functions.equals(&reversed));
    reversed.pop();
    assert!(!functions.equals(&reversed));
    let same = new_functions(functions.clone());
    assert!(same.equals(&functions));
    let first = functions.clone().into_iter().next().unwrap();
    let mut single = new_functions([first.clone()]);
    assert_eq!(single.len(), 1);
    single.add_entry(first.clone());
    assert_eq!(single.len(), 2);
    assert!(new_functions(first).evaluate(&values));
    assert!(new_functions(()).is_blank());

    let duplicate =
        r#"{"StringEquals":{"s3:prefix":"old/","s3:prefix":"archive/"},"Null":null,"Null":{"aws:username":false}}"#;
    let duplicate: Functions = serde_json::from_str(duplicate).unwrap();
    assert_eq!(duplicate.len(), 2);
    assert!(duplicate.evaluate(&values));
}

#[test]
fn malformed_condition_blocks_report_their_operator_key_or_value() {
    for (input, diagnostic) in [
        ("null", "condition must not be empty"),
        ("{}", "condition must not be empty"),
        ("[]", "cannot unmarshal array"),
        (r#"{"Bool":true}"#, "cannot unmarshal bool"),
        (
            r#"{"Unknown":{"aws:username":"alice"}}"#,
            "invalid condition name 'Unknown'",
        ),
        (
            r#"{"Bool":{"aws:Nonexistent":true}}"#,
            "invalid condition key 'aws:Nonexistent'",
        ),
        (
            r#"{"Bool":{"aws:SecureTransport":"yes"}}"#,
            "value must be a boolean string",
        ),
        (r#"{"StringEquals":{"s3:prefix":[]}}"#, "invalid value"),
    ] {
        let error = serde_json::from_str::<Functions>(input).unwrap_err().to_string();
        assert!(error.contains(diagnostic), "{input}: {error}");
    }
    let string = new_function(
        &parse_name("StringEquals").unwrap(),
        S3_PREFIX.to_key(),
        &ValueSet::default(),
    )
    .unwrap();
    let error = serde_json::to_string(&new_functions(string)).unwrap_err().to_string();
    assert_eq!(error, "invalid value set map[]");
}
