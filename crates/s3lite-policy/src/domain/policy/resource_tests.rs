use super::*;
use std::collections::HashMap;

#[test]
fn resource_namespaces_keep_bucket_objects_table_resources_and_keys_distinct() {
    let s3 = parse_resource("arn:aws:s3:::audit-logs/events/*").unwrap();
    let table = parse_resource("arn:aws:s3tables:::bucket/warehouse/table/table-01").unwrap();
    let kms = parse_resource("arn:s3lite:kms:::audit-key").unwrap();
    assert_eq!(s3.type_, RESOURCE_ARNS3);
    assert_eq!(table.type_, RESOURCE_ARNS3_TABLES);
    assert_eq!(kms.type_, RESOURCE_ARNKMS);
    assert_eq!(table, new_s3_tables_resource("bucket/warehouse/table/table-01"));
    assert_eq!(kms.to_string(), "arn:s3lite:kms:::audit-key");
    assert_eq!(ResourceARNType::default().string(), "");
    assert!(!Resource::default().is_valid());
    assert!(!new_resource("").is_valid());
    assert!(!new_resource("/audit-logs").is_valid());
    assert!(!parse_resource("arn:s3lite:kms:::archive.key").unwrap().is_valid());
    assert!(
        parse_resource("arn:aws:s3:::/audit-logs")
            .unwrap_err()
            .to_string()
            .contains("starts with '/'")
    );
    assert_eq!(
        parse_resource("audit-logs").unwrap_err().to_string(),
        "invalid resource 'audit-logs'"
    );

    let bare = parse_resource(RESOURCE_ARN_PREFIX).unwrap();
    assert!(bare.is_bare_arn());
    assert!(!s3.is_bare_arn());
    assert!(!parse_resource("*").unwrap().is_bare_arn());
    assert!(!parse_resource("*archive").unwrap().is_bare_arn());
    assert!(
        new_resource_set(bare)
            .validate_strict()
            .unwrap_err()
            .to_string()
            .contains("an ARN prefix with no resource")
    );
    assert!(new_resource_set([s3.clone()]).validate_strict().is_ok());
    assert!(new_resource_set(s3.clone()).validate_s3().is_ok());
    assert!(new_resource_set(s3).validate_vectors().is_ok());
    assert!(new_resource_set(table.clone()).validate_table().is_ok());
    assert!(new_resource_set(kms.clone()).validate_kms().is_ok());
    assert!(
        new_resource_set(kms)
            .validate_s3()
            .unwrap_err()
            .to_string()
            .ends_with("type is not S3")
    );
    assert_eq!(
        new_resource_set(new_resource(""))
            .validate_s3()
            .unwrap_err()
            .to_string(),
        "invalid resource"
    );
}

#[test]
fn table_resource_matching_recognizes_table_and_view_shapes() {
    assert!(is_table_resource_string("bucket/warehouse/table/table-01"));
    assert!(is_table_resource_string("bucket/warehouse/view"));
    assert!(!is_table_resource_string("warehouse/table/table-01"));
    assert!(!is_table_resource_string("bucket/warehouse"));
    assert!(!is_table_resource_string("bucket//table/table-01"));
    assert!(!is_table_resource_string("bucket/warehouse/table/table-01/rows"));
    assert!(!is_table_resource_string("bucket/warehouse/namespace"));
}

#[test]
fn user_name_variables_use_the_first_request_value_and_keep_unresolved_tokens() {
    let objects = new_resource("audit-logs/${aws:username}/event-*.json");
    let values = HashMap::from([("username".into(), vec!["alice".into(), "bob".into()])]);
    assert!(objects.match_("audit-logs/alice/event-01.json", &values));
    assert!(!objects.match_("audit-logs/bob/event-01.json", &values));
    for absent in [
        HashMap::new(),
        HashMap::from([("username".into(), vec![])]),
        HashMap::from([("username".into(), vec![String::new()])]),
    ] {
        assert!(!objects.match_("audit-logs/alice/event-01.json", &absent));
        assert!(objects.match_("audit-logs/${aws:username}/event-01.json", &absent));
    }
    assert!(new_resource("audit-logs/${s3:prefix}/event").match_("audit-logs/${s3:prefix}/event", &values));
    for literal in [
        "reports/cost$",
        "reports/$unclosed",
        "reports/${unclosed",
        "reports/$tag}",
    ] {
        assert!(new_resource(literal).match_(literal, &values));
    }
    assert!(new_resource("audit-logs/latest").match_resource("audit-logs/./latest"));
    assert!(new_resource(".").match_resource("."));
}

