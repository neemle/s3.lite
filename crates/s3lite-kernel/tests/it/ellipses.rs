use s3lite_kernel::domain::kernel::ellipses::*;

fn seq(v: &[&str]) -> Vec<String> {
    v.iter().map(std::string::ToString::to_string).collect()
}

#[test]
fn has_ellipses_requires_every_argument_to_carry_one() {
    assert!(HasEllipses(&["http://h{1...3}/d"]));
    assert!(HasEllipses(&["{1...3}", "x..."]));
    assert!(HasEllipses(&["{a,b}"]), "both braces count");
    assert!(!HasEllipses(&["{1...3}", "plain"]));
    assert!(!HasEllipses(&["open{ only"]));
    assert!(!HasEllipses(&["close} only"]));
    assert!(HasEllipses(&[]), "vacuously true");
}

#[test]
fn find_ellipsis_patterns_single_range() {
    let p = FindEllipsesPatterns("/data{1...4}").unwrap();
    assert_eq!(p.len(), 1);
    assert_eq!(p[0], Pattern { Prefix: "/data".into(), Suffix: String::new(), Seq: seq(&["1", "2", "3", "4"]) });
    assert!(!p[0].HasSuffix());
    assert_eq!(p.Total(), 4);
    assert_eq!(p[0].Expand(), seq(&["/data1", "/data2", "/data3", "/data4"]));
}

#[test]
fn find_ellipsis_patterns_two_ranges_expand_rightmost_slowest() {
    let p = FindEllipsesPatterns("http://host{1...3}/data{1...2}").unwrap();
    assert_eq!(p.len(), 2);
    assert_eq!(p[0].Seq, seq(&["1", "2"]));
    assert_eq!(p[1].Prefix, "http://host");
    assert_eq!(p[1].Suffix, "/data");
    assert!(p[1].HasSuffix());
    assert_eq!(p.Total(), 6);
    let exp = p.Expand();
    assert_eq!(exp.len(), 6);
    assert_eq!(exp[0], seq(&["http://host1/data", "1"]));
    assert_eq!(exp[2], seq(&["http://host3/data", "1"]));
    assert_eq!(exp[3], seq(&["http://host1/data", "2"]));
}

#[test]
fn ranges_support_padding_hex_and_single_values() {
    let p = FindEllipsesPatterns("d{01...10}").unwrap();
    assert_eq!(p[0].Seq.first().unwrap(), "01");
    assert_eq!(p[0].Seq.last().unwrap(), "10");
    assert_eq!(p[0].Seq.len(), 10);
    assert_eq!(FindEllipsesPatterns("d{1...03}").unwrap()[0].Seq, seq(&["01", "02", "03"]));
    assert_eq!(FindEllipsesPatterns("d{0...3}").unwrap()[0].Seq, seq(&["0", "1", "2", "3"]));
    assert_eq!(FindEllipsesPatterns("d{a...c}").unwrap()[0].Seq, seq(&["a", "b", "c"]));
    assert_eq!(FindEllipsesPatterns("d{8...b}").unwrap()[0].Seq, seq(&["8", "9", "a", "b"]), "a hex end switches the whole range to hex");
    assert_eq!(FindEllipsesPatterns("d{0a...0c}").unwrap()[0].Seq, seq(&["0a", "0b", "0c"]));
    assert_eq!(FindEllipsesPatterns("d{5...5}").unwrap()[0].Seq, seq(&["5"]));
}

#[test]
fn ellipsis_errors() {
    let invalid = |arg: &str| ErrInvalidEllipsesFormatFn(arg).to_string();
    for bad in ["no pattern", "{1...3", "1...3}", "", "{}"] {
        assert_eq!(FindEllipsesPatterns(bad).unwrap_err().to_string(), invalid(bad), "{bad:?}");
    }
    // braces left in the prefix or suffix
    assert_eq!(FindEllipsesPatterns("a{b}c{1...3}").unwrap_err().to_string(), invalid("a{b}c{1...3}"));
    assert_eq!(FindEllipsesPatterns("{1...3}x}").unwrap_err().to_string(), invalid("{1...3}x}"));
    assert_eq!(FindEllipsesPatterns("{3...1}").unwrap_err().to_string(), "incorrect range start 3 cannot be bigger than end 1");
    assert_eq!(FindEllipsesPatterns("{x...y}").unwrap_err().to_string(), "strconv.ParseUint: parsing \"x\": invalid syntax");
    assert_eq!(FindEllipsesPatterns("{1...y}").unwrap_err().to_string(), "strconv.ParseUint: parsing \"y\": invalid syntax");
    assert_eq!(
        FindEllipsesPatterns("{1...99999999999999999999}").unwrap_err().to_string(),
        "strconv.ParseUint: parsing \"99999999999999999999\": value out of range"
    );
    assert!(ErrInvalidEllipsesFormatFn("x").to_string().contains("invalid ellipsis format in (x)"));
}

