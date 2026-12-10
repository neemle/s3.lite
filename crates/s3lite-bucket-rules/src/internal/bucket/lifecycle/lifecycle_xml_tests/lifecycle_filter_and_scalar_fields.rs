use super::*;

#[test]
fn lifecycle_filter_validation_checks_the_combination_and_object_boundaries() {
    let group = format!(
        "<Filter><And><Prefix>reports/</Prefix><ObjectSizeGreaterThan>16</ObjectSizeGreaterThan><ObjectSizeLessThan>1024</ObjectSizeLessThan>{TAG}<Tag><Key>kind</Key><Value>audit report</Value></Tag><Retired/></And></Filter>{TRANSITION}"
    );
    let policy = parse_fields(&group).unwrap();
    policy.ensure_valid(&Retention::default()).unwrap();
    assert_eq!(policy.rules[0].get_prefix(), "reports/");
    let filter = &policy.rules[0].filter;
    assert_eq!(filter.and.tags[0].to_string(), "team=archive");
    assert!(filter.test_tags("team=archive&kind=audit+report&extra=value"));
    assert!(!filter.test_tags("team=archive"));
    assert!(!filter.test_tags("team=archive&kind=wrong"));
    assert!(filter.by_size(17) && filter.by_size(1023));
    assert!(!filter.by_size(16) && !filter.by_size(1024));
    let encoded = String::from_utf8(policy.marshal_xml_bytes().unwrap()).unwrap();
    assert!(
        encoded
            .contains("<ObjectSizeGreaterThan>16</ObjectSizeGreaterThan><ObjectSizeLessThan>1024</ObjectSizeLessThan>")
    );
    assert!(!encoded.contains("Retired"));
    let cached = Filter {
        cached_tags: Some(HashMap::from([("tier".into(), "warm".into())])),
        ..Default::default()
    };
    assert!(cached.test_tags("tier=warm"));
    assert!(!cached.test_tags("tier=cool"));

    for (fields, diagnostic) in [
        ("<Filter><Bogus/></Filter>", "unknown XML Tag"),
        (
            "<Filter><Tag><Key>a</Key><Key>b</Key></Tag></Filter>",
            "duplicated XML Tag",
        ),
        ("<Filter><Tag><Invalid/></Tag></Filter>", "unknown XML Tag"),
        (
            "<Filter><ObjectSizeGreaterThan>large</ObjectSizeGreaterThan></Filter>",
            "invalid digit",
        ),
        (
            "<Filter><ObjectSizeLessThan>small</ObjectSizeLessThan></Filter>",
            "invalid digit",
        ),
        (
            "<Filter><And><ObjectSizeGreaterThan>large</ObjectSizeGreaterThan></And></Filter>",
            "invalid digit",
        ),
        (
            "<Filter><And><ObjectSizeLessThan>small</ObjectSizeLessThan></And></Filter>",
            "invalid digit",
        ),
        (
            "<Filter><And><Tag><Key>a</Key><Invalid/></Tag></And></Filter>",
            "unknown XML Tag",
        ),
    ] {
        let failure = parse_fields(&format!("{fields}{DAYS}")).unwrap_err().to_string();
        assert!(failure.contains(diagnostic), "{fields}: {failure}");
    }
    for (fields, diagnostic) in [
        (
            "<Prefix>old/</Prefix><Filter><Prefix>new/</Prefix></Filter>".to_owned(),
            "published schema",
        ),
        (
            format!("<Filter><Prefix>reports/</Prefix>{TAG}</Filter>"),
            "exactly one",
        ),
        (
            "<Filter><ObjectSizeLessThan>-1</ObjectSizeLessThan></Filter>".into(),
            "published schema",
        ),
        (
            "<Filter><ObjectSizeGreaterThan>-1</ObjectSizeGreaterThan></Filter>".into(),
            "published schema",
        ),
        (
            "<Filter><And><Prefix>reports/</Prefix></And></Filter>".into(),
            "published schema",
        ),
        (format!("<Filter><And>{TAG}{TAG}</And></Filter>"), "Duplicate Tag Keys"),
        (
            format!(
                "<Filter><And><Prefix>reports/</Prefix>{TAG}<ObjectSizeLessThan>-3</ObjectSizeLessThan></And></Filter>"
            ),
            "published schema",
        ),
        (
            format!(
                "<Filter><And><Prefix>reports/</Prefix>{TAG}<ObjectSizeGreaterThan>-3</ObjectSizeGreaterThan></And></Filter>"
            ),
            "published schema",
        ),
        (
            "<Filter><And><Prefix>reports/</Prefix><Tag><Key/></Tag></And></Filter>".into(),
            "TagKey",
        ),
        (
            format!("<Filter><Tag><Key>{}</Key></Tag></Filter>", "a".repeat(129)),
            "TagKey",
        ),
        (
            format!(
                "<Filter><Tag><Key>team</Key><Value>{}</Value></Tag></Filter>",
                "a".repeat(257)
            ),
            "TagValue",
        ),
    ] {
        let failure = parse_fields(&format!("{fields}{DAYS}"))
            .unwrap()
            .ensure_valid(&Retention::default())
            .unwrap_err()
            .to_string();
        assert!(failure.contains(diagnostic), "{fields}: {failure}");
    }

    assert!(Filter::default().ensure_valid().is_err());
    for (field, expected) in [
        (
            "<Filter><ObjectSizeLessThan>10</ObjectSizeLessThan></Filter>".into(),
            [true, false],
        ),
        (
            "<Filter><ObjectSizeGreaterThan>8</ObjectSizeGreaterThan></Filter>".into(),
            [true, true],
        ),
        ("<Filter/>".into(), [true, true]),
        (format!("<Filter>{TAG}</Filter>"), [true, true]),
    ] {
        let policy = parse_fields(&format!("{field}{DAYS}")).unwrap();
        policy.ensure_valid(&Retention::default()).unwrap();
        let filter = &policy.rules[0].filter;
        assert_eq!([filter.by_size(9), filter.by_size(10)], expected);
        assert!(policy.marshal_xml_bytes().is_ok());
    }
    let lower = parse_fields(&format!(
        "<Filter><ObjectSizeGreaterThan>8</ObjectSizeGreaterThan></Filter>{DAYS}"
    ))
    .unwrap();
    assert!(!lower.rules[0].filter.by_size(8));
}

