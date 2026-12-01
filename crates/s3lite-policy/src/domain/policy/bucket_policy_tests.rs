use super::*;

fn statement(action: Action, scope: &str) -> BPStatement {
    BPStatement {
        effect: ALLOW,
        principal: new_principal("reader-*"),
        actions: new_action_set(action),
        resources: new_resource_set(new_resource(scope)),
        ..Default::default()
    }
}

fn request(action: Action, account: &str, object: &str) -> BucketPolicyArgs {
    BucketPolicyArgs {
        action,
        account_name: account.into(),
        bucket_name: "archive".into(),
        object_name: object.into(),
        ..Default::default()
    }
}

#[test]
fn bucket_policy_denies_win_and_grants_require_a_matching_principal() {
    let allow = statement(GET_OBJECT_ACTION, "archive/published/*");
    let deny = BPStatement {
        effect: DENY,
        ..statement(GET_OBJECT_ACTION, "archive/published/private/*")
    };
    let policy = BucketPolicy {
        statements: vec![allow, deny],
        ..Default::default()
    };
    assert!(!policy.is_blank());
    assert!(policy.ensure_valid("archive").is_ok());
    assert_eq!(
        policy.ensure_valid("other").unwrap_err().to_string(),
        "bucket name does not match"
    );
    assert!(policy.is_allowed(&request(GET_OBJECT_ACTION, "reader-01", "published/report.json")));
    assert!(!policy.is_allowed(&request(GET_OBJECT_ACTION, "outsider", "published/report.json")));
    assert!(!policy.is_allowed(&request(GET_OBJECT_ACTION, "reader-01", "draft/report.json")));
    assert!(!policy.is_allowed(&request(PUT_OBJECT_ACTION, "reader-01", "published/report.json")));
    let private = request(GET_OBJECT_ACTION, "reader-01", "/published/private/report.json");
    assert!(!policy.is_allowed(&private));
    assert!(!policy.is_allowed(&BucketPolicyArgs {
        is_owner: true,
        ..private
    }));
    assert!(policy.is_allowed(&BucketPolicyArgs {
        is_owner: true,
        ..request(LIST_BUCKET_ACTION, "owner", "")
    }));
}

#[test]
fn bucket_policy_exclusions_keep_the_exact_action_and_path_out_of_a_grant() {
    let entry = BPStatement {
        effect: ALLOW,
        principal: new_principal("reader-01"),
        not_actions: new_action_set(PUT_OBJECT_ACTION),
        not_resources: new_resource_set(new_resource("archive/private/*")),
        ..Default::default()
    };
    assert!(entry.is_valid().is_ok());
    assert!(entry.is_allowed(&request(GET_OBJECT_ACTION, "reader-01", "report.json")));
    assert!(!entry.is_allowed(&request(PUT_OBJECT_ACTION, "reader-01", "report.json")));
    assert!(!entry.is_allowed(&request(GET_OBJECT_ACTION, "reader-01", "private/report.json")));
    // The legacy bucket-policy encoder requires Action even when validation allowed only NotAction.
    let policy = BucketPolicy {
        statements: vec![entry],
        ..Default::default()
    };
    let error = policy.marshal_json().unwrap_err().to_string();
    assert!(
        error.contains("*policy.ActionSet") && error.contains("empty actions not allowed"),
        "{error}"
    );
}