#[test]
fn list_patterns() {
    assert!(HasList("disk{a,b}"));
    assert!(!HasList("plain"));
    assert!(!HasList("{a}"));
    let p = FindListPatterns("disk{a,b,c}x").unwrap();
    assert_eq!(p.len(), 1);
    assert_eq!(p[0], Pattern { Prefix: "disk".into(), Suffix: "x".into(), Seq: seq(&["a", "b", "c"]) });
    assert_eq!(p[0].Expand(), seq(&["diskax", "diskbx", "diskcx"]));
    assert_eq!(FindListPatterns("{1,2}-{x,y}").unwrap().Total(), 4);
}

#[test]
fn list_pattern_errors() {
    assert_eq!(FindListPatterns("plain").unwrap_err().to_string(), "invalid list format in (plain)");
    assert_eq!(ErrInvalidListFormatFn("q").to_string(), "invalid list format in (q)");
    assert_eq!(FindListPatterns("{a,,b}").unwrap_err().to_string(), "invalid argument", "empty element");
    assert_eq!(FindListPatterns("{ab}").unwrap_err().to_string(), "invalid argument", "single element");
    assert_eq!(FindListPatterns("a{b}c{1,2}").unwrap_err().to_string(), "invalid ellipsis format in (a{b}c{1,2}), ellipsis range must be provided in format {N...M} where N and M are positive integers, M must be greater than N,  with an allowed minimum range of 4");
}

#[test]
fn arg_expander_edge_cases() {
    assert!(argExpander(&[]).is_empty());
    assert_eq!(argExpander(&[seq(&["a", "b"])]), vec![seq(&["a"]), seq(&["b"])]);
    let two = argExpander(&[seq(&["a", "b"]), seq(&["1", "2"])]);
    assert_eq!(two, vec![seq(&["1", "a"]), seq(&["2", "a"]), seq(&["1", "b"]), seq(&["2", "b"])]);
    let mut p = ArgPattern::from(vec![Pattern { Prefix: "p".into(), Suffix: String::new(), Seq: seq(&["1"]) }]);
    p.push(Pattern { Prefix: String::new(), Suffix: "s".into(), Seq: seq(&["2", "3"]) });
    assert_eq!(p.Total(), 2);
    assert_eq!(ArgPattern::default().Total(), 1);
    assert!(ArgPattern::default().Expand().is_empty());
}

#[test]
fn three_ranges_expand_from_the_right() {
    let p = FindEllipsesPatterns("http://h{1...2}/d{a...b}/x{1...3}").unwrap();
    assert_eq!(p.len(), 3);
    assert_eq!(p[0], Pattern { Prefix: String::new(), Suffix: String::new(), Seq: seq(&["1", "2", "3"]) });
    assert_eq!(p[1], Pattern { Prefix: String::new(), Suffix: "/x".into(), Seq: seq(&["a", "b"]) });
    assert_eq!(p[2], Pattern { Prefix: "http://h".into(), Suffix: "/d".into(), Seq: seq(&["1", "2"]) });
    assert_eq!(p.Total(), 12);
    // three list groups behave the same way
    let l = FindListPatterns("{a,b}-{c,d}-{e,f}").unwrap();
    assert_eq!(l.len(), 3);
    assert_eq!(l.Total(), 8);
}

#[test]
fn an_invalid_range_in_the_rightmost_group_is_reported() {
    assert_eq!(FindEllipsesPatterns("x{1...2}/y{3...1}").unwrap_err().to_string(), "incorrect range start 3 cannot be bigger than end 1");
    // a trailing group that is not a valid list is left over in the suffix and rejected
    assert!(FindListPatterns("x{a,b}/y{c}").unwrap_err().to_string().starts_with("invalid ellipsis format in (x{a,b}/y{c})"));
}
