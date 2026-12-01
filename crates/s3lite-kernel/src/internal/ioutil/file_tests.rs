use super::{DISCARD, HardLimitError, append_file, copy_aligned, discard_reader, hard_limit_reader, os_mode, os_open_file, read_file, read_file_with_file_info, same_file};
use std::fs::{self, FileTimes};
use std::io::{Cursor, ErrorKind, Read, Write};
use std::path::PathBuf;
use std::time::{Duration, UNIX_EPOCH};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("kernel-ioutil-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).into_os_string().into_string().unwrap()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn appending_parts_preserves_existing_bytes_and_reports_open_failures() {
    let scratch = Scratch::new();
    let object = scratch.path("object");
    let part = scratch.path("part");
    fs::write(&part, b"first ").unwrap();
    append_file(&object, &part, true).unwrap();
    fs::write(&part, b"second").unwrap();
    append_file(&object, &part, false).unwrap();
    assert_eq!(read_file(&object).unwrap(), b"first second");

    let (bytes, stat) = read_file_with_file_info(&object).unwrap();
    assert_eq!(bytes, b"first second");
    assert_eq!(stat.len(), 12);

    let missing = scratch.path("missing");
    for (error, kind) in [
        (append_file(&object, &missing, false).unwrap_err(), ErrorKind::NotFound),
        (append_file(scratch.0.to_str().unwrap(), &part, false).unwrap_err(), ErrorKind::IsADirectory),
        (append_file(&object, scratch.0.to_str().unwrap(), false).unwrap_err(), ErrorKind::IsADirectory),
        (read_file(&missing).unwrap_err(), ErrorKind::NotFound),
        (read_file_with_file_info(&missing).unwrap_err(), ErrorKind::NotFound),
    ] {
        assert_eq!(error.downcast_ref::<std::io::Error>().unwrap().kind(), kind);
    }
    assert_eq!(fs::read(object).unwrap(), b"first second");
}

#[test]
fn disk_identity_requires_the_same_inode_and_the_same_saved_file_state() {
    use std::os::unix::fs::PermissionsExt;

    let scratch = Scratch::new();
    let path = scratch.path("format");
    let file = fs::File::create(&path).unwrap();
    file.set_times(FileTimes::new().set_modified(UNIX_EPOCH + Duration::from_secs(1))).unwrap();
    file.set_permissions(fs::Permissions::from_mode(0o600)).unwrap();
    let original = file.metadata().unwrap();
    assert!(same_file(&original, &fs::metadata(&path).unwrap()));
    assert_eq!(os_mode(&original) & 0o777, 0o600);

    file.set_times(FileTimes::new().set_modified(UNIX_EPOCH + Duration::from_secs(2))).unwrap();
    let touched = file.metadata().unwrap();
    assert!(!same_file(&original, &touched));

    file.set_permissions(fs::Permissions::from_mode(0o640)).unwrap();
    let changed_mode = file.metadata().unwrap();
    assert!(!same_file(&touched, &changed_mode));

    file.set_len(1).unwrap();
    file.set_times(FileTimes::new().set_modified(changed_mode.modified().unwrap())).unwrap();
    assert!(!same_file(&changed_mode, &file.metadata().unwrap()));

    let different = fs::File::create(scratch.path("replacement")).unwrap();
    assert!(!same_file(&original, &different.metadata().unwrap()));
    assert!(!same_file(&original, &fs::metadata("/proc/self/status").unwrap()));
}

#[test]
fn an_unaligned_tail_can_be_written_through_the_buffered_descriptor() {
    let scratch = Scratch::new();
    let path = scratch.path("part");
    let mut disk = fs::File::create(&path).unwrap();
    let descriptor = disk.try_clone().unwrap();
    let input = b"object tail";
    let mut block = s3lite_sysio::disk::aligned_block(4096);
    let copied = copy_aligned(&mut disk, &mut input.as_slice(), &mut block[..], input.len() as i64, &descriptor).unwrap();
    assert_eq!(copied as usize, input.len());
    assert_eq!(fs::read(&path).unwrap(), input);

    let mut read_write = os_open_file(&path, libc::O_RDWR, 0).unwrap();
    let mut first = [0; 1];
    read_write.read_exact(&mut first).unwrap();
    assert_eq!(&first, b"o");
    read_write.write_all(b"!").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"o!ject tail");

    let mut write_only = os_open_file(&path, libc::O_WRONLY, 0).unwrap();
    assert!(write_only.read(&mut first).is_err());
    write_only.write_all(b"O").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"O!ject tail");
}

#[test]
fn a_bounded_input_reports_overrun_even_after_the_allowed_bytes_were_read() {
    let mut exact = hard_limit_reader(Box::new(Cursor::new(b"part")), 4);
    let mut read = Vec::new();
    assert_eq!(exact.read_to_end(&mut read).unwrap(), 4);
    assert_eq!(read, b"part");

    let mut long = hard_limit_reader(Box::new(Cursor::new(b"parts")), 4);
    let mut first = [0; 4];
    long.read_exact(&mut first).unwrap();
    assert_eq!(&first, b"part");
    for _ in 0..2 {
        let error = long.read(&mut [0; 1]).unwrap_err();
        assert_eq!(error.get_ref().unwrap().downcast_ref::<HardLimitError>(), Some(&HardLimitError::Overread));
        assert_eq!(error.to_string(), "input provided more bytes than specified");
    }
}

#[test]
fn discarding_an_input_drains_it_and_reports_consumed_bytes_to_writers() {
    let mut reader = Cursor::new(b"unneeded object data");
    discard_reader(&mut reader);
    assert_eq!(reader.position(), reader.get_ref().len() as u64);

    let mut sink = DISCARD;
    assert_eq!(sink.write(b"replication body").unwrap(), 16);
    assert_eq!(sink.write_from(b"tail").unwrap(), 4);
    sink.flush().unwrap();
}
