//! Contract of `fsmode::FileMode`: the Go bit layout (wire format), `Display` and the predicates against the answers of
//! the reference implementation (`tests/fixtures/go_filemode/gen.go`), and the translation of real files.
use s3lite_sysio::fsmode::FileMode;

#[test]
fn operators_and_conversions_work_on_the_raw_bits() {
    let mut mode = FileMode::DIR | FileMode(0o755);
    assert_eq!(mode & FileMode::PERM, FileMode(0o755));
    mode &= !FileMode::DIR;
    assert_eq!(mode, FileMode(0o755));
    mode |= FileMode::SYMLINK;
    assert_eq!(u32::from(mode), 0x0800_0000 | 0o755);
    assert_eq!(FileMode::from(0o600_u32), FileMode(0o600));
    assert_eq!(FileMode::default(), FileMode(0));
}

#[test]
fn the_serde_form_is_the_bare_number() {
    assert_eq!(serde_json::to_string(&(FileMode::DIR | FileMode(0o700))).unwrap(), "2147484096");
    assert_eq!(serde_json::from_str::<FileMode>("420").unwrap(), FileMode(0o644));
}
