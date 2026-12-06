use super::Decision::{AllowDecision, DenyDecision, NoDecision};
use super::*;
use std::collections::{BTreeMap, HashMap};
use std::io::{self, Read};

fn request(action: Action, bucket: &str, object: &str) -> Args {
    Args {
        action,
        bucket_name: bucket.into(),
        object_name: object.into(),
        ..Default::default()
    }
}

fn allow(action: Action, scope: &str) -> Statement {
    Statement {
        effect: ALLOW,
        actions: new_action_set(action),
        resources: new_resource_set(new_resource(scope)),
        ..Default::default()
    }
}

#[test]
fn matching_denies_win_over_wider_grants_and_ownership() {
    let grant = allow(GET_OBJECT_ACTION, "archive/*");
    let restricted = Statement {
        effect: DENY,
        ..allow(GET_OBJECT_ACTION, "archive/confidential/*")
    };
    let policy = Policy {
        statements: vec![grant, restricted],
        ..Default::default()
    };
    assert!(policy.ensure_valid().is_ok());
    assert!(!policy.is_blank());
    assert!(policy.match_resource("archive/monthly/summary.json"));
    assert!(!policy.match_resource("backup/monthly/summary.json"));
    let read = request(GET_OBJECT_ACTION, "archive", "/monthly/summary.json");
    assert_eq!(policy.decide(&read), AllowDecision);
    assert!(policy.is_allowed(&read));
    let confidential = request(GET_OBJECT_ACTION, "archive", "confidential/summary.json");
    assert_eq!(policy.decide(&confidential), DenyDecision);
    assert_eq!(
        policy.decide(&Args {
            is_owner: true,
            ..confidential.clone()
        }),
        DenyDecision
    );
    assert_eq!(
        policy.decide(&Args {
            deny_only: true,
            ..confidential
        }),
        DenyDecision
    );
    let other = request(PUT_OBJECT_ACTION, "archive", "monthly/summary.json");
    assert_eq!(policy.decide(&other), NoDecision);
    assert!(!policy.is_allowed(&other));
    assert_eq!(
        policy.decide(&Args {
            is_owner: true,
            ..other.clone()
        }),
        AllowDecision
    );
    assert_eq!(
        policy.decide(&Args {
            deny_only: true,
            ..other
        }),
        AllowDecision
    );
    assert!(Policy::default().is_blank());
}

#[test]
fn action_and_resource_exclusions_apply_before_the_allow_decision() {
    let statement = Statement {
        effect: ALLOW,
        not_actions: new_action_set(PUT_OBJECT_ACTION),
        not_resources: new_resource_set(new_resource("archive/confidential/*")),
        ..Default::default()
    };
    assert!(statement.validate_strict().is_ok());
    assert!(statement.is_allowed(&request(GET_OBJECT_ACTION, "archive", "monthly/summary.json")));
    assert!(!statement.is_allowed(&request(PUT_OBJECT_ACTION, "archive", "monthly/summary.json")));
    assert!(!statement.is_allowed(&request(GET_OBJECT_ACTION, "archive", "confidential/summary.json")));
    let output = serde_json::to_string(&statement).unwrap();
    assert_eq!(
        output,
        r#"{"Effect":"Allow","NotAction":["s3:PutObject"],"NotResource":["arn:aws:s3:::archive/confidential/*"]}"#
    );
    let decoded: Statement = serde_json::from_str(&output).unwrap();
    assert!(decoded.equals(&statement));
}

#[test]
fn bucket_policy_changes_require_a_grant_for_the_bucket_itself() {
    let action = Action::from("s3:PutBucketPolicy");
    let args = request(action, "archive-q", "");
    let object_scope = allow(action, "archive-q/*");
    assert!(!object_scope.is_allowed(&args));
    assert!(allow(action, "archive-q").is_allowed(&args));
    // This pattern matches the bare bucket, but the old trailing-slash form did not grant it.
    assert!(!allow(action, "archive-?").is_allowed(&args));
    let deny = Statement {
        effect: DENY,
        ..object_scope
    };
    assert!(!deny.is_allowed(&args));
}

