use s3lite_kernel::domain::kernel::{bucketname, ellipses, set, sysdirs::SysDirs, wildcard, words, xtime};

#[test]
fn padded_endpoint_ranges_expand_with_the_rightmost_range_outermost() {
    let input = "https://kes-{08...10}.rack{a...b}.example:7373";
    assert!(ellipses::has_ellipses(&[input]));
    assert!(!ellipses::has_ellipses(&[input, "https://kes.example"]));
    let ranges = ellipses::find_ellipses_patterns(input).unwrap();
    assert_eq!(ranges.total(), 6);
    assert!(ranges[0].has_suffix());
    assert_eq!(
        ranges.expand().into_iter().map(|parts| parts.concat()).collect::<Vec<_>>(),
        [
            "https://kes-08.racka.example:7373",
            "https://kes-09.racka.example:7373",
            "https://kes-10.racka.example:7373",
            "https://kes-08.rackb.example:7373",
            "https://kes-09.rackb.example:7373",
            "https://kes-10.rackb.example:7373",
        ]
    );
    let hex_range = ellipses::find_ellipses_patterns("http://kes-{0e...11f}").unwrap();
    assert_eq!(&hex_range[0].seq[..4], ["00e", "00f", "010", "011"]);
    assert_eq!(hex_range[0].seq.last().unwrap(), "11f");
    assert!(!hex_range[0].has_suffix());

    let from_zero = ellipses::find_ellipses_patterns("http://disk-{0...3}.example").unwrap();
    let rebuilt = ellipses::ArgPattern::from(from_zero.to_vec());
    assert_eq!(rebuilt.total(), 4);
    assert_eq!(rebuilt.expand()[0], ["http://disk-0.example"]);
    assert!(ellipses::has_ellipses(&["http://{east,west}.example"]));
}

#[test]
fn endpoint_patterns_reject_typos_and_expand_lists_in_order() {
    for (pattern, reason) in [
        ("https://kes.example", "invalid ellipsis format"),
        ("https://kes-{7...4}.example", "range start 7 cannot be bigger than end 4"),
        ("https://kes-{...9}.example", "invalid syntax"),
        ("https://{1...4}.kes-{...9}.example", "invalid syntax"),
        ("https://kes-{1...fffffffffffffffff}.example", "value out of range"),
        ("https://kes-{{2...3}.example", "invalid ellipsis format"),
        ("https://kes-}{2...3}.example", "invalid ellipsis format"),
        ("https://kes-{2...3}{.example", "invalid ellipsis format"),
        ("https://kes-{2...3}.example}", "invalid ellipsis format"),
    ] {
        let error = ellipses::find_ellipses_patterns(pattern).unwrap_err().to_string();
        assert!(error.contains(reason), "{pattern}: {error}");
    }

    let list = "http://{west,east}-kes-{1,3}.example";
    assert!(ellipses::has_list(list));
    assert!(!ellipses::has_list("http://one-kes.example"));
    let mut patterns = ellipses::find_list_patterns(list).unwrap();
    assert_eq!(patterns.expand()[2].concat(), "http://west-kes-3.example");
    let last = patterns.pop().unwrap();
    assert_eq!(last.expand(), ["http://west-kes-", "http://east-kes-"]);
    for bad in ["http://{west,,east}.example", "http://{west}.example", "http://one.example"] {
        assert!(ellipses::find_list_patterns(bad).is_err(), "{bad}");
    }
    assert!(ellipses::ArgPattern::default().expand().is_empty());
}