#[test]
fn bucket_policy_validation_checks_effect_principal_action_and_resource_scope() {
    let good = statement(GET_OBJECT_ACTION, "archive/*");
    assert!(good.is_valid().is_ok());
    let no_principal = BPStatement {
        principal: Principal::default(),
        ..good.clone()
    };
    let no_action = BPStatement {
        actions: ActionSet::default(),
        ..good.clone()
    };
    let no_resource = BPStatement {
        resources: ResourceSet::default(),
        ..good.clone()
    };
    let wrong_effect = BPStatement {
        effect: Effect::from("Audit"),
        ..good.clone()
    };
    let action_conflict = BPStatement {
        not_actions: new_action_set(PUT_OBJECT_ACTION),
        ..good.clone()
    };
    let resource_conflict = BPStatement {
        not_resources: new_resource_set(new_resource("archive/private/*")),
        ..good.clone()
    };
    for (candidate, expected) in [
        (no_principal, "invalid Principal {[]}"),
        (no_action, "Action must not be empty"),
        (no_resource, "Resource must not be empty"),
        (wrong_effect, "invalid Effect Audit"),
        (
            action_conflict,
            "Action and NotAction cannot be specified in the same statement",
        ),
        (
            resource_conflict,
            "Resource and NotResource cannot be specified in the same statement",
        ),
    ] {
        assert_eq!(candidate.is_valid().unwrap_err().to_string(), expected);
    }
    assert!(
        statement(GET_OBJECT_ACTION, "archive")
            .is_valid()
            .unwrap_err()
            .to_string()
            .contains("unsupported Resource found")
    );
    assert!(
        statement(LIST_BUCKET_ACTION, "archive/*")
            .is_valid()
            .unwrap_err()
            .to_string()
            .contains("unsupported Resource found")
    );
    let wrong_exclusion = BPStatement {
        resources: ResourceSet::default(),
        not_resources: new_resource_set(new_resource("archive")),
        ..good
    };
    assert!(
        wrong_exclusion
            .is_valid()
            .unwrap_err()
            .to_string()
            .contains("unsupported Resource found")
    );
}

#[test]
fn bucket_policy_codec_keeps_the_first_duplicate_and_checks_the_bound_bucket() {
    let input = br#"{
        "ID":"archive-access","Version":"2012-10-17",
        "Statement":[
            {"Sid":"first","Effect":"Allow","Principal":{"AWS":"reader-01"},"Action":"s3:ListBucket","Resource":"arn:aws:s3:::archive","Condition":{"StringEquals":{"s3:prefix":"published/"}}},
            {"Sid":"duplicate","Effect":"Allow","Principal":{"AWS":"reader-01"},"Action":"s3:ListBucket","Resource":"arn:aws:s3:::archive","Condition":{"StringEquals":{"s3:prefix":"published/"}}},
            {"Effect":"Allow","Principal":"*","Action":"s3:GetObject","NotResource":"arn:aws:s3:::archive/private/*"}
        ]
    }"#;
    let policy = parse_bucket_policy_config(input.as_slice(), "archive").unwrap();
    assert_eq!(policy.statements.len(), 2);
    assert_eq!(policy.statements[0].sid, "first");
    let mut args = request(LIST_BUCKET_ACTION, "reader-01", "");
    assert!(!policy.is_allowed(&args));
    args.condition_values.insert("prefix".into(), vec!["published/".into()]);
    assert!(policy.is_allowed(&args));
    assert!(policy.is_allowed(&request(GET_OBJECT_ACTION, "guest", "published/report.json")));
    assert!(!policy.is_allowed(&request(GET_OBJECT_ACTION, "guest", "private/report.json")));
    let wire = policy.marshal_json().unwrap();
    assert!(policy.equals(&BucketPolicy::unmarshal_json(&wire).unwrap()));
    let decoded: BucketPolicy = serde_json::from_slice(&wire).unwrap();
    assert!(policy.equals(&decoded));
    assert_eq!(serde_json::to_vec(&decoded).unwrap(), wire);
    assert!(!policy.equals(&BucketPolicy::default()));
    assert!(BucketPolicy::default().is_blank());
    assert_eq!(
        BucketPolicy::default().marshal_json().unwrap(),
        br#"{"Version":"","Statement":null}"#
    );
    assert_eq!(
        parse_bucket_policy_config(input.as_slice(), "backup")
            .unwrap_err()
            .to_string(),
        "bucket name does not match"
    );
    for different in [
        BucketPolicy {
            id: ID::from("different"),
            ..policy.clone()
        },
        BucketPolicy {
            version: String::new(),
            ..policy.clone()
        },
        BucketPolicy {
            statements: Vec::new(),
            ..policy.clone()
        },
    ] {
        assert!(!policy.equals(&different));
    }
}

