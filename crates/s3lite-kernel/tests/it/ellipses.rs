use s3lite_kernel::domain::kernel::ellipses::{
    ArgPattern, Pattern, arg_expander, err_invalid_ellipses_format_fn, err_invalid_list_format_fn,
    find_ellipses_patterns, find_list_patterns, has_ellipses, has_list,
};
use base64::Engine as _;

fn seq(texts: &[&str]) -> Vec<String> {
    texts.iter().map(std::string::ToString::to_string).collect()
}

#[test]
fn has_ellipses_requires_every_argument_to_carry_one() {
    assert!(has_ellipses(&["http://h{1...3}/d"]));
    assert!(has_ellipses(&["{1...3}", "x..."]));
    assert!(has_ellipses(&["{a,b}"]), "both braces count");
    assert!(!has_ellipses(&["{1...3}", "plain"]));
    assert!(!has_ellipses(&["open{ only"]));
    assert!(!has_ellipses(&["close} only"]));
    assert!(has_ellipses(&[]), "vacuously true");
}

#[test]
fn find_ellipsis_patterns_single_range() {
    let ellipses_patterns = find_ellipses_patterns("/data{1...4}").unwrap();
    assert_eq!(ellipses_patterns.len(), 1);
    assert_eq!(ellipses_patterns[0], Pattern { prefix: "/data".into(), suffix: String::new(), seq: seq(&["1", "2", "3", "4"]) });
    assert!(!ellipses_patterns[0].has_suffix());
    assert_eq!(ellipses_patterns.total(), 4);
    assert_eq!(ellipses_patterns[0].expand(), seq(&["/data1", "/data2", "/data3", "/data4"]));
}

#[test]
fn find_ellipsis_patterns_two_ranges_expand_rightmost_slowest() {
    let ellipses_patterns = find_ellipses_patterns("http://host{1...3}/data{1...2}").unwrap();
    assert_eq!(ellipses_patterns.len(), 2);
    assert_eq!(ellipses_patterns[0].seq, seq(&["1", "2"]));
    assert_eq!(ellipses_patterns[1].prefix, "http://host");
    assert_eq!(ellipses_patterns[1].suffix, "/data");
    assert!(ellipses_patterns[1].has_suffix());
    assert_eq!(ellipses_patterns.total(), 6);
    let exp = ellipses_patterns.expand();
    assert_eq!(exp.len(), 6);
    assert_eq!(exp[0], seq(&["http://host1/data", "1"]));
    assert_eq!(exp[2], seq(&["http://host3/data", "1"]));
    assert_eq!(exp[3], seq(&["http://host1/data", "2"]));
}

#[test]
fn ranges_support_padding_hex_and_single_values() {
    let ellipses_patterns = find_ellipses_patterns("d{01...10}").unwrap();
    assert_eq!(ellipses_patterns[0].seq.first().unwrap(), "01");
    assert_eq!(ellipses_patterns[0].seq.last().unwrap(), "10");
    assert_eq!(ellipses_patterns[0].seq.len(), 10);
    assert_eq!(find_ellipses_patterns("d{1...03}").unwrap()[0].seq, seq(&["01", "02", "03"]));
    assert_eq!(find_ellipses_patterns("d{0...3}").unwrap()[0].seq, seq(&["0", "1", "2", "3"]));
    assert_eq!(find_ellipses_patterns("d{a...c}").unwrap()[0].seq, seq(&["a", "b", "c"]));
    assert_eq!(find_ellipses_patterns("d{8...b}").unwrap()[0].seq, seq(&["8", "9", "a", "b"]), "a hex end switches the whole range to hex");
    assert_eq!(find_ellipses_patterns("d{0a...0c}").unwrap()[0].seq, seq(&["0a", "0b", "0c"]));
    assert_eq!(find_ellipses_patterns("d{5...5}").unwrap()[0].seq, seq(&["5"]));
}

#[test]
fn ellipsis_errors() {
    let invalid = |arg: &str| err_invalid_ellipses_format_fn(arg).to_string();
    for bad in ["no pattern", "{1...3", "1...3}", "", "{}"] {
        assert_eq!(find_ellipses_patterns(bad).unwrap_err().to_string(), invalid(bad), "{bad:?}");
    }
    // braces left in the prefix or suffix
    assert_eq!(find_ellipses_patterns("a{b}c{1...3}").unwrap_err().to_string(), invalid("a{b}c{1...3}"));
    assert_eq!(find_ellipses_patterns("{1...3}x}").unwrap_err().to_string(), invalid("{1...3}x}"));
    assert_eq!(find_ellipses_patterns("{3...1}").unwrap_err().to_string(), "incorrect range start 3 cannot be bigger than end 1");
    assert_eq!(find_ellipses_patterns("{x...y}").unwrap_err().to_string(), "strconv.ParseUint: parsing \"x\": invalid syntax");
    assert_eq!(find_ellipses_patterns("{1...y}").unwrap_err().to_string(), "strconv.ParseUint: parsing \"y\": invalid syntax");
    assert_eq!(
        find_ellipses_patterns("{1...99999999999999999999}").unwrap_err().to_string(),
        "strconv.ParseUint: parsing \"99999999999999999999\": value out of range"
    );
    assert!(err_invalid_ellipses_format_fn("x").to_string().contains("invalid ellipsis format in (x)"));
}