#[test]
fn lifecycle_xml_scalar_fields_keep_direct_text_and_preserve_optional_elements() {
    let rule = parse_fields(&format!(
        "<ID>re<Legacy>ignored</Legacy><!-- hidden -->ports</ID><Prefix>logs/</Prefix><Filter/>{DAYS}"
    ))
    .unwrap();
    rule.ensure_valid(&Retention::default()).unwrap();
    assert_eq!(rule.rules[0].id, "reports");
    assert_eq!(rule.rules[0].prefix.to_string(), "logs/");
    let tag = Tag {
        key: "team".into(),
        ..Default::default()
    };
    assert_eq!(xml_marshal(&tag, "Tag").unwrap(), "<Tag><Key>team</Key></Tag>");
    assert_eq!(xml_marshal(&Tag::default(), "Tag").unwrap(), "<Tag></Tag>");
    let minimum = And {
        object_size_greater_than: 2,
        ..Default::default()
    };
    assert!(!minimum.is_empty());
    assert_eq!(
        xml_marshal(&minimum, "And").unwrap(),
        "<And><ObjectSizeGreaterThan>2</ObjectSizeGreaterThan></And>"
    );
    let maximum = And {
        object_size_less_than: 2,
        ..Default::default()
    };
    assert!(!maximum.is_empty());
    assert!(maximum.by_size(1));
    assert_eq!(
        xml_marshal(&maximum, "And").unwrap(),
        "<And><ObjectSizeLessThan>2</ObjectSizeLessThan></And>"
    );
    let empty_size = parse_fields(&format!("<Filter><ObjectSizeLessThan/></Filter>{DAYS}")).unwrap();
    assert!(empty_size.ensure_valid(&Retention::default()).is_ok());
    let no_tier = parse_fields("<Transition><Days>12</Days></Transition>").unwrap();
    assert!(no_tier.ensure_valid(&Retention::default()).is_err());
    assert!(
        !String::from_utf8(no_tier.marshal_xml_bytes().unwrap())
            .unwrap()
            .contains("StorageClass")
    );
}