#[test]
fn object_policy_wildcards_match_slashes_and_one_byte_question_marks() {
    for (pattern, name, expected) in [
        ("", "", true),
        ("", "logs", false),
        ("*", "", true),
        ("logs/*", "logs/january/access.json", true),
        ("logs/*/error?.gz", "logs/error1.gz/older/error2.gz", true),
        ("logs/*/error?.gz", "logs/older/error.gz", false),
        ("tenant/?", "tenant/é", false),
        ("tenant/??", "tenant/é", true),
        ("logs", "logstore", false),
        ("logs?", "logs", false),
    ] {
        assert_eq!(wildcard::match_(pattern, name), expected, "{pattern} against {name}");
    }
    assert!(wildcard::has("logs/202?/"));
    assert!(!wildcard::has("logs/2026/"));
    assert!(wildcard::match_simple("", ""));
    assert!(wildcard::match_simple("*", "logs"));
    assert!(wildcard::match_simple("logs?extra", "logs"));
    assert!(wildcard::match_simple("logs/*202?-later*", "logs/2026/202"));
    assert!(!wildcard::match_simple("logs/*202?-later*", "logs/2026/203"));
    assert!(wildcard::match_simple("logs/*summary", "logs/summary"));
    assert!(wildcard::match_simple("logs/*raw*end", "logs/raw-2026-end"));
    assert!(wildcard::match_simple("logs/*x?y?previous", "logs/xay"));
}

#[test]
fn object_policy_prefixes_stop_at_a_mismatch_or_a_star() {
    let pattern = "archive/20??/reports/*.json";
    assert!(wildcard::match_as_pattern_prefix(pattern, "archive/2026/rep"));
    assert!(wildcard::match_as_pattern_prefix(pattern, "archive/2026/reports/a/b"));
    assert!(!wildcard::match_as_pattern_prefix(pattern, "archive/2026/reviews"));
    assert!(!wildcard::match_as_pattern_prefix("archive", "archives"));
}

#[test]
fn string_sets_filter_policy_actions_and_keep_canonical_order() {
    let mut permitted = set::create_string_set(["UploadPart", "ListParts", "ListParts"]);
    permitted.add_entry("PutObject");
    permitted.remove_entries("UploadPart");
    assert!(permitted.includes("ListParts"));
    assert!(!permitted.includes("UploadPart"));
    assert_eq!(permitted.length(), 2);
    let listed = permitted.func_match(|action, pattern| wildcard::match_(pattern, action), "List*");
    assert_eq!(listed.to_slice(), ["ListParts"]);
    let enabled = set::StringSet::from(vec![String::from("GetObject"), String::from("ListParts")]);
    assert!(permitted.intersection(&enabled).equals(&listed));
    assert_eq!(permitted.difference(&enabled).into_iter().collect::<Vec<_>>(), ["PutObject"]);
    let merged = permitted.union(&enabled).apply_func(str::to_ascii_lowercase);
    assert_eq!(merged.into_iter().collect::<Vec<_>>(), ["getobject", "listparts", "putobject"]);
    assert_eq!((&permitted).into_iter().map(String::as_str).collect::<Vec<_>>(), ["ListParts", "PutObject"]);
    assert_eq!(format!("{permitted:?}"), permitted.string());
    assert_eq!(format!("{permitted}"), permitted.string());
    assert_eq!(set::copy_string_set(&permitted), permitted);
}