#[test]
fn list_patterns() {
    assert!(has_list("disk{a,b}"));
    assert!(!has_list("plain"));
    assert!(!has_list("{a}"));
    let test_list_patterns = find_list_patterns("disk{a,b,c}x").unwrap();
    assert_eq!(test_list_patterns.len(), 1);
    assert_eq!(test_list_patterns[0], Pattern { prefix: "disk".into(), suffix: "x".into(), seq: seq(&["a", "b", "c"]) });
    assert_eq!(test_list_patterns[0].expand(), seq(&["diskax", "diskbx", "diskcx"]));
    assert_eq!(find_list_patterns("{1,2}-{x,y}").unwrap().total(), 4);
}

#[test]
fn list_pattern_errors() {
    assert_eq!(find_list_patterns("plain").unwrap_err().to_string(), "invalid list format in (plain)");
    assert_eq!(err_invalid_list_format_fn("q").to_string(), "invalid list format in (q)");
    assert_eq!(find_list_patterns("{a,,b}").unwrap_err().to_string(), "invalid argument", "empty element");
    assert_eq!(find_list_patterns("{ab}").unwrap_err().to_string(), "invalid argument", "single element");
    assert_eq!(find_list_patterns("a{b}c{1,2}").unwrap_err().to_string(), "invalid ellipsis format in (a{b}c{1,2}), ellipsis range must be provided in format {N...M} where N and M are positive integers, M must be greater than N,  with an allowed minimum range of 4");
}

#[test]
fn arg_expander_edge_cases() {
    assert!(arg_expander(&[]).is_empty());
    assert_eq!(arg_expander(&[seq(&["a", "b"])]), vec![seq(&["a"]), seq(&["b"])]);
    let two = arg_expander(&[seq(&["a", "b"]), seq(&["1", "2"])]);
    assert_eq!(two, vec![seq(&["1", "a"]), seq(&["2", "a"]), seq(&["1", "b"]), seq(&["2", "b"])]);
    let mut arg_pattern = ArgPattern::from(vec![Pattern { prefix: "p".into(), suffix: String::new(), seq: seq(&["1"]) }]);
    arg_pattern.push(Pattern { prefix: String::new(), suffix: "s".into(), seq: seq(&["2", "3"]) });
    assert_eq!(arg_pattern.total(), 2);
    assert_eq!(ArgPattern::default().total(), 1);
    assert!(ArgPattern::default().expand().is_empty());
}

#[test]
fn three_ranges_expand_from_the_right() {
    let ellipses_patterns = find_ellipses_patterns("http://h{1...2}/d{a...b}/x{1...3}").unwrap();
    assert_eq!(ellipses_patterns.len(), 3);
    assert_eq!(ellipses_patterns[0], Pattern { prefix: String::new(), suffix: String::new(), seq: seq(&["1", "2", "3"]) });
    assert_eq!(ellipses_patterns[1], Pattern { prefix: String::new(), suffix: "/x".into(), seq: seq(&["a", "b"]) });
    assert_eq!(ellipses_patterns[2], Pattern { prefix: "http://h".into(), suffix: "/d".into(), seq: seq(&["1", "2"]) });
    assert_eq!(ellipses_patterns.total(), 12);
    // three list groups behave the same way
    let list_patterns = find_list_patterns("{a,b}-{c,d}-{e,f}").unwrap();
    assert_eq!(list_patterns.len(), 3);
    assert_eq!(list_patterns.total(), 8);
}

#[test]
fn an_invalid_range_in_the_rightmost_group_is_reported() {
    assert_eq!(find_ellipses_patterns("x{1...2}/y{3...1}").unwrap_err().to_string(), "incorrect range start 3 cannot be bigger than end 1");
    // a trailing group that is not a valid list is left over in the suffix and rejected
    assert!(find_list_patterns("x{a,b}/y{c}").unwrap_err().to_string().starts_with("invalid ellipsis format in (x{a,b}/y{c})"));
}
