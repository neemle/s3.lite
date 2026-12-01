use super::*;

const SOCKET: i32 = 41;
const INTERFACE: &str = "enp5s0";

fn driver_reply(fd: i32, request: &mut Ifreq) -> io::Result<()> {
    assert_eq!(fd, SOCKET);
    assert_eq!(&request.name[..INTERFACE.len()], INTERFACE.as_bytes());
    assert!(request.name[INTERFACE.len()..].iter().all(|byte| *byte == 0));

    // All three repr(C) request types begin with the command. The caller keeps
    // the corresponding struct alive for the duration of this call.
    unsafe {
        match *request.data.cast::<u32>() {
            ETHTOOL_GDRVINFO => {
                let data = &mut *request.data.cast::<EthtoolDrvinfo>();
                data.driver[..4].copy_from_slice(b"ixgb");
                data.fw_version[..3].copy_from_slice(b"2.1");
            }
            ETHTOOL_GRINGPARAM => {
                let data = &mut *request.data.cast::<EthtoolRing>();
                data.rx_max_pending = 4096;
                data.rx_pending = 512;
            }
            ETHTOOL_GCHANNELS => {
                let data = &mut *request.data.cast::<EthtoolChannels>();
                data.max_combined = 8;
                data.combined_count = 4;
            }
            command => panic!("unexpected ethtool command {command}"),
        }
    }
    Ok(())
}

#[test]
fn ethtool_requests_pass_the_interface_and_decode_the_matching_driver_reply() {
    let socket = IoctlSocket {
        fd: SOCKET,
        invoke: driver_reply,
    };
    let driver = socket.drvinfo(INTERFACE).unwrap();
    assert_eq!(cstr(&driver.driver), "ixgb");
    assert_eq!(cstr(&driver.fw_version), "2.1");
    let ring = socket.ring(INTERFACE).unwrap();
    assert_eq!((ring.rx_max_pending, ring.rx_pending), (4096, 512));
    let channels = socket.channels(INTERFACE).unwrap();
    assert_eq!((channels.max_combined, channels.combined_count), (8, 4));
}

#[test]
fn an_interface_removed_before_collection_reports_the_kernel_error() {
    let socket = IoctlSocket {
        fd: SOCKET,
        invoke: |_, _| Err(io::Error::from_raw_os_error(libc::ENODEV)),
    };
    assert_eq!(socket.drvinfo(INTERFACE).err().as_deref(), Some("no such device"));
    assert_eq!(socket.ring(INTERFACE).err().as_deref(), Some("no such device"));
    assert_eq!(socket.channels(INTERFACE).err().as_deref(), Some("no such device"));
}

#[test]
fn an_interface_name_requires_space_for_its_terminator() {
    let socket = IoctlSocket {
        fd: SOCKET,
        invoke: |_, _| panic!("an overlong interface name must not reach the ioctl"),
    };
    let name = "enp1234567890123";
    assert_eq!(name.len(), 16);
    assert_eq!(socket.drvinfo(name).err().as_deref(), Some("name too long"));
}

#[test]
fn an_interface_at_the_linux_name_limit_leaves_its_nul_terminator() {
    let socket = IoctlSocket {
        fd: SOCKET,
        invoke: |fd, request| {
            assert_eq!(fd, SOCKET);
            assert_eq!(&request.name, b"br-0123456789ab\0");
            // drvinfo passes a live EthtoolDrvinfo for the duration of the call.
            let driver = unsafe { &mut *request.data.cast::<EthtoolDrvinfo>() };
            assert_eq!(driver.cmd, ETHTOOL_GDRVINFO);
            driver.driver[..6].copy_from_slice(b"bridge");
            Ok(())
        },
    };
    let driver = socket.drvinfo("br-0123456789ab").unwrap();
    assert_eq!(cstr(&driver.driver), "bridge");
}