#[test]
fn resource_sets_distinguish_bucket_scope_and_keep_a_sorted_unique_wire_form() {
    let bucket = new_resource("archive");
    let objects = new_resource("archive/logs/*");
    let mut resources = new_resource_set(vec![objects.clone(), bucket.clone(), objects.clone()]);
    assert_eq!(resources.len(), 2);
    assert!(resources.bucket_resource_exists());
    assert!(resources.object_resource_exists());
    assert!(resources.validate_bucket("archive").is_ok());
    assert_eq!(
        resources.validate_bucket("backup").unwrap_err().to_string(),
        "bucket name does not match"
    );
    assert_eq!(
        Resource::default().validate_bucket("archive").unwrap_err().to_string(),
        "invalid resource"
    );
    assert!(resources.match_resource("archive/logs/2026.json"));
    assert!(!resources.match_resource("backup/logs/2026.json"));
    assert!(resources.match_("archive/logs/2026.json", &HashMap::new()));
    assert_eq!(resources.string(), "[arn:aws:s3:::archive arn:aws:s3:::archive/logs/*]");
    assert_eq!(
        (&resources).into_iter().cloned().collect::<Vec<_>>(),
        resources.to_slice()
    );
    assert_eq!(resources.clone().into_iter().collect::<Vec<_>>(), resources.to_slice());
    assert!(resources.equals(&new_resource_set([objects.clone(), bucket.clone()])));
    assert_eq!(
        resources.intersection(&new_resource_set(bucket.clone())).to_slice(),
        [bucket.clone()]
    );
    assert!(resources.remove(&bucket));
    assert!(!resources.bucket_resource_exists());
    assert!(!resources.is_blank() && !resources.is_empty());
    let empty = new_resource_set(());
    assert!(empty.is_empty() && empty.is_blank());

    let input = r#"["arn:aws:s3:::archive/logs/*","arn:aws:s3:::archive","arn:aws:s3:::archive"]"#;
    let decoded: ResourceSet = serde_json::from_str(input).unwrap();
    assert_eq!(
        serde_json::to_string(&decoded).unwrap(),
        r#"["arn:aws:s3:::archive","arn:aws:s3:::archive/logs/*"]"#
    );
    assert_eq!(
        serde_json::from_str::<Resource>(r#""arn:aws:s3:::archive""#).unwrap(),
        bucket
    );
    assert_eq!(serde_json::to_string(&bucket).unwrap(), r#""arn:aws:s3:::archive""#);
    assert!(
        serde_json::from_str::<Resource>(r#""archive""#)
            .unwrap_err()
            .to_string()
            .contains("invalid resource 'archive'")
    );
    assert!(
        serde_json::from_str::<ResourceSet>(r#"["archive"]"#)
            .unwrap_err()
            .to_string()
            .contains("invalid resource 'archive'")
    );
    assert!(
        serde_json::to_string(&new_resource_set(Resource::default()))
            .unwrap_err()
            .to_string()
            .contains("invalid resource")
    );
}

#[test]
fn bucket_policy_principals_match_their_accounts_and_report_invalid_documents() {
    let account = "arn:aws:iam::123456789012:root";
    let reader = "arn:aws:iam::123456789012:role/reader";
    let principal = new_principal([reader, account]);
    assert!(principal.is_valid());
    assert!(principal.match_(account));
    assert!(!principal.match_("arn:aws:iam::999999999999:root"));
    assert!(principal.equals(&new_principal(vec![account, reader])));
    assert!(principal.equals(&new_principal(vec![reader.to_owned(), account.to_owned()])));
    assert!(new_principal(account.to_owned()).equals(&new_principal(account)));
    assert_eq!(principal.intersection(&new_principal(reader)).to_slice(), [reader]);
    assert!(principal.string().contains(account));

    let decoded: Principal = serde_json::from_str(&format!(r#"{{"aWs":["{account}","{reader}"]}}"#)).unwrap();
    assert!(principal.equals(&decoded));
    assert_eq!(
        serde_json::to_string(&decoded).unwrap(),
        format!(r#"{{"AWS":["{reader}","{account}"]}}"#)
    );
    let all: Principal = serde_json::from_str(r#""*""#).unwrap();
    assert!(all.match_(reader));
    assert!(!Principal::default().is_valid());
    assert_eq!(
        serde_json::to_string(&Principal::default()).unwrap_err().to_string(),
        "invalid principal {[]}"
    );
    for (input, diagnostic) in [
        (r#""alice""#, "invalid principal 'alice'"),
        ("null", "invalid principal ''"),
        ("true", "cannot unmarshal bool"),
        (r#"{"Service":"s3.amazonaws.com"}"#, "unknown field"),
    ] {
        let error = serde_json::from_str::<Principal>(input).unwrap_err().to_string();
        assert!(error.contains(diagnostic), "{input}: {error}");
    }
}

#[test]
fn a_resource_arn_of_another_vendor_name_names_the_setting_that_reads_it() {
    let message = parse_resource("arn:acme:kms:::*").unwrap_err().to_string();
    assert!(message.starts_with("invalid resource 'arn:acme:kms:::*' (") && message.contains("VENDOR_COMPAT=acme"), "{message}");
}
