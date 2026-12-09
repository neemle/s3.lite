use super::*;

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
