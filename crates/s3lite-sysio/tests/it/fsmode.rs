//! Contract of `fsmode::FileMode`: the Go bit layout (wire format), `Display` and the predicates against the answers of
//! the reference implementation (`tests/fixtures/go_filemode/gen.go`), and the translation of real files.
use s3lite_sysio::fsmode::FileMode;

#[test]
fn constants_keep_the_go_bit_layout() {
    assert_eq!(FileMode::DIR.0, 0x8000_0000);
    assert_eq!(FileMode::APPEND.0, 0x4000_0000);
    assert_eq!(FileMode::EXCLUSIVE.0, 0x2000_0000);
    assert_eq!(FileMode::TEMPORARY.0, 0x1000_0000);
    assert_eq!(FileMode::SYMLINK.0, 0x0800_0000);
    assert_eq!(FileMode::DEVICE.0, 0x0400_0000);
    assert_eq!(FileMode::NAMED_PIPE.0, 0x0200_0000);
    assert_eq!(FileMode::SOCKET.0, 0x0100_0000);
    assert_eq!(FileMode::SETUID.0, 0x0080_0000);
    assert_eq!(FileMode::SETGID.0, 0x0040_0000);
    assert_eq!(FileMode::CHAR_DEVICE.0, 0x0020_0000);
    assert_eq!(FileMode::STICKY.0, 0x0010_0000);
    assert_eq!(FileMode::IRREGULAR.0, 0x0008_0000);
    assert_eq!(FileMode::PERM.0, 0o777);
    assert_eq!(FileMode::TYPE.0, 0x8000_0000 | 0x0800_0000 | 0x0400_0000 | 0x0200_0000 | 0x0100_0000 | 0x0020_0000 | 0x0008_0000);
}

#[test]
fn every_row_of_the_reference_table_matches() {
    let rows: Vec<(u32, String, bool, bool, u32, u32)> = serde_json::from_str(include_str!("../fixtures/go_filemode/cases.json")).unwrap();
    assert!(rows.len() > 1500, "fixture shrank to {} rows", rows.len());
    for (bits, text, is_dir, is_regular, perm, kind) in rows {
        let mode = FileMode(bits);
        assert_eq!(mode.to_string(), text, "String of {bits:#x}");
        assert_eq!(mode.is_dir(), is_dir, "IsDir of {bits:#x}");
        assert_eq!(mode.is_regular(), is_regular, "IsRegular of {bits:#x}");
        assert_eq!(mode.perm().0, perm, "Perm of {bits:#x}");
        assert_eq!(mode.type_bits().0, kind, "Type of {bits:#x}");
    }
}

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

#[cfg(unix)]
#[test]
fn from_metadata_translates_st_mode() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("s3lite-fsmode-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o750)).unwrap();
    assert_eq!(FileMode::from_metadata(&std::fs::metadata(&dir).unwrap()), FileMode::DIR | FileMode(0o750));

    let file = dir.join("f");
    std::fs::write(&file, b"x").unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o4755)).unwrap();
    let mode = FileMode::from_metadata(&std::fs::metadata(&file).unwrap());
    assert_eq!(mode, FileMode::SETUID | FileMode(0o755));
    assert!(mode.is_regular() && !mode.is_dir());

    let link = dir.join("l");
    std::os::unix::fs::symlink(&file, &link).unwrap();
    let mode = FileMode::from_metadata(&std::fs::symlink_metadata(&link).unwrap());
    assert!(mode.type_bits() == FileMode::SYMLINK, "{mode}");
    assert_eq!(FileMode::from_metadata(&std::fs::metadata(&link).unwrap()).type_bits(), FileMode(0), "metadata follows the link");

    let null = FileMode::from_metadata(&std::fs::metadata("/dev/null").unwrap());
    assert_eq!(null.type_bits(), FileMode::DEVICE | FileMode::CHAR_DEVICE, "{null}");
    let _ = std::fs::remove_dir_all(&dir);
}
