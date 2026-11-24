//! DNS stubs on 127.0.0.1: a UDP server that answers every question with scripted SRV records, plus a reply
//! builder for hand-made (and deliberately broken) answers.
use std::io::{Read, Write};
use std::net::{TcpListener, UdpSocket};
use std::sync::{Arc, Mutex};

pub type Rec = (u16, u16, u16, String); // priority, weight, port, target

/// The QNAME of a query, rooted ("_ldap._tcp.example.com.").
pub fn question_name(bytes: &[u8]) -> String {
    let (mut pos, mut name) = (12, String::new());
    while bytes[pos] != 0 {
        let label_len = bytes[pos] as usize;
        name.push_str(&String::from_utf8_lossy(&bytes[pos + 1..pos + 1 + label_len]));
        name.push('.');
        pos += 1 + label_len;
    }
    name
}

pub fn encode_name(name: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for part in name.trim_end_matches('.').split('.').filter(|part| !part.is_empty()) {
        out.push(part.len() as u8);
        out.extend_from_slice(part.as_bytes());
    }
    out.push(0);
    out
}

/// One SRV resource record whose owner is a pointer to the question name.
pub fn srv_rr(prio: u16, weight: u16, port: u16, target: &str) -> Vec<u8> {
    let mut record = vec![0xc0, 0x0c, 0, 33, 0, 1, 0, 0, 0, 60];
    let mut reader = Vec::new();
    for number in [prio, weight, port] {
        reader.extend_from_slice(&number.to_be_bytes());
    }
    reader.extend(encode_name(target));
    record.extend_from_slice(&(reader.len() as u16).to_be_bytes());
    record.extend_from_slice(&reader);
    record
}

/// A reply to `q` with the given response code and answer section (`an` records already encoded).
pub fn reply(bytes: &[u8], rcode: u8, an: &[Vec<u8>]) -> Vec<u8> {
    let mut response = bytes.to_vec();
    response[2] = 0x81;
    response[3] = 0x80 | rcode;
    response[6] = (an.len() >> 8) as u8;
    response[7] = an.len() as u8;
    for answer in an {
        response.extend_from_slice(answer);
    }
    response
}

/// The answer a stub with `records` gives to `q`.
pub fn answer(bytes: &[u8], records: &[Rec], rcode: u8) -> Vec<u8> {
    let an: Vec<Vec<u8>> = if rcode == 0 { records.iter().map(|(prio, w, port, target)| srv_rr(*prio, *w, *port, target)).collect() } else { vec![] };
    reply(bytes, rcode, &an)
}

/// A UDP server: `f` maps a query to the datagram to send back (None: stay silent). Returns "127.0.0.1:port".
pub fn udp_server(mut f: impl FnMut(&[u8]) -> Option<Vec<u8>> + Send + 'static) -> String {
    let sock = UdpSocket::bind("127.0.0.1:0").unwrap();
    let address = sock.local_addr().unwrap().to_string();
    std::thread::spawn(move || {
        let mut buffer = [0u8; 512];
        while let Ok((n, from)) = sock.recv_from(&mut buffer) {
            if let Some(response) = f(&buffer[..n]) {
                let _ = sock.send_to(&response, from);
            }
        }
    });
    address
}

/// A one-shot UDP stub answering every question with the given SRV records.
pub fn stub(records: Vec<Rec>, rcode: u8) -> String {
    udp_server(move |query| Some(answer(query, &records, rcode)))
}

/// Like `stub`, and it logs the question names it was asked.
pub fn logged_stub(records: Vec<Rec>, rcode: u8) -> (String, Arc<Mutex<Vec<String>>>) {
    let log = Arc::new(Mutex::new(Vec::new()));
    let l2 = log.clone();
    let address = udp_server(move |query| {
        l2.lock().unwrap().push(question_name(query));
        Some(answer(query, &records, rcode))
    });
    (address, log)
}

/// UDP answers with the TC bit set, the full answer is served over TCP on the same port.
pub fn truncating_stub(records: Vec<Rec>) -> String {
    // the UDP and the TCP side need the same port number: draw until both are free
    let (sock, tcp) = (0..100)
        .find_map(|_| {
            let sock = UdpSocket::bind("127.0.0.1:0").ok()?;
            let tcp = TcpListener::bind(sock.local_addr().ok()?).ok()?;
            Some((sock, tcp))
        })
        .expect("a port that is free for UDP and TCP");
    let address = sock.local_addr().unwrap();
    std::thread::spawn(move || {
        let mut buffer = [0u8; 512];
        while let Ok((n, from)) = sock.recv_from(&mut buffer) {
            let mut test_answer = answer(&buffer[..n], &[], 0);
            test_answer[2] |= 0x02;
            let _ = sock.send_to(&test_answer, from);
        }
    });
    std::thread::spawn(move || {
        for mut incoming in tcp.incoming().flatten() {
            let mut length_prefix = [0u8; 2];
            if incoming.read_exact(&mut length_prefix).is_err() {
                continue;
            }
            let mut query_bytes = vec![0u8; u16::from_be_bytes(length_prefix) as usize];
            if incoming.read_exact(&mut query_bytes).is_err() {
                continue;
            }
            let response = answer(&query_bytes, &records, 0);
            let mut message = (response.len() as u16).to_be_bytes().to_vec();
            message.extend_from_slice(&response);
            let _ = incoming.write_all(&message);
        }
    });
    address.to_string()
}

/// A free UDP port nobody listens on (datagrams to it are answered with ICMP port unreachable).
pub fn dead_udp_server() -> String {
    UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().to_string()
}

/// A UDP socket on a port where nothing listens on TCP (a TCP connect there is refused).
pub fn udp_socket_without_tcp() -> UdpSocket {
    (0..100)
        .find_map(|_| {
            let sock = UdpSocket::bind("127.0.0.1:0").ok()?;
            std::net::TcpStream::connect(sock.local_addr().ok()?).is_err().then_some(sock)
        })
        .expect("a port that is free for TCP")
}
