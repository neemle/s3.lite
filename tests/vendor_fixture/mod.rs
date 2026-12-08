//! The compatibility profile of the parity tests, read from `tests/fixtures/vendor_compat.txt`: line 1 is the vendor name of the
//! original server, line 2 the system volume it wrote, every further line is `<key> <original identifier>`. No Rust source holds
//! the original names; a test binary includes this file with `#[path]`, installs the profile and compares what the code derives
//! with what the fixture recorded.
#![allow(dead_code)]
use s3lite_kernel::domain::kernel::vendor::{self, Vendor};
use s3lite_kernel::domain::kernel::vendor_ident::Ident;

const FIXTURE: &str = include_str!("../fixtures/vendor_compat.txt");

/// The vendor profile of the original server.
pub fn compat_vendor() -> Vendor {
    Vendor::new(FIXTURE.lines().next().expect("the fixture names the vendor")).expect("the fixture name is a valid vendor name")
}

/// The vendor name of the original server, for a test that hands it to another process.
pub fn compat_vendor_name() -> String {
    compat_vendor().name().to_string()
}

/// Installs the compatibility profile as the process-global one (the first thing a parity test does; the same profile again is
/// accepted, so every test of the binary may call it).
pub fn install_compat() -> &'static Vendor {
    vendor::install(compat_vendor()).expect("this binary runs under the compatibility profile only")
}

/// How many lines the fixture records whose key starts with `prefix` (a parity test compares it with the size of its table, so
/// that an identifier added to the code without a line in the fixture is noticed).
pub fn count(prefix: &str) -> usize {
    FIXTURE.lines().skip(2).filter(|line| line.starts_with(prefix)).count()
}

/// Every `(key without prefix, original identifier)` pair the fixture records under keys that start with `prefix`.
pub fn all(prefix: &str) -> Vec<(&'static str, &'static str)> {
    FIXTURE
        .lines()
        .skip(2)
        .filter_map(|line| line.strip_prefix(prefix))
        .filter_map(|rest| rest.split_once(' '))
        .collect()
}

/// The bytes of a file of `tests/fixtures/vendor_compat_bytes/` (hexadecimal text): what the build before DOS-199 stage A4
/// wrote for a fixed value, whatever its profile.
pub fn unhex(text: &str) -> Vec<u8> {
    let text = text.trim();
    (0..text.len()).step_by(2).map(|at| u8::from_str_radix(&text[at..at + 2], 16).expect("hexadecimal text")).collect()
}

/// The original identifier the fixture records under `key`.
pub fn expect(key: &str) -> &'static str {
    FIXTURE
        .lines()
        .skip(2)
        .find_map(|line| line.strip_prefix(key).and_then(|rest| rest.strip_prefix(' ')))
        .unwrap_or_else(|| panic!("the fixture has no line for {key}"))
}

/// `original` with the vendor name of `from` replaced by the one of `to`, in the spellings the identifiers use.
pub fn translate(original: &str, from: &Vendor, to: &Vendor) -> String {
    original.replace(&from.upper(), &to.upper()).replace(&from.brand(), &to.brand()).replace(&from.title(), &to.title()).replace(from.name(), to.name())
}

/// The parity check of one crate: every identifier of `table` (`name`, static) is the original under the compatibility profile
/// and the translated original under the default profile; the table is as long as the fixture's section `ident.<tag>.`.
pub fn assert_parity(tag: &str, table: &[(&str, &Ident)]) {
    check_parity(tag, table, false);
}

/// The same for headers, whose names are the same names in any letter case (the wire spells them in lower case).
pub fn assert_header_parity(tag: &str, table: &[(&str, &Ident)]) {
    check_parity(tag, table, true);
}

fn check_parity(tag: &str, table: &[(&str, &Ident)], fold: bool) {
    let same = |left: &str, right: &str| if fold { left.eq_ignore_ascii_case(right) } else { left == right };
    let prefix = format!("ident.{tag}.");
    assert_eq!(table.len(), count(&prefix), "the table and the fixture list the same identifiers of {tag}");
    let (compat, default) = (compat_vendor(), Vendor::default());
    for (name, ident) in table {
        let original = expect(&format!("{prefix}{name}"));
        let (built, translated) = (ident.build(&compat), ident.build(&default));
        assert!(same(&built, original), "{name} under the compatibility profile: {built} is not {original}");
        // `translate` knows the upper, brand, title and lower spellings of the vendor name; a header may use another (a capital inside the name), so the
        // folded comparison translates the folded original.
        let source = if fold { original.to_ascii_lowercase() } else { original.to_string() };
        let wanted = translate(&source, &compat, &default);
        assert!(same(&translated, &wanted), "{name} under the default profile: {translated} is not {wanted}");
        assert_eq!(ident.text(), ident.build(vendor::active()), "{name} under the active profile");
    }
}
