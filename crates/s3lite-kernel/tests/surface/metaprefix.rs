use s3lite_kernel::domain::kernel::metaprefix::{ENV_INTERNAL_META_PREFIX, LOGICAL_CANONICAL, LOGICAL_LOWER, MetaPrefix, canonical, has_internal_prefix, has_internal_prefix_longer, lower, to_logical};
use crate::vendor_tests::compat_fixture;

/// The compatibility profile and `rest` in the two spellings of its internal prefix (lower, canonical).
fn upstream(rest: &str) -> (Vendor, String, String) {
    let (compat, _) = compat_fixture();
    let lower = format!("{}internal-{rest}", compat.header_prefix());
    let canonical = format!("{}Internal-{rest}", compat.header_prefix_canonical());
    (compat, lower, canonical)
}

#[test]
fn parse_accepts_the_two_spellings_and_short_names() {
    let (compat, lower, canonical) = upstream("");
    for value in ["x-s3lite-internal-", "X-S3LITE-INTERNAL-", " s3lite ", "x-s3lite-internal"] {
        assert_eq!(MetaPrefix::parse(value), Ok(MetaPrefix::S3lite), "{value:?}");
        assert_eq!(MetaPrefix::parse_for(&compat, value), Ok(MetaPrefix::S3lite), "{value:?}");
    }
    for value in [lower.as_str(), canonical.as_str(), "upstream", lower.trim_end_matches('-')] {
        assert_eq!(MetaPrefix::parse_for(&compat, value), Ok(MetaPrefix::upstream_of(&compat)), "{value:?}");
        assert!(MetaPrefix::parse(value).is_err(), "{value:?} needs the compatibility profile");
    }
    for bad in ["", "x-other-internal-", "internal", compat.header_prefix(), "x-s3lite-internal-x"] {
        assert!(MetaPrefix::parse(bad).is_err(), "{bad:?}");
        assert!(MetaPrefix::parse_for(&compat, bad).is_err(), "{bad:?}");
    }
}

#[test]
fn lookup_reads_the_setting_once() {
    assert_eq!(MetaPrefix::from_lookup(|_| None), Ok(MetaPrefix::S3lite));
    assert_eq!(MetaPrefix::from_lookup(|_| Some("  ".into())), Ok(MetaPrefix::S3lite));
    let set = |k: &str| (k == ENV_INTERNAL_META_PREFIX).then(|| DEFAULT_META_PREFIX.to_string());
    assert_eq!(MetaPrefix::from_lookup(set), Ok(MetaPrefix::S3lite));
    assert!(MetaPrefix::from_lookup(|_| Some("nope".into())).is_err());
}

#[test]
fn the_upstream_prefix_is_the_one_of_the_vendor() {
    let (compat, lower, canonical) = upstream("");
    let prefix = MetaPrefix::upstream_of(&compat);
    assert_eq!((prefix.lower(), prefix.canonical(), prefix.is_upstream()), (lower.as_str(), canonical.as_str(), true));
    assert_eq!(MetaPrefix::upstream_of(&Vendor::default()), MetaPrefix::S3lite);
    let own = MetaPrefix::S3lite;
    assert_eq!((own.lower(), own.canonical(), own.is_upstream()), (DEFAULT_META_PREFIX, LOGICAL_CANONICAL, false));
}

#[test]
fn an_unset_prefix_is_the_one_of_the_profile() {
    let compat: &'static Vendor = Box::leak(Box::new(compat_fixture().0));
    assert_eq!(MetaPrefix::of(compat), MetaPrefix::upstream_of(compat));
    assert_eq!(MetaPrefix::default(), MetaPrefix::S3lite, "the tests run with the default profile");
}

#[test]
fn keys_are_translated_keeping_the_case_style() {
    let (compat, lower, canonical) = upstream("crc");
    let up = MetaPrefix::upstream_of(&compat);
    assert_eq!(up.to_stored("x-s3lite-internal-crc"), lower);
    assert_eq!(up.to_stored("X-S3lite-Internal-crc"), canonical);
    assert_eq!(up.to_stored(&lower), lower);
}

#[test]
fn the_default_profile_reads_the_prefix_of_every_name_and_leaves_plain_keys() {
    let own = MetaPrefix::S3lite;
    let (_, lower, canonical) = upstream("actual-size");
    assert_eq!(own.to_stored(&canonical), "X-S3lite-Internal-actual-size");
    assert_eq!(own.to_stored(&lower), "x-s3lite-internal-actual-size");
    assert_eq!(own.to_stored(&lower.to_ascii_uppercase()), "x-s3lite-internal-ACTUAL-SIZE");
    assert_eq!(own.to_stored("x-amz-meta-foo"), "x-amz-meta-foo");
    for odd in ["X-OTHER-Internal-a", "x-Other-Internal-a", "X-other-Internal-a", "X-Other-internal-a"] {
        assert_eq!(to_logical(odd), "x-s3lite-internal-a", "{odd} is not canonical");
    }
    assert_eq!(to_logical("X-9ther-Internal-a"), "X-S3lite-Internal-a");
}

