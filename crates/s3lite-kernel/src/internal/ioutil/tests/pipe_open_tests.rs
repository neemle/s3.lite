use super::*;

#[test]
fn read_open_reads_the_announced_size_or_everything() {
    let mut reader = Cursor::new(b"hello world".to_vec());
    assert_eq!(read_open(&mut reader, Some(5)).unwrap(), b"hello");
    let mut reader = Cursor::new(b"hello world".to_vec());
    assert_eq!(read_open(&mut reader, None).unwrap(), b"hello world");
    // a file that is shorter than its announced size is an error
    let mut reader = Cursor::new(b"abc".to_vec());
    assert!(read_open(&mut reader, Some(10)).is_err());
    assert!(read_open(&mut Cursor::new(Vec::new()), Some(0)).unwrap().is_empty());
    assert!(read_open(&mut Cursor::new(Vec::new()), None).unwrap().is_empty());
}

#[tokio::test]
async fn into_result_unpacks_values_errors_and_a_dropped_sender() {
    use tokio::sync::oneshot;
    let (sender, receiver) = oneshot::channel();
    sender.send(Ioret { val: Some(5u8), err: None }).ok();
    assert_eq!(into_result(receiver.await).unwrap(), 5);
    let (sender, receiver) = oneshot::channel::<Ioret<u8>>();
    sender.send(Ioret { val: None, err: Some(anyhow!("work failed")) }).ok();
    assert_eq!(into_result(receiver.await).unwrap_err().to_string(), "work failed");
    // the work task vanished (for example because its runtime was shut down) without answering
    let (sender, receiver) = oneshot::channel::<Ioret<u8>>();
    drop(sender);
    assert_eq!(into_result(receiver.await).unwrap_err().to_string(), "work finished without a result");
}

#[test]
fn read_open_reports_read_errors_in_both_modes() {
    assert_eq!(read_open(&mut FailingRead, Some(4)).unwrap_err().to_string(), "device error");
    assert_eq!(read_open(&mut FailingRead, None).unwrap_err().to_string(), "device error");
}

#[test]
fn copy_aligned_reports_a_failing_direct_io_switch_and_skips_it_for_aligned_data() {
    let mut buffer = vec![0u8; 4096];
    let error = copy_with_alignment(&mut Vec::new(), &mut Cursor::new(vec![1u8; 100]), &mut buffer, 100, &mut || Err(anyhow!("fcntl failed"))).unwrap_err();
    assert_eq!(error.to_string(), "fcntl failed");
    let mut calls = 0;
    let n = copy_with_alignment(&mut Vec::new(), &mut Cursor::new(vec![1u8; 4096]), &mut buffer, 4096, &mut || {
        calls += 1;
        Ok(())
    })
    .unwrap();
    assert_eq!((n, calls), (4096, 0), "an aligned block is written with O_DIRECT still on");
}

#[test]
fn an_open_file_is_read_by_the_size_of_its_stat_and_both_failures_surface() {
    let path = std::env::temp_dir().join(format!("kernel-read-opened-{}", std::process::id()));
    std::fs::write(&path, b"hello").unwrap();
    let mut file = std::fs::File::open(&path).unwrap();
    let (data, state) = read_opened_file(&mut file, &mut |opened| opened.metadata()).unwrap();
    assert_eq!((data.as_slice(), state.len()), (b"hello".as_slice(), 5));
    // fstat fails
    let mut file = std::fs::File::open(&path).unwrap();
    let error = read_opened_file(&mut file, &mut |_| Err(std::io::Error::other("fstat failed"))).unwrap_err();
    assert_eq!(error.to_string(), "fstat failed");
    std::fs::remove_file(&path).unwrap();
    // a directory has a size but cannot be read
    let mut directory = std::fs::File::open(std::env::temp_dir()).unwrap();
    assert!(read_opened_file(&mut directory, &mut |opened| opened.metadata()).is_err());
}

#[test]
fn a_wait_pipe_drains_a_large_write_in_smaller_reads_and_signals_eof() {
    let (mut reader, mut writer) = wait_pipe();
    std::thread::scope(|scope| {
        let producer = scope.spawn(move || {
            let empty = writer.write(b"");
            let written = writer.write_all(b"archive");
            let flushed = writer.flush();
            writer.close_with_error(None).unwrap();
            writer.close_with_error(Some(anyhow!("late producer error"))).unwrap();
            assert_eq!(empty.unwrap(), 0);
            written.unwrap();
            flushed.unwrap();
            assert_eq!(writer.write(b"late write").unwrap_err().kind(), ErrorKind::BrokenPipe);
        });
        let mut first = [0; 3];
        reader.read_exact(&mut first).unwrap();
        assert_eq!(&first, b"arc");
        let mut rest = Vec::new();
        reader.read_to_end(&mut rest).unwrap();
        assert_eq!(rest, b"hive");
        reader.close_with_error(None).unwrap();
        producer.join().unwrap();
    });
}

#[test]
fn canceling_a_wait_pipe_reports_the_reason_to_a_partly_drained_writer() {
    let (mut reader, mut writer) = wait_pipe();
    std::thread::scope(|scope| {
        let producer = scope.spawn(move || {
            let written = writer.write(b"archive");
            writer.close_with_error(None).unwrap();
            let error = written.unwrap_err();
            assert_eq!(error.kind(), ErrorKind::BrokenPipe);
            assert_eq!(error.to_string(), "archive consumer stopped");
        });
        let mut first = [0; 2];
        reader.read_exact(&mut first).unwrap();
        assert_eq!(&first, b"ar");
        reader.close_with_error(Some(anyhow!("archive consumer stopped"))).unwrap();
        reader.close_with_error(Some(anyhow!("late consumer error"))).unwrap();
        let error = reader.read(&mut first).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::BrokenPipe);
        assert_eq!(error.to_string(), "archive consumer stopped");
        producer.join().unwrap();
    });
}

#[test]
fn a_plain_pipe_surfaces_the_first_close_on_either_end() {
    let (mut reader, mut writer) = io_pipe();
    writer.flush().unwrap();
    writer.close_with_error(Some(anyhow!("archive production failed"))).unwrap();
    writer.close().unwrap();
    let mut bytes = [0; 1];
    assert_eq!(reader.read(&mut bytes).unwrap_err().to_string(), "archive production failed");
    assert_eq!(writer.write(b"x").unwrap_err().kind(), ErrorKind::BrokenPipe);

    let (reader, mut writer) = io_pipe();
    reader.close().unwrap();
    let error = writer.write(b"x").unwrap_err();
    assert_eq!(error.kind(), ErrorKind::BrokenPipe);
    assert_eq!(error.to_string(), "io: read/write on closed pipe");
}

#[test]
fn wait_pipe_wrappers_forward_direct_io_to_the_shared_pipe() {
    let (reader, writer) = wait_pipe();
    std::thread::scope(|scope| {
        let writing = scope.spawn(move || {
            assert_eq!(writer.write_from(b"zip").unwrap(), 3);
            writer.close_with_error(None).unwrap();
        });
        let mut contents = [0; 8];
        let n = reader.read_into(&mut contents).unwrap();
        assert_eq!(&contents[..n], b"zip");
        assert_eq!(reader.read_into(&mut contents).unwrap(), 0);
        reader.close_with_error(None).unwrap();
        writing.join().unwrap();
    });
}