#[test]
fn table_data_grants_use_the_table_id_and_reject_other_tables() {
    let statement = Statement {
        effect: ALLOW,
        actions: new_action_set(Action::from("s3tables:GetTableData")),
        resources: new_resource_set(new_s3_tables_resource("bucket/warehouse/table/daily")),
        ..Default::default()
    };
    assert!(statement.validate_strict().is_ok());
    assert!(statement.is_allowed(&request(
        Action::from("s3tables:GetTableData"),
        "bucket/warehouse",
        "table/daily"
    )));
    assert!(statement.is_allowed(&request(GET_OBJECT_ACTION, "warehouse", "daily/metadata/manifest.json")));
    assert!(statement.is_allowed(&request(GET_OBJECT_ACTION, "bucket/warehouse", "table/daily")));
    assert!(!statement.is_allowed(&request(
        GET_OBJECT_ACTION,
        "warehouse",
        "secret/metadata/manifest.json"
    )));
    assert!(!statement.is_allowed(&request(GET_OBJECT_ACTION, "warehouse", "")));
    assert!(!statement.is_allowed(&request(GET_OBJECT_ACTION, "", "daily/data")));
    assert!(!statement.is_allowed(&request(GET_OBJECT_ACTION, "warehouse/extra", "daily/data")));
}

#[test]
fn administrative_sts_and_kms_resources_follow_their_own_scope() {
    let status = Action::from("admin:ServerInfo");
    let quota = Action::from("admin:GetBucketQuota");
    let sts = Action::from("sts:AssumeRoleWithWebIdentity");
    let kms = Action::from("kms:CreateKey");

    let unscoped = allow(status, "ignored");
    assert!(unscoped.validate_strict().is_ok());
    assert!(unscoped.is_allowed(&request(status, "", "")));
    let scoped = allow(quota, "archive");
    assert!(scoped.validate_strict().is_ok());
    assert!(scoped.is_allowed(&request(quota, "archive", "")));
    assert!(!scoped.is_allowed(&request(quota, "backup", "")));

    let sts_statement = Statement {
        effect: ALLOW,
        actions: new_action_set(sts),
        ..Default::default()
    };
    assert!(sts_statement.validate_strict().is_ok());
    assert!(sts_statement.is_allowed(&request(sts, "", "")));

    let kms_statement = Statement {
        effect: ALLOW,
        actions: new_action_set(kms),
        resources: new_resource_set(parse_resource("arn:s3lite:kms:::archive-key").unwrap()),
        ..Default::default()
    };
    assert!(kms_statement.validate_strict().is_ok());
    assert!(kms_statement.is_allowed(&request(kms, "", "")));
    assert!(kms_statement.is_allowed(&request(kms, "archive-key", "")));
    assert!(!kms_statement.is_allowed(&request(kms, "backup-key", "")));
    let older_kms = Statement {
        resources: ResourceSet::default(),
        ..kms_statement
    };
    assert!(older_kms.is_allowed(&request(kms, "backup-key", "")));

    let vector_action = Action::from("s3vectors:ListVectorBuckets");
    let vector = allow(vector_action, "archive");
    assert!(vector.validate_strict().is_ok());
    assert!(vector.is_allowed(&request(vector_action, "archive", "")));
}

#[test]
fn statement_validation_reports_conflicting_fields_and_incompatible_action_scopes() {
    let statement = allow(GET_OBJECT_ACTION, "archive/*");
    let conflicting_actions = Statement {
        not_actions: new_action_set(PUT_OBJECT_ACTION),
        ..statement.clone()
    };
    let conflicting_resources = Statement {
        not_resources: new_resource_set(new_resource("archive/private/*")),
        ..statement.clone()
    };
    let mixed = Statement {
        actions: new_action_set([GET_OBJECT_ACTION, Action::from("admin:ServerInfo")]),
        ..statement.clone()
    };
    let missing_action = Statement {
        actions: ActionSet::default(),
        ..statement.clone()
    };
    let missing_resource = Statement {
        resources: ResourceSet::default(),
        ..statement.clone()
    };
    let invalid_effect = Statement {
        effect: Effect::from("Audit"),
        ..statement.clone()
    };
    for (entry, diagnostic) in [
        (
            conflicting_actions,
            "Action and NotAction cannot be specified in the same statement",
        ),
        (
            conflicting_resources,
            "Resource and NotResource cannot be specified in the same statement",
        ),
        (mixed, "mixing action types in the same statement is not allowed"),
        (missing_action, "Action must not be empty"),
        (missing_resource, "Resource must not be empty"),
        (invalid_effect, "invalid Effect Audit"),
    ] {
        assert_eq!(entry.ensure_valid().unwrap_err().to_string(), diagnostic);
    }
    let admin = allow(Action::from("admin:GetBucketQuota"), "archive");
    let both = Statement {
        not_resources: new_resource_set(new_resource("backup")),
        ..admin.clone()
    };
    assert!(both.is_valid().is_ok());
    assert_eq!(
        both.validate_strict().unwrap_err().to_string(),
        "Resource and NotResource cannot be specified in the same admin statement"
    );
    let mismatched = Statement {
        resources: new_resource_set(parse_resource("arn:s3lite:kms:::archive-key").unwrap()),
        ..admin
    };
    assert!(
        mismatched
            .validate_strict()
            .unwrap_err()
            .to_string()
            .ends_with("type is not S3")
    );
    let wrong_kms = allow(Action::from("kms:CreateKey"), "archive");
    assert!(
        wrong_kms
            .ensure_valid()
            .unwrap_err()
            .to_string()
            .ends_with("type is not KMS")
    );
    let wrong_table = allow(Action::from("s3tables:GetTableData"), "archive");
    assert!(
        wrong_table
            .ensure_valid()
            .unwrap_err()
            .to_string()
            .ends_with("type is not S3 Tables")
    );
}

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

