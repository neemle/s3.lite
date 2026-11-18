use super::*;
use anyhow::anyhow;
use std::io::Cursor;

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

struct FailingRead;
impl std::io::Read for FailingRead {
    fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
        Err(std::io::Error::other("device error"))
    }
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