#[test]
fn string_sets_load_single_or_multiple_actions_and_encode_a_sorted_array() {
    let mut actions = set::new_string_set();
    assert!(actions.is_blank());
    actions.unmarshal_json(br#"["PutObject","ListParts","PutObject"]"#).unwrap();
    assert_eq!(actions.marshal_json().unwrap(), br#"["ListParts","PutObject"]"#);
    assert_eq!(serde_json::to_value(&actions).unwrap(), serde_json::json!(["ListParts", "PutObject"]));
    actions.unmarshal_json(br#""GetObject""#).unwrap();
    assert_eq!(actions.to_slice(), ["GetObject"]);
    assert!(actions.unmarshal_json(br#"["PutObject",25]"#).is_err());
    assert_eq!(actions.to_slice(), ["GetObject"]);
    actions.unmarshal_json(b"null").unwrap();
    assert!(actions.is_blank());
}

#[test]
fn string_sets_accept_actions_from_iterators_and_expose_ordered_set_operations() {
    let mut selected: set::StringSet = ["PutObject", "ListParts", "ListParts"].map(String::from).into_iter().collect();
    assert_eq!(selected.first().map(String::as_str), Some("ListParts"));
    assert_eq!(selected.pop_last().as_deref(), Some("PutObject"));
    assert_eq!(selected.to_slice(), ["ListParts"]);
}

#[test]
fn bucket_listing_accepts_legacy_names_while_creation_uses_dns_style_names() {
    let system = SysDirs::standard();
    assert!(bucketname::is_valid_bucket_name("Legacy_Archive"));
    assert!(!bucketname::is_valid_bucket_name_strict("Legacy_Archive"));
    assert!(!bucketname::is_reserved_or_invalid_bucket("Legacy_Archive/", false, &system));
    assert!(bucketname::is_reserved_or_invalid_bucket("Legacy_Archive/", true, &system));
    assert!(bucketname::is_reserved_or_invalid_bucket("s3lite/", false, &system));
    assert!(bucketname::is_sys_meta_bucket(&system, system.meta()));
    assert!(bucketname::is_sys_reserved_bucket("s3lite"));
    assert!(bucketname::check_valid_bucket_name_strict("archive-2026").is_ok());
    assert!(bucketname::check_valid_bucket_name("vault:archive").is_ok());
    assert_eq!(bucketname::check_valid_bucket_name("192.0.2.10").unwrap_err().to_string(), "Bucket name cannot be an ip address");
    assert_eq!(bucketname::check_valid_bucket_name(" ").unwrap_err().to_string(), "Bucket name cannot be empty");
    assert_eq!(bucketname::check_valid_bucket_name("ab").unwrap_err().to_string(), "Bucket name cannot be shorter than 3 characters");
    assert_eq!(bucketname::check_valid_bucket_name(&"a".repeat(64)).unwrap_err().to_string(), "Bucket name cannot be longer than 63 characters");
    assert_eq!(bucketname::check_valid_bucket_name_strict("Archive").unwrap_err().to_string(), "Bucket name contains invalid characters");
    assert_eq!(bucketname::validate(""), Err(bucketname::BucketNameError::Empty));
    assert_eq!(bucketname::validate("ab"), Err(bucketname::BucketNameError::TooShort));
    assert_eq!(bucketname::validate(&"a".repeat(64)), Err(bucketname::BucketNameError::TooLong));
    for name in ["archive..west", "archive-.west", "archive.-west"] {
        assert_eq!(bucketname::validate_strict(name), Err(bucketname::BucketNameError::InvalidCharacters));
    }
}

#[test]
fn batch_job_durations_accept_weeks_and_normalize_to_a_single_json_format() {
    let wait: xtime::Duration = serde_json::from_str(r#""1w12.5h30m""#).unwrap();
    let expected = std::time::Duration::from_secs(181 * 3600);
    assert_eq!(wait, xtime::Duration::from(expected));
    assert_eq!(std::time::Duration::from(wait), expected);
    assert_eq!(wait.std_duration(), expected);
    assert_eq!(wait.to_string(), "181h0m0s");
    assert_eq!(format!("{wait:?}"), wait.to_string());
    assert_eq!(wait.marshal_json().unwrap(), br#""181h0m0s""#);
    assert_eq!(serde_json::to_value(wait).unwrap(), serde_json::json!("181h0m0s"));

    let numeric: xtime::Duration = serde_json::from_str("75000000").unwrap();
    assert_eq!(numeric.std_duration(), std::time::Duration::from_millis(75));
    assert!(xtime::parse_duration("0s").unwrap().is_zero());
    assert!(xtime::parse_duration("-1d").is_err());
    assert!(serde_json::from_str::<xtime::Duration>(r#""1y""#).is_err());
    assert!(serde_json::from_str::<xtime::Duration>("1.5").is_err());
}

#[test]
fn command_suggestions_treat_a_transposition_as_a_single_edit() {
    assert_eq!(words::damerau_levenshtein_distance("server", "sevrer"), 1);
    assert_eq!(words::damerau_levenshtein_distance("support", "support"), 0);
    assert_eq!(words::damerau_levenshtein_distance("verify", "verf"), 2);
    assert_eq!(words::damerau_levenshtein_distance("", "server"), 6);
    assert_eq!(words::damerau_levenshtein_distance("server", ""), 6);
}