#[test]
fn malformed_statement_parts_report_their_json_encoding_error() {
    use condition::{S3_PREFIX, new_functions, new_string_equals_func};

    let read = allow(GET_OBJECT_ACTION, "archive/*");
    let invalid_resource = new_resource_set(new_resource("/missing-bucket"));
    let resources = Statement {
        resources: invalid_resource.clone(),
        ..read.clone()
    };
    let exclusions = Statement {
        not_resources: invalid_resource.clone(),
        ..read.clone()
    };
    for state in [resources.clone(), exclusions] {
        let error = serde_json::to_string(&state).unwrap_err().to_string();
        assert!(
            error.contains("*policy.ResourceSet") && error.contains("invalid resource"),
            "{error}"
        );
    }
    let invalid_policy = Policy {
        statements: vec![resources],
        ..Default::default()
    };
    assert!(
        invalid_policy
            .marshal_json()
            .unwrap_err()
            .to_string()
            .contains("invalid resource")
    );
    assert!(
        serde_json::to_string(&invalid_policy)
            .unwrap_err()
            .to_string()
            .contains("invalid resource")
    );
    let empty_operand = new_string_equals_func("", S3_PREFIX.to_key(), &[]).unwrap();
    let conditions = new_functions(empty_operand);
    let state = Statement {
        conditions: conditions.clone(),
        ..read
    };
    let diagnostic = "invalid value set map[]";
    assert!(
        serde_json::to_string(&state)
            .unwrap_err()
            .to_string()
            .contains(diagnostic)
    );

    let bucket = BPStatement {
        effect: ALLOW,
        principal: new_principal("*"),
        actions: new_action_set(LIST_BUCKET_ACTION),
        resources: new_resource_set(new_resource("archive")),
        ..Default::default()
    };
    let error = serde_json::to_string(&BPStatement {
        principal: Principal::default(),
        ..bucket.clone()
    })
    .unwrap_err();
    assert!(error.to_string().contains("*policy.Principal"));
    let error = serde_json::to_string(&BPStatement {
        resources: invalid_resource.clone(),
        ..bucket.clone()
    })
    .unwrap_err();
    assert!(error.to_string().contains("invalid resource"));
    let error = serde_json::to_string(&BPStatement {
        not_resources: invalid_resource,
        ..bucket.clone()
    })
    .unwrap_err();
    assert!(error.to_string().contains("invalid resource"));
    let error = serde_json::to_string(&BPStatement { conditions, ..bucket }).unwrap_err();
    assert!(error.to_string().contains(diagnostic));
}

#[test]
fn statement_equality_compares_permissions_field_by_field() {
    let read = allow(GET_OBJECT_ACTION, "archive/*");
    for changed in [
        Statement {
            effect: DENY,
            ..read.clone()
        },
        Statement {
            not_actions: new_action_set(PUT_OBJECT_ACTION),
            ..read.clone()
        },
        Statement {
            resources: new_resource_set(new_resource("backup/*")),
            ..read.clone()
        },
        Statement {
            not_resources: new_resource_set(new_resource("archive/private/*")),
            ..read.clone()
        },
    ] {
        assert!(!read.equals(&changed));
    }
    assert!(read.equals(&Statement {
        sid: ID::from("renamed"),
        ..read.clone()
    }));
}

