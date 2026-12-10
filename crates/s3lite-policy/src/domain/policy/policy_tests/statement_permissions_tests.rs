use super::*;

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