#[test]
fn bucket_policy_parse_errors_preserve_the_field_or_rule_that_failed() {
    for (input, diagnostic) in [
        (r#"[{}]"#, "bucket policy document must be a JSON object"),
        (r#"{"Version":"2026-11-30"}"#, "invalid version"),
        (r#"{"Statement":{}}"#, "cannot unmarshal object"),
        (r#"{"Statement":[false]}"#, "cannot unmarshal bool"),
        (r#"{"Statement":[null]}"#, "invalid Effect"),
        (r#"{"Id":2,"Unknown":true}"#, "cannot unmarshal number"),
        (
            r#"{"Statement":[{"Effect":"Allow","Principal":"*","Action":"s3:GetObject","Resource":"arn:aws:s3:::archive/*","Condition":{"StringEquals":{"s3:prefix":"public/"}}}]}"#,
            "unsupported condition keys",
        ),
    ] {
        let error = parse_bucket_policy_config(input.as_bytes(), "archive")
            .unwrap_err()
            .to_string();
        assert!(error.contains(diagnostic), "{input}: {error}");
    }
    assert!(
        BucketPolicy::unmarshal_json(b"true")
            .unwrap_err()
            .to_string()
            .contains("cannot unmarshal bool")
    );
    assert!(BucketPolicy::unmarshal_json(b"null").unwrap().is_blank());
    assert!(
        BucketPolicy::unmarshal_json(br#"{"Statement":null}"#)
            .unwrap()
            .is_blank()
    );
    assert!(
        BucketPolicy::unmarshal_json(b"{")
            .unwrap_err()
            .to_string()
            .contains("unexpected end")
    );
    assert!(
        BucketPolicy::unmarshal_json(br#"{"Statement":[{}]}"#)
            .unwrap_err()
            .to_string()
            .contains("invalid Effect")
    );
    assert!(
        BucketPolicy {
            version: "future".into(),
            ..Default::default()
        }
        .ensure_valid("archive")
        .unwrap_err()
        .to_string()
        .contains("invalid version")
    );
    assert!(
        BucketPolicy {
            version: "future".into(),
            ..Default::default()
        }
        .marshal_json()
        .unwrap_err()
        .to_string()
        .contains("invalid version")
    );
}

#[test]
fn bucket_statement_equality_ignores_the_id_and_compares_grants_and_exclusions() {
    let read = statement(GET_OBJECT_ACTION, "archive/*");
    for changed in [
        BPStatement {
            effect: DENY,
            ..read.clone()
        },
        BPStatement {
            actions: new_action_set(PUT_OBJECT_ACTION),
            ..read.clone()
        },
        BPStatement {
            resources: new_resource_set(new_resource("archive/releases/*")),
            ..read.clone()
        },
    ] {
        assert!(!read.equals(&changed));
    }
    let excluded_actions = BPStatement {
        actions: ActionSet::default(),
        not_actions: new_action_set(PUT_OBJECT_ACTION),
        ..read.clone()
    };
    let different_actions = BPStatement {
        not_actions: new_action_set(GET_OBJECT_ACTION),
        ..excluded_actions.clone()
    };
    assert!(!excluded_actions.equals(&different_actions));
    let excluded_resources = BPStatement {
        resources: ResourceSet::default(),
        not_resources: new_resource_set(new_resource("archive/private/*")),
        ..read.clone()
    };
    let different_resources = BPStatement {
        not_resources: new_resource_set(new_resource("archive/draft/*")),
        ..excluded_resources.clone()
    };
    assert!(!excluded_resources.equals(&different_resources));
    assert!(read.equals(&BPStatement {
        sid: ID::from("renamed"),
        ..read.clone()
    }));
}

#[test]
fn bucket_statement_fields_remain_available_for_validation_and_diagnostics() {
    let data = br#"{"Statement":[{"Sid":"limited","Sid":null,"Effect":"Allow","Principal":"*","NotAction":"s3:PutObject","Resource":"arn:aws:s3:::archive/*"}]}"#;
    let policy = BucketPolicy::unmarshal_json(data).unwrap();
    let entry = &policy.statements[0];
    assert_eq!(entry.sid, "limited");
    assert!(entry.not_actions.match_(PUT_OBJECT_ACTION));
    let conflicting = BPStatement {
        actions: new_action_set(GET_OBJECT_ACTION),
        ..entry.clone()
    };
    let encoded = serde_json::to_value(&conflicting).unwrap();
    assert_eq!(encoded["NotAction"], serde_json::json!(["s3:PutObject"]));
    assert_eq!(
        conflicting.is_valid().unwrap_err().to_string(),
        "Action and NotAction cannot be specified in the same statement"
    );
}
