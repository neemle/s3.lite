use super::RespBodyMonitor;
use crate::internal::ioutil::IoCloser;
use std::io::Read;

struct Failing(Option<std::io::ErrorKind>);

impl Read for Failing {
    fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
        Err(std::io::Error::new(self.0.unwrap_or(std::io::ErrorKind::ConnectionReset), "read failed"))
    }
}

impl IoCloser for Failing {
    fn close(&mut self) -> anyhow::Result<()> {
        match self.0 {
            Some(kind) => Err(anyhow::Error::new(std::io::Error::new(kind, "close failed"))),
            None => Ok(()),
        }
    }
}

fn monitor(failing: Failing) -> RespBodyMonitor {
    RespBodyMonitor { read_closer: Box::new(failing), expect_timeouts: false, error_status_once: std::sync::Once::new() }
}

#[test]
fn errors_of_a_body_are_counted_once_when_the_network_is_to_blame_and_never_hide_the_error() {
    let mut other = monitor(Failing(Some(std::io::ErrorKind::InvalidData)));
    assert_eq!(other.close().unwrap_err().to_string(), "close failed");
    let mut network = monitor(Failing(Some(std::io::ErrorKind::ConnectionReset)));
    assert!(network.close().is_err());
    assert!(network.close().is_err(), "the second failure is not counted again");
    let mut buffer = [0u8; 1];
    assert!(network.read(&mut buffer).is_err());
    monitor(Failing(None)).close().unwrap();
}
