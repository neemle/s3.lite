use super::*;

#[test]
fn policy_loading_accepts_an_old_document_and_strict_creation_rejects_ambiguity() {
    let document = br#"{"Version":"2012-10-17","FutureField":true,"Statement":[{"Effect":"Allow","Action":"s3:ListBucket","Resource":"arn:aws:s3:::archive"}]}"#;
    let old = parse_config(document.as_slice()).unwrap();
    assert!(old.is_allowed(&request(LIST_BUCKET_ACTION, "archive", "")));
    assert!(
        parse_config_strict(document.as_slice())
            .unwrap_err()
            .to_string()
            .contains("unknown field \"FutureField\"")
    );
    assert!(
        parse_config_strict(b"[]".as_slice())
            .unwrap_err()
            .to_string()
            .contains("policy document must be a JSON object")
    );
    assert!(
        parse_config_strict(b"{ } { }".as_slice())
            .unwrap_err()
            .to_string()
            .contains("policy document must be a JSON object")
    );
    assert!(parse_config(b"".as_slice()).is_err());
    assert!(
        parse_config(b"[]".as_slice())
            .unwrap_err()
            .to_string()
            .contains("cannot unmarshal array")
    );
    assert!(
        parse_config(br#"{"Version":"2026-11-30"}"#.as_slice())
            .unwrap_err()
            .to_string()
            .contains("invalid version")
    );
    assert!(
        parse_config_strict(br#"{"Version":"2026-11-30"}"#.as_slice())
            .unwrap_err()
            .to_string()
            .contains("invalid version")
    );
    assert_eq!(
        parse_config_strict(br#"{"Version":"2012-10-17","Statement":[]}"#.as_slice())
            .unwrap()
            .version,
        DEFAULT_VERSION
    );
    assert!(
        parse_config_strict(
            br#"{"Statement":[{"Effect":"Allow","Action":"s3:ListBucket","Resource":"arn:aws:s3:::"}]}"#.as_slice()
        )
        .unwrap_err()
        .to_string()
        .contains("ARN prefix with no resource")
    );

    let conditional = br#"{"Statement":[{"Effect":"Allow","Action":"s3:ListBucket","Resource":"arn:aws:s3:::archive","Condition":{"StringEquals":{"s3:prefix":"published/"}}}]}"#;
    let parsed = parse_config_strict(conditional.as_slice()).unwrap();
    let mut args = request(LIST_BUCKET_ACTION, "archive", "");
    assert!(!parsed.is_allowed(&args));
    args.condition_values.insert("prefix".into(), vec!["published/".into()]);
    assert!(parsed.is_allowed(&args));
    let encoded = parsed.marshal_json().unwrap();
    let decoded: Policy = serde_json::from_slice(&encoded).unwrap();
    assert!(parsed.equals(&decoded));
    assert!(parsed.equals(&Policy::unmarshal_json(&encoded).unwrap()));
    assert_eq!(serde_json::to_vec(&parsed).unwrap(), encoded);
}

#[test]
fn failed_policy_reads_return_the_underlying_io_diagnostic() {
    struct MissingContent;
    impl Read for MissingContent {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("policy content unavailable"))
        }
    }
    for error in [
        parse_config(MissingContent).unwrap_err(),
        parse_config_strict(MissingContent).unwrap_err(),
        parse_bucket_policy_config(MissingContent, "archive").unwrap_err(),
    ] {
        assert_eq!(error.to_string(), "policy content unavailable");
    }
}

#[test]
fn merging_policies_deduplicates_by_permissions_and_preserves_the_first_version() {
    let mut grant = allow(GET_OBJECT_ACTION, "archive/*");
    grant.sid = ID::from("first-grant");
    let duplicate = Statement {
        sid: ID::from("duplicated-by-another-policy"),
        ..grant.clone()
    };
    let first = Policy {
        id: ID::from("archive"),
        statements: vec![grant.clone()],
        ..Default::default()
    };
    let second = Policy {
        version: DEFAULT_VERSION.into(),
        statements: vec![duplicate, allow(PUT_OBJECT_ACTION, "archive/*")],
        ..Default::default()
    };
    assert!(merge_all_policies([]).is_blank());
    assert!(first.equals(&merge_all_policies([first.clone()])));
    let combined = first.merge(&second);
    assert_eq!(combined.version, DEFAULT_VERSION);
    assert_eq!(combined.statements.len(), 2);
    assert_eq!(combined.statements[0].sid, grant.sid);
    assert!(combined.is_allowed(&request(PUT_OBJECT_ACTION, "archive", "weekly.json")));
    assert!(!combined.equals(&first));
    let mut changed = combined.clone();
    changed.statements.swap(0, 1);
    assert!(!combined.equals(&changed));
    let renamed = Policy {
        id: ID::from("renamed"),
        ..combined.clone()
    };
    assert!(!combined.equals(&renamed));
    let versionless = Policy {
        version: String::new(),
        ..combined.clone()
    };
    assert!(!combined.equals(&versionless));
    let one_rule = Policy {
        statements: vec![grant],
        ..combined.clone()
    };
    assert!(!combined.equals(&one_rule));
    assert!(combined.equals(&merge_all_policies([combined.clone(), first, second])));
}

#[test]
fn role_and_policy_claims_accept_the_supported_idp_shapes() {
    let claims = HashMap::from([
        ("policy".into(), serde_json::json!([" readonly, , audit ", "audit", 3])),
        ("roleArn".into(), serde_json::json!("arn:s3lite:iam::role/archiver")),
    ]);
    let args = Args {
        claims,
        ..Default::default()
    };
    let (names, present) = args.get_policies("policy");
    assert!(present);
    assert_eq!(names.to_slice(), ["audit", "readonly"]);
    assert_eq!(args.get_role_arn(), "arn:s3lite:iam::role/archiver");
    assert!(!args.get_policies("missing").1);
    assert_eq!(Args::default().get_role_arn(), "");
    let ordered = BTreeMap::from([("policy".into(), serde_json::json!("audit, readonly"))]);
    assert_eq!(get_values_from_claims(&ordered, "policy"), (names, true));
    let mut object = serde_json::Map::from_iter([("policy".into(), serde_json::json!(true))]);
    let (names, present) = get_values_from_claims(&object, "policy");
    assert!(!present && names.is_empty());
    object.insert("policy".into(), serde_json::json!("audit, readonly"));
    assert_eq!(
        get_values_from_claims(&object, "policy").0.to_slice(),
        ["audit", "readonly"]
    );
    object.insert("policy".into(), serde_json::json!(["audit, ,readonly", 7]));
    assert_eq!(
        get_values_from_claims(&object, "policy").0.to_slice(),
        ["audit", "readonly"]
    );
    assert!(!get_values_from_claims(&object, "missing").1);
}

#[test]
fn decoding_policy_keeps_nulls_optional_and_reports_the_first_member_error() {
    assert!(Policy::unmarshal_json(b"null").unwrap().is_blank());
    assert!(
        Policy::unmarshal_json(b"{")
            .unwrap_err()
            .to_string()
            .contains("unexpected end")
    );
    let sparse = Policy::unmarshal_json(br#"{"Version":"2012-10-17","Version":null,"Statement":null}"#).unwrap();
    assert_eq!(sparse.version, DEFAULT_VERSION);
    assert!(sparse.statements.is_empty());
    let raw = br#"{"Statement":[null,{"Sid":"first","Sid":null,"Effect":"Allow","Action":"s3:GetObject","Resource":"arn:aws:s3:::archive/*"},{"Sid":"duplicate","Effect":"Allow","Action":"s3:GetObject","Resource":"arn:aws:s3:::archive/*"}]}"#;
    let policy = Policy::unmarshal_json(raw).unwrap();
    assert_eq!(policy.statements.len(), 2);
    assert_eq!(policy.statements[0], Statement::default());
    assert_eq!(policy.statements[1].sid, "first");
    assert!(
        policy
            .ensure_valid()
            .unwrap_err()
            .to_string()
            .contains("invalid Effect")
    );
    for (input, error) in [
        (r#"{"Statement":[7]}"#, "cannot unmarshal number"),
        (
            r#"{"Statement":[{"Resource":"wrong-namespace","Effect":false}]}"#,
            "invalid resource",
        ),
        (
            r#"{"Statement":[{"Condition":{"Invalid":{"aws:username":"reader"}}}]}"#,
            "invalid condition name",
        ),
    ] {
        let actual = Policy::unmarshal_json(input.as_bytes()).unwrap_err().to_string();
        assert!(actual.contains(error), "{input}: {actual}");
    }
    assert!(
        serde_json::from_str::<Statement>("false")
            .unwrap_err()
            .to_string()
            .contains("cannot unmarshal bool")
    );
}