#[test]
fn statement_validation_applies_resource_and_condition_checks_for_the_selected_service() {
    use condition::{S3_PREFIX, new_functions, new_string_equals_func};

    let filter = new_functions(new_string_equals_func("", S3_PREFIX.to_key(), &["released/".to_owned()]).unwrap());
    for (action, resource) in [
        (GET_OBJECT_ACTION, new_resource("archive/*")),
        (Action::from("admin:ServerInfo"), new_resource("archive")),
        (Action::from("sts:AssumeRole"), new_resource("archive")),
        (
            Action::from("s3tables:CreateTable"),
            new_s3_tables_resource("bucket/archive/table/daily"),
        ),
    ] {
        let entry = Statement {
            effect: ALLOW,
            actions: new_action_set(action),
            resources: new_resource_set(resource),
            conditions: filter.clone(),
            ..Default::default()
        };
        let error = entry.is_valid().unwrap_err().to_string();
        assert!(
            error.contains("unsupported condition keys '[s3:prefix]'"),
            "{action}: {error}"
        );
    }
    let table = allow(Action::from("s3tables:CreateTable"), "archive");
    let no_table = Statement {
        resources: ResourceSet::default(),
        ..table
    };
    assert_eq!(
        no_table.is_valid().unwrap_err().to_string(),
        "Resource must not be empty"
    );
    let unscoped_admin = Statement {
        effect: ALLOW,
        actions: new_action_set(Action::from("admin:ServerInfo")),
        ..Default::default()
    };
    assert!(unscoped_admin.validate_strict().is_ok());
    let read = allow(GET_OBJECT_ACTION, "archive/*");
    let key_arn = new_resource_set(parse_resource("arn:s3lite:kms:::archive-key").unwrap());
    assert!(
        Statement {
            resources: key_arn.clone(),
            ..read.clone()
        }
        .is_valid()
        .unwrap_err()
        .to_string()
        .ends_with("type is not S3")
    );
    assert!(
        Statement {
            resources: ResourceSet::default(),
            not_resources: key_arn,
            ..read.clone()
        }
        .is_valid()
        .unwrap_err()
        .to_string()
        .ends_with("type is not S3")
    );
    assert!(allow(Action::from("s3:DoesNotExist"), "archive").is_valid().is_err());
    assert!(
        Statement::default()
            .validate_strict()
            .unwrap_err()
            .to_string()
            .contains("invalid Effect")
    );
    let invalid_exclusion = Statement {
        resources: ResourceSet::default(),
        not_resources: new_resource_set(parse_resource("arn:aws:s3:::").unwrap()),
        ..read
    };
    assert!(
        invalid_exclusion
            .validate_strict()
            .unwrap_err()
            .to_string()
            .contains("ARN prefix with no resource")
    );
}

#[test]
fn the_canned_policy_names_expose_the_expected_permissions() {
    let expected = [
        "readwrite",
        "readonly",
        "consolereadonly",
        "writeonly",
        "diagnostics",
        "tablesAdmin",
        "iamAdmin",
        "infraAdmin",
        "tablesReadWrite",
        "tablesReadOnly",
        "consoleAdmin",
    ];
    assert_eq!(
        DEFAULT_POLICIES
            .iter()
            .map(|item| item.name.as_str())
            .collect::<Vec<_>>(),
        expected
    );
    for (name, action, allowed) in [
        ("readwrite", PUT_OBJECT_ACTION, true),
        ("readonly", PUT_OBJECT_ACTION, false),
        ("writeonly", GET_OBJECT_ACTION, false),
        ("consolereadonly", LIST_BUCKET_ACTION, true),
        ("diagnostics", Action::from("admin:ServerInfo"), true),
        ("iamAdmin", Action::from("admin:CreateUser"), true),
        ("tablesReadOnly", Action::from("s3tables:CreateTable"), false),
        ("tablesReadWrite", Action::from("s3tables:CreateTable"), true),
        ("consoleAdmin", Action::from("kms:CreateKey"), true),
    ] {
        let entry = DEFAULT_POLICIES.iter().find(|entry| entry.name == name).unwrap();
        assert_eq!(
            entry.definition.is_allowed(&request(action, "archive", "weekly.json")),
            allowed,
            "{name}: {action}"
        );
    }
}
