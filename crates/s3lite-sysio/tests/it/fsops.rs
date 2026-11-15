//! Contract of `fsops`: creation modes, idempotent `mkdir_all`, file-or-directory `remove`, forgiving `remove_all`.
use s3lite_sysio::fsops;
use std::io::ErrorKind;
use std::path::PathBuf;

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("s3lite-fsops-{}-{}", name, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn mkdir_creates_one_level_and_refuses_existing_or_missing_parent() {
    let d = scratch("mkdir");
    fsops::mkdir(d.join("a"), 0o755).unwrap();
    assert!(d.join("a").is_dir());
    assert_eq!(fsops::mkdir(d.join("a"), 0o755).unwrap_err().kind(), ErrorKind::AlreadyExists);
    assert_eq!(fsops::mkdir(d.join("x/y"), 0o755).unwrap_err().kind(), ErrorKind::NotFound);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fsops::mkdir(d.join("private"), 0o700).unwrap();
        assert_eq!(std::fs::metadata(d.join("private")).unwrap().permissions().mode() & 0o777, 0o700);
    }
}

#[test]
fn mkdir_all_is_idempotent_and_refuses_a_file_in_the_way() {
    let d = scratch("mkdir_all");
    fsops::mkdir_all(d.join("a/b/c"), fsops::DEFAULT_DIR_MODE).unwrap();
    fsops::mkdir_all(d.join("a/b/c"), fsops::DEFAULT_DIR_MODE).unwrap();
    assert!(d.join("a/b/c").is_dir());
    std::fs::write(d.join("file"), b"x").unwrap();
    let err = fsops::mkdir_all(d.join("file"), 0o755).unwrap_err();
    assert!(err.raw_os_error().is_some() || err.kind() == ErrorKind::NotADirectory, "{err:?}");
    assert!(fsops::mkdir_all(d.join("file/sub"), 0o755).is_err());
}

#[test]
fn remove_takes_files_symlinks_and_empty_directories_only() {
    let d = scratch("remove");
    std::fs::write(d.join("f"), b"x").unwrap();
    fsops::remove(d.join("f")).unwrap();
    assert!(!d.join("f").exists());
    std::fs::create_dir(d.join("empty")).unwrap();
    fsops::remove(d.join("empty")).unwrap();
    std::fs::create_dir_all(d.join("full/inner")).unwrap();
    assert!(fsops::remove(d.join("full")).is_err(), "a non-empty directory stays");
    assert!(d.join("full/inner").is_dir());
    assert_eq!(fsops::remove(d.join("missing")).unwrap_err().kind(), ErrorKind::NotFound);
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(d.join("full"), d.join("link")).unwrap();
        fsops::remove(d.join("link")).unwrap();
        assert!(d.join("full").is_dir(), "the target of a removed symlink is untouched");
    }
}

#[test]
fn remove_all_is_forgiving_about_missing_paths_and_does_not_follow_symlinks() {
    let d = scratch("remove_all");
    fsops::remove_all(d.join("missing")).unwrap();
    fsops::remove_all("").unwrap();
    std::fs::create_dir_all(d.join("tree/a/b")).unwrap();
    std::fs::write(d.join("tree/a/b/f"), b"x").unwrap();
    fsops::remove_all(d.join("tree")).unwrap();
    assert!(!d.join("tree").exists());
    std::fs::write(d.join("single"), b"x").unwrap();
    fsops::remove_all(d.join("single")).unwrap();
    assert!(!d.join("single").exists());
    #[cfg(unix)]
    {
        std::fs::create_dir_all(d.join("keep")).unwrap();
        std::fs::write(d.join("keep/f"), b"x").unwrap();
        std::os::unix::fs::symlink(d.join("keep"), d.join("link")).unwrap();
        fsops::remove_all(d.join("link")).unwrap();
        assert!(d.join("keep/f").exists());
    }
}

#[test]
fn rename_replaces_the_destination_atomically() {
    let d = scratch("rename");
    std::fs::write(d.join("a"), b"new").unwrap();
    std::fs::write(d.join("b"), b"old").unwrap();
    fsops::rename(d.join("a"), d.join("b")).unwrap();
    assert_eq!(std::fs::read(d.join("b")).unwrap(), b"new");
    assert!(!d.join("a").exists());
    assert_eq!(fsops::rename(d.join("a"), d.join("c")).unwrap_err().kind(), ErrorKind::NotFound);
}