#[test]
fn a_compatibility_profile_understands_its_own_prefix_and_the_s3lite_one_only() {
    let (compat, lower, canonical) = upstream("a");
    assert_eq!(split_known(&compat, &lower), Some((false, "a")));
    assert_eq!(split_known(&compat, &canonical), Some((true, "a")));
    assert_eq!(split_known(&compat, "X-S3lite-Internal-a"), Some((true, "a")));
    assert_eq!(split_known(&compat, "x-other-internal-a"), None);
    assert_eq!(split_known(&Vendor::default(), "x-other-internal-a"), Some((false, "a")));
}

#[test]
fn untouched_keys_are_borrowed_not_copied() {
    let own = MetaPrefix::S3lite;
    let (_, lower, _) = upstream("a");
    assert!(matches!(own.to_stored("x-amz-meta-foo"), Cow::Borrowed(_)));
    assert!(matches!(own.to_stored("x-s3lite-internal-a"), Cow::Borrowed(_)));
    assert_eq!(to_logical(&lower), "x-s3lite-internal-a");
    assert!(own.changes(&lower));
    assert!(!own.changes("x-s3lite-internal-a"));
}

#[test]
fn both_spellings_are_reserved() {
    let (_, lower, canonical) = upstream("a");
    for k in ["x-s3lite-internal-a", "X-S3lite-Internal-A", lower.as_str(), canonical.as_str(), &lower.to_ascii_uppercase()] {
        assert!(has_internal_prefix(k), "{k}");
        assert!(has_internal_prefix_longer(k), "{k}");
    }
    assert!(has_internal_prefix("x-s3lite-internal-"));
    assert!(!has_internal_prefix_longer("x-s3lite-internal-"));
    for plain in ["x-amz-meta-x-s3lite-internal-a", "x-s3lite-int", "x-s3lite-internal\u{e9}", "\u{e9}x-s3lite-internal-a", "\u{e9}", "x", "x-", "x--internal-a", "x-a b-internal-c", "y-s3lite-internal-a", "x-s3lite"] {
        assert!(!has_internal_prefix(plain), "{plain}");
    }
}

#[test]
fn user_metadata_keys_follow_the_profile_in_both_directions_keeping_the_case_style() {
    let (compat, _, _) = upstream("a");
    let stored = MetaPrefix::upstream_of(&compat);
    let (lower, canonical) = (format!("{}meta-", compat.header_prefix()), format!("{}Meta-", compat.header_prefix_canonical()));
    let to_logical = |key: &str| MetaPrefix::S3lite.to_stored_in(&compat, key).into_owned();

    assert_eq!(stored.to_stored_in(&compat, "x-s3lite-meta-City"), format!("{lower}City"));
    assert_eq!(stored.to_stored_in(&compat, "X-S3lite-Meta-City"), format!("{canonical}City"));
    assert_eq!(to_logical(&format!("{lower}City")), "x-s3lite-meta-City");
    assert_eq!(to_logical(&format!("{canonical}City")), "X-S3lite-Meta-City");
    assert!(stored.changes_in(&compat, "x-s3lite-meta-a"));
    assert!(!stored.changes_in(&compat, &format!("{lower}a")));
    assert!(!MetaPrefix::S3lite.changes_in(&compat, "x-s3lite-meta-a"));
    // what is not user metadata of the product or of the vendor name the server runs with is left alone
    for plain in ["x-amz-meta-a", "X-Amz-Meta-a", "x-s3lite-met", "x-s3lite-meta", "\u{e9}", "x", "x-", "x--meta-a", "x-a b-meta-c", "y-s3lite-meta-a", "content-type", "x-s3lite-other-a", "x-s3lite-metaa-a", "x\u{e9}", "x-\u{e9}-meta-a", "x-a\u{e9}-meta-a", "x-s3lite-meta"] {
        assert!(matches!(stored.to_stored_in(&compat, plain), Cow::Borrowed(_)), "{plain}");
        assert!(matches!(MetaPrefix::S3lite.to_stored_in(&compat, plain), Cow::Borrowed(_)), "{plain}");
    }
    // the letter case of the prefix is free; the style of the key decides the spelling written
    assert_eq!(stored.to_stored_in(&compat, "x-S3LITE-META-a"), format!("{lower}a"));
    assert_eq!(stored.to_stored_in(&compat, "X-S3LITE-META-a"), format!("{canonical}a"));
    assert_eq!(stored.to_stored_in(&compat, "X-s3lite-meta-a"), format!("{canonical}a"));
    assert_eq!(to_logical(&format!("{}META-a", compat.header_prefix().to_ascii_uppercase())), "X-S3lite-Meta-a");
    // the spelling of a name that is neither the product's nor the server's is nobody's user metadata: it is not translated
    assert!(matches!(stored.to_stored_in(&compat, "x-other-meta-a"), Cow::Borrowed(_)));
    assert!(matches!(MetaPrefix::S3lite.to_stored_in(&compat, "x-other-meta-a"), Cow::Borrowed(_)));
    // a server of the default profile has no other spelling at all
    assert!(matches!(MetaPrefix::S3lite.to_stored_in(&Vendor::default(), &format!("{lower}a")), Cow::Borrowed(_)));
}

#[test]
fn the_two_namespaces_are_chosen_apart() {
    let (compat, _, _) = upstream("a");
    let MetaPrefix::Upstream(spelling) = MetaPrefix::upstream_of(&compat) else { panic!("an upstream prefix") };
    let (lower, canonical) = (format!("{}meta-", compat.header_prefix()), format!("{}Meta-", compat.header_prefix_canonical()));
    // the setting asks for the product's internal keys on a volume of the older server: the user keys stay the older server's
    let internal_own = MetaPrefix::Split { internal: None, user: Some(spelling) };
    assert_eq!((internal_own.lower(), internal_own.is_upstream()), (DEFAULT_META_PREFIX, false));
    assert_eq!(internal_own.to_stored_in(&compat, "x-s3lite-meta-a"), format!("{lower}a"));
    assert_eq!(internal_own.to_stored_in(&compat, "X-s3lite-meta-a"), format!("{canonical}a"));
    assert_eq!(internal_own.to_stored_in(&compat, &format!("{}internal-a", compat.header_prefix())), "x-s3lite-internal-a");
    // the native volume of a profile that fell back to it: the older internal keys, the product's user keys
    let user_own = MetaPrefix::Split { internal: Some(spelling), user: None };
    assert_eq!((user_own.lower(), user_own.is_upstream()), (spelling.lower.as_str(), true));
    assert_eq!(user_own.to_stored_in(&compat, &format!("{lower}a")), "x-s3lite-meta-a");
    assert_eq!(user_own.to_stored_in(&compat, "x-s3lite-internal-a"), format!("{}internal-a", compat.header_prefix()));
}

#[test]
fn on_the_native_volume_the_user_keys_are_the_products_whatever_the_setting() {
    use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
    let (compat, _, _) = upstream("a");
    let native = SysDirs::for_vendor(&Vendor::default());
    assert_eq!(MetaPrefix::S3lite.on_volume(&native), MetaPrefix::S3lite);
    let MetaPrefix::Upstream(spelling) = MetaPrefix::upstream_of(&compat) else { panic!("an upstream prefix") };
    assert_eq!(MetaPrefix::Upstream(spelling).on_volume(&native), MetaPrefix::Split { internal: Some(spelling), user: None });
    // a volume of another name is of no vendor of this process: the prefix stays as it is
    let foreign = SysDirs::for_vendor(&compat);
    let kept = MetaPrefix::Upstream(spelling);
    for volume in [&foreign, &SysDirs::new(".custom.sys").unwrap(), &SysDirs::new(".custom").unwrap()] {
        assert_eq!(MetaPrefix::S3lite.on_volume(volume), MetaPrefix::S3lite);
        assert_eq!(kept.on_volume(volume), kept);
    }
}

#[test]
fn on_the_volume_of_a_compatibility_profile_the_user_keys_are_the_vendors() {
    use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
    let compat: &'static Vendor = Box::leak(Box::new(upstream("a").0));
    let (own, native) = (SysDirs::for_vendor(compat), SysDirs::for_vendor(&Vendor::default()));
    let user = Some(compat.internal_spelling());
    assert_eq!(MetaPrefix::S3lite.on_volume_of(&own, compat), MetaPrefix::Split { internal: None, user });
    assert_eq!(MetaPrefix::of(compat).on_volume_of(&own, compat), MetaPrefix::of(compat));
    let other = MetaPrefix::upstream_of(&Vendor::new("other").unwrap());
    assert_eq!(other.on_volume_of(&own, compat), MetaPrefix::Split { internal: other.internal_of(), user });
    assert_eq!(MetaPrefix::of(compat).on_volume_of(&native, compat), MetaPrefix::Split { internal: Some(compat.internal_spelling()), user: None });
    let custom = SysDirs::new(".custom.sys").unwrap();
    assert_eq!(MetaPrefix::S3lite.on_volume_of(&custom, compat), MetaPrefix::S3lite, "a volume of no vendor keeps the prefix");
}

#[test]
fn logical_spellings_match_the_default() {
    assert_eq!(LOGICAL_LOWER, MetaPrefix::S3lite.lower());
    assert_eq!(LOGICAL_CANONICAL, MetaPrefix::S3lite.canonical());
    assert_eq!(LOGICAL_CANONICAL.to_ascii_lowercase(), LOGICAL_LOWER);
}

