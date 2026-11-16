//! Minimal Kafka producer (wire protocol, blocking) standing in for `github.com/IBM/sarama`'s SyncProducer, which is
//! what Go's kafka.go uses. Implemented: bootstrap + Metadata v1 (auto topic creation like sarama's default),
//! Produce v3 with a RecordBatch (magic 2, none/gzip), the sarama hash partitioner (FNV-1a), TLS (rustls) and SASL
//! PLAIN / SCRAM-SHA-256/512 (SaslHandshake v1 + SaslAuthenticate v0). No idempotence/transactions, as in Go.
use s3lite_time::Timestamp;
use super::*;
use anyhow::{anyhow, Error, Result};
use std::collections::HashMap;
use std::sync::Arc;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Mutex;
use std::time::Duration;

/// Largest response frame accepted from a broker (metadata, produce and SASL answers are a few KiB).
pub const MAX_RESPONSE_LEN: i32 = 32 << 20;

const API_PRODUCE: i16 = 0;
const API_METADATA: i16 = 3;
const API_SASL_HANDSHAKE: i16 = 17;
const API_SASL_AUTHENTICATE: i16 = 36;

pub const ErrLeaderNotAvailableText: &str = "kafka server: In the middle of a leadership election, there is currently no leader for this partition and hence it is unavailable for writes";

trait Stream: Read + Write + Send {}
impl<T: Read + Write + Send> Stream for T {}

struct Conn {
    s: Box<dyn Stream>,
    corr: i32,
    client_id: String,
}

fn put_i16(b: &mut Vec<u8>, v: i16) {
    b.extend_from_slice(&v.to_be_bytes());
}
fn put_i32(b: &mut Vec<u8>, v: i32) {
    b.extend_from_slice(&v.to_be_bytes());
}
fn put_i64(b: &mut Vec<u8>, v: i64) {
    b.extend_from_slice(&v.to_be_bytes());
}
fn put_str(b: &mut Vec<u8>, s: &str) {
    put_i16(b, s.len() as i16);
    b.extend_from_slice(s.as_bytes());
}
fn put_varint(b: &mut Vec<u8>, v: i64) {
    let mut u = ((v << 1) ^ (v >> 63)) as u64;
    while u >= 0x80 {
        b.push((u as u8 & 0x7f) | 0x80);
        u >>= 7;
    }
    b.push(u as u8);
}

struct Rd<'a> {
    b: &'a [u8],
    p: usize,
}
impl<'a> Rd<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        if self.p + n > self.b.len() {
            return Err(anyhow!("kafka: short response"));
        }
        let s = &self.b[self.p..self.p + n];
        self.p += n;
        Ok(s)
    }
    fn i8(&mut self) -> Result<i8> {
        Ok(self.take(1)?[0] as i8)
    }
    fn i16(&mut self) -> Result<i16> {
        Ok(i16::from_be_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn i32(&mut self) -> Result<i32> {
        Ok(i32::from_be_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn i64(&mut self) -> Result<i64> {
        Ok(i64::from_be_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn str(&mut self) -> Result<String> {
        let n = self.i16()?;
        if n < 0 {
            return Ok(String::new());
        }
        Ok(String::from_utf8_lossy(self.take(n as usize)?).to_string())
    }
    fn bytes(&mut self) -> Result<Vec<u8>> {
        let n = self.i32()?;
        if n < 0 {
            return Ok(vec![]);
        }
        Ok(self.take(n as usize)?.to_vec())
    }
}

fn kafkaErr(code: i16) -> Error {
    let msg = match code {
        1 => "kafka server: The requested offset is outside the range of offsets maintained by the server for the given topic/partition",
        2 => "kafka server: Message contents does not match its CRC",
        3 => "kafka server: Request was for a topic or partition that does not exist on this broker",
        5 => ErrLeaderNotAvailableText,
        6 => "kafka server: Tried to send a message to a replica that is not the leader for some partition. Your metadata is out of date",
        7 => "kafka server: Request exceeded the user-specified time limit in the request",
        10 => "kafka server: The server has a configurable maximum message size to avoid unbounded memory allocation. This error is thrown if the client attempt to produce a message larger than this maximum",
        17 => "kafka server: Invalid topic name",
        29 => "kafka server: Not authorized to access topic",
        58 => "kafka server: SASL authentication failed",
        33 => "kafka server: The SASL mechanism is not supported",
        _ => return anyhow!("kafka server: unexpected error code {}", code),
    };
    anyhow!("{}", msg)
}

impl Conn {
    fn request(&mut self, api: i16, ver: i16, body: &[u8], expect_response: bool) -> Result<Vec<u8>> {
        self.corr += 1;
        let mut req = Vec::with_capacity(body.len() + 32);
        put_i16(&mut req, api);
        put_i16(&mut req, ver);
        put_i32(&mut req, self.corr);
        put_str(&mut req, &self.client_id);
        req.extend_from_slice(body);
        let mut framed = Vec::with_capacity(req.len() + 4);
        put_i32(&mut framed, req.len() as i32);
        framed.extend_from_slice(&req);
        self.s.write_all(&framed)?;
        self.s.flush()?;
        if !expect_response {
            return Ok(vec![]);
        }
        let mut l = [0u8; 4];
        self.s.read_exact(&mut l)?;
        let n = i32::from_be_bytes(l);
        if n < 4 || n > MAX_RESPONSE_LEN {
            return Err(anyhow!("kafka: invalid response length {}", n));
        }
        // the length is the broker's claim: the buffer grows only as response bytes arrive
        let resp = s3lite_rt::bounded::read_exact_vec(&mut *self.s, n as usize)?;
        let corr = i32::from_be_bytes(resp[..4].try_into().unwrap());
        if corr != self.corr {
            return Err(anyhow!("kafka: correlation id mismatch ({} != {})", corr, self.corr));
        }
        Ok(resp[4..].to_vec())
    }

    fn sasl(&mut self, cfg: &SaramaConfig) -> Result<()> {
        let sasl = &cfg.Net.SASL;
        let mech = if sasl.Mechanism.is_empty() { "PLAIN".to_string() } else { sasl.Mechanism.clone() };
        let mut b = Vec::new();
        put_str(&mut b, &mech);
        let resp = self.request(API_SASL_HANDSHAKE, 1, &b, true)?;
        let mut r = Rd { b: &resp, p: 0 };
        let ec = r.i16()?;
        if ec != 0 {
            return Err(kafkaErr(ec));
        }
        let mut authenticate = |c: &mut Conn, token: &[u8]| -> Result<Vec<u8>> {
            let mut b = Vec::new();
            put_i32(&mut b, token.len() as i32);
            b.extend_from_slice(token);
            let resp = c.request(API_SASL_AUTHENTICATE, 0, &b, true)?;
            let mut r = Rd { b: &resp, p: 0 };
            let ec = r.i16()?;
            let msg = r.str()?;
            if ec != 0 {
                return Err(anyhow!("kafka server: SASL authentication failed: {} ({})", msg, kafkaErr(ec)));
            }
            r.bytes()
        };
        if mech == "PLAIN" {
            let mut tok = Vec::new();
            tok.push(0);
            tok.extend_from_slice(sasl.User.as_bytes());
            tok.push(0);
            tok.extend_from_slice(sasl.Password.as_bytes());
            authenticate(self, &tok)?;
            return Ok(());
        }
        let gen = sasl.SCRAMClientGeneratorFunc.clone().ok_or_else(|| anyhow!("A SCRAMClientGeneratorFunc function must be provided to Net.SASL.SCRAMClientGeneratorFunc"))?;
        let mut sc = gen();
        sc.Begin(&sasl.User, &sasl.Password, "")?;
        let mut msg = sc.Step("")?;
        loop {
            let reply = authenticate(self, msg.as_bytes())?;
            if sc.Done() {
                break;
            }
            msg = sc.Step(&String::from_utf8_lossy(&reply))?;
            if sc.Done() && msg.is_empty() {
                break;
            }
        }
        Ok(())
    }
}

fn tlsStream(cfg: &SaramaConfig, host: &str, tcp: TcpStream) -> Result<Box<dyn Stream>> {
    use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName};
    let p = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let tc = &cfg.Net.TLS.Config;
    let builder = rustls::ClientConfig::builder_with_provider(p.clone()).with_safe_default_protocol_versions().map_err(|e| anyhow!("tls: {}", e))?;
    let builder = if tc.InsecureSkipVerify {
        builder.dangerous().with_custom_certificate_verifier(Arc::new(noVerify(p.signature_verification_algorithms)))
    } else {
        let mut roots = rustls::RootCertStore::empty();
        match &tc.RootCAs {
            Some(pem) => {
                for c in rustls_pemfile::certs(&mut &pem[..]).flatten() {
                    let _ = roots.add(c);
                }
            }
            None => {}
        }
        for c in rustls_native_certs::load_native_certs().certs {
            let _ = roots.add(c);
        }
        builder.with_root_certificates(roots)
    };
    let ccfg = if tc.ClientTLSCert != "" && tc.ClientTLSKey != "" {
        let certs: Vec<CertificateDer<'static>> = rustls_pemfile::certs(&mut &std::fs::read(&tc.ClientTLSCert)?[..]).flatten().collect();
        let key: PrivateKeyDer<'static> = rustls_pemfile::private_key(&mut &std::fs::read(&tc.ClientTLSKey)?[..])?.ok_or_else(|| anyhow!("tls: no private key in {}", tc.ClientTLSKey))?;
        builder.with_client_auth_cert(certs, key).map_err(|e| anyhow!("tls: {}", e))?
    } else {
        builder.with_no_client_auth()
    };
    let name = ServerName::try_from(host.to_string()).map_err(|e| anyhow!("tls: {}", e))?;
    let conn = rustls::ClientConnection::new(Arc::new(ccfg), name).map_err(|e| anyhow!("tls: {}", e))?;
    Ok(Box::new(rustls::StreamOwned::new(conn, tcp)))
}

#[derive(Debug)]
struct noVerify(rustls::crypto::WebPkiSupportedAlgorithms);
impl rustls::client::danger::ServerCertVerifier for noVerify {
    fn verify_server_cert(&self, _: &rustls::pki_types::CertificateDer<'_>, _: &[rustls::pki_types::CertificateDer<'_>], _: &rustls::pki_types::ServerName<'_>, _: &[u8], _: rustls::pki_types::UnixTime) -> std::result::Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(&self, m: &[u8], c: &rustls::pki_types::CertificateDer<'_>, d: &rustls::DigitallySignedStruct) -> std::result::Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(m, c, d, &self.0)
    }
    fn verify_tls13_signature(&self, m: &[u8], c: &rustls::pki_types::CertificateDer<'_>, d: &rustls::DigitallySignedStruct) -> std::result::Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(m, c, d, &self.0)
    }
    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.0.supported_schemes()
    }
}

fn dial(addr: &str, cfg: &SaramaConfig) -> Result<Conn> {
    let timeout = if cfg.Net.DialTimeout.is_zero() { Duration::from_secs(30) } else { cfg.Net.DialTimeout };
    let sa = addr.to_socket_addrs()?.next().ok_or_else(|| anyhow!("kafka: cannot resolve {}", addr))?;
    let tcp = TcpStream::connect_timeout(&sa, timeout)?;
    tcp.set_nodelay(true)?;
    if !cfg.Net.ReadTimeout.is_zero() {
        tcp.set_read_timeout(Some(cfg.Net.ReadTimeout))?;
    }
    if !cfg.Net.WriteTimeout.is_zero() {
        tcp.set_write_timeout(Some(cfg.Net.WriteTimeout))?;
    }
    let host = addr.rsplit_once(':').map(|x| x.0).unwrap_or(addr).trim_matches(|c| c == '[' || c == ']').to_string();
    let s: Box<dyn Stream> = if cfg.Net.TLS.Enable { tlsStream(cfg, &host, tcp)? } else { Box::new(tcp) };
    let mut c = Conn { s, corr: 0, client_id: "sarama".to_string() };
    if cfg.Net.SASL.Enable {
        c.sasl(cfg)?;
    }
    Ok(c)
}

#[derive(Default)]
struct State {
    boot: Option<Conn>,
    brokers: Vec<(i32, String)>,
    topics: HashMap<String, Vec<(i32, i32)>>, // topic -> (partition, leader)
    leaders: HashMap<i32, Conn>,
}

/// KafkaWireClient is the part of sarama.Client + sarama.SyncProducer used by the notification target.
pub struct KafkaWireClient {
    cfg: SaramaConfig,
    addrs: Vec<String>,
    st: Mutex<State>,
}

impl KafkaWireClient {
    /// connect dials the first reachable bootstrap broker and fetches the cluster brokers (sarama.NewClient).
    pub fn connect(addrs: &[String], cfg: &SaramaConfig) -> Result<KafkaWireClient> {
        let c = KafkaWireClient { cfg: cfg.clone(), addrs: addrs.to_vec(), st: Mutex::new(State::default()) };
        {
            let mut st = c.st.lock().unwrap();
            c.refresh(&mut st, &[])?;
        }
        Ok(c)
    }

    /// Brokers returns the current set of active brokers as retrieved from cluster metadata.
    pub fn Brokers(&self) -> Vec<String> {
        self.st.lock().unwrap().brokers.iter().map(|b| b.1.clone()).collect()
    }

    pub fn Close(&self) {
        let mut st = self.st.lock().unwrap();
        st.boot = None;
        st.leaders.clear();
    }

    fn bootConn<'a>(&self, st: &'a mut State) -> Result<&'a mut Conn> {
        if st.boot.is_none() {
            let mut last: Option<Error> = None;
            let mut cands: Vec<String> = self.addrs.clone();
            cands.extend(st.brokers.iter().map(|b| b.1.clone()));
            for a in cands.iter() {
                match dial(a, &self.cfg) {
                    Ok(c) => {
                        st.boot = Some(c);
                        break;
                    }
                    Err(e) => last = Some(e),
                }
            }
            if st.boot.is_none() {
                return Err(last.unwrap_or_else(|| anyhow!("kafka: client has run out of available brokers to talk to (Is your cluster reachable?)")));
            }
        }
        Ok(st.boot.as_mut().unwrap())
    }

    fn refresh(&self, st: &mut State, topics: &[&str]) -> Result<()> {
        let mut b = Vec::new();
        put_i32(&mut b, topics.len() as i32);
        for t in topics {
            put_str(&mut b, t);
        }
        let resp = {
            let c = self.bootConn(st)?;
            match c.request(API_METADATA, 1, &b, true) {
                Ok(r) => r,
                Err(e) => {
                    st.boot = None;
                    return Err(e);
                }
            }
        };
        let mut r = Rd { b: &resp, p: 0 };
        let nb = r.i32()?;
        let mut brokers = Vec::new();
        for _ in 0..nb {
            let id = r.i32()?;
            let host = r.str()?;
            let port = r.i32()?;
            let _rack = r.str()?;
            brokers.push((id, format!("{}:{}", host, port)));
        }
        let _controller = r.i32()?;
        let nt = r.i32()?;
        let mut first_err: Option<i16> = None;
        for _ in 0..nt {
            let terr = r.i16()?;
            let name = r.str()?;
            let _internal = r.i8()?;
            let np = r.i32()?;
            let mut parts = Vec::new();
            for _ in 0..np {
                let perr = r.i16()?;
                let idx = r.i32()?;
                let leader = r.i32()?;
                let nr = r.i32()?;
                for _ in 0..nr {
                    r.i32()?;
                }
                let ni = r.i32()?;
                for _ in 0..ni {
                    r.i32()?;
                }
                if perr == 0 || perr == 9 {
                    parts.push((idx, leader));
                } else if first_err.is_none() {
                    first_err = Some(perr);
                }
            }
            if terr != 0 {
                if first_err.is_none() {
                    first_err = Some(terr);
                }
                continue;
            }
            parts.sort();
            st.topics.insert(name, parts);
        }
        st.brokers = brokers;
        if let Some(e) = first_err {
            return Err(kafkaErr(e));
        }
        Ok(())
    }

    fn partitionFor(&self, topic: &str, key: &[u8]) -> Option<(i32, i32)> {
        let st = self.st.lock().unwrap();
        let parts = st.topics.get(topic)?;
        if parts.is_empty() {
            return None;
        }
        // sarama.NewHashPartitioner: FNV-1a 32 of the key, int32(h) % n, negated when negative.
        let mut h: u32 = 2166136261;
        for b in key {
            h ^= *b as u32;
            h = h.wrapping_mul(16777619);
        }
        let n = parts.len() as i32;
        let mut p = (h as i32) % n;
        if p < 0 {
            p = -p;
        }
        Some(parts[p as usize])
    }

    /// SendMessage produces one message and returns (partition, offset) (sarama.SyncProducer.SendMessage).
    pub fn SendMessage(&self, topic: &str, key: &[u8], value: &[u8]) -> Result<(i32, i64)> {
        let retries = std::cmp::max(self.cfg.Producer.Retry.Max, 0);
        let backoff = if self.cfg.Producer.Retry.Backoff.is_zero() { Duration::from_millis(100) } else { self.cfg.Producer.Retry.Backoff };
        let mut last: Option<Error> = None;
        for attempt in 0..=retries {
            if attempt > 0 {
                std::thread::sleep(backoff);
            }
            match self.sendOnce(topic, key, value) {
                Ok(r) => return Ok(r),
                Err(e) => {
                    let s = e.to_string();
                    let retriable = s.contains("leadership election") || s.contains("not the leader") || s.contains("does not exist") || s3lite_errkit::find::<_, std::io::Error>(&e).is_some();
                    last = Some(e);
                    if !retriable {
                        break;
                    }
                    // metadata is stale: drop the connections to leaders and refresh on the next round
                    let mut st = self.st.lock().unwrap();
                    st.topics.remove(topic);
                    st.leaders.clear();
                }
            }
        }
        Err(last.unwrap())
    }

    fn sendOnce(&self, topic: &str, key: &[u8], value: &[u8]) -> Result<(i32, i64)> {
        if self.partitionFor(topic, key).is_none() {
            let mut st = self.st.lock().unwrap();
            let md = self.refresh(&mut st, &[topic]);
            if !st.topics.contains_key(topic) {
                return Err(md.err().unwrap_or_else(|| kafkaErr(3)));
            }
        }
        let (partition, leader) = self.partitionFor(topic, key).ok_or_else(|| kafkaErr(5))?;
        let mut st = self.st.lock().unwrap();
        if leader < 0 {
            return Err(kafkaErr(5));
        }
        if !st.leaders.contains_key(&leader) {
            let addr = st.brokers.iter().find(|b| b.0 == leader).map(|b| b.1.clone()).ok_or_else(|| kafkaErr(5))?;
            let c = dial(&addr, &self.cfg)?;
            st.leaders.insert(leader, c);
        }
        let now = Timestamp::now().timestamp_millis();
        let codec = self.cfg.Producer.Compression.0;
        let batch = recordBatch(key, value, now, codec)?;
        let mut b = Vec::new();
        put_i16(&mut b, -1); // transactional_id = null
        put_i16(&mut b, self.cfg.Producer.RequiredAcks);
        put_i32(&mut b, std::cmp::max(self.cfg.Producer.Timeout.as_millis() as i32, 1));
        put_i32(&mut b, 1);
        put_str(&mut b, topic);
        put_i32(&mut b, 1);
        put_i32(&mut b, partition);
        put_i32(&mut b, batch.len() as i32);
        b.extend_from_slice(&batch);
        let acks0 = self.cfg.Producer.RequiredAcks == 0;
        let conn = st.leaders.get_mut(&leader).unwrap();
        let resp = match conn.request(API_PRODUCE, 3, &b, !acks0) {
            Ok(r) => r,
            Err(e) => {
                st.leaders.remove(&leader);
                return Err(e);
            }
        };
        if acks0 {
            return Ok((partition, -1));
        }
        let mut r = Rd { b: &resp, p: 0 };
        let nt = r.i32()?;
        for _ in 0..nt {
            let _t = r.str()?;
            let np = r.i32()?;
            for _ in 0..np {
                let _idx = r.i32()?;
                let ec = r.i16()?;
                let off = r.i64()?;
                let _lat = r.i64()?;
                if ec != 0 {
                    return Err(kafkaErr(ec));
                }
                return Ok((partition, off));
            }
        }
        Err(anyhow!("kafka: empty produce response"))
    }
}

fn recordBatch(key: &[u8], value: &[u8], ts: i64, codec: &str) -> Result<Vec<u8>> {
    let mut rec = Vec::new();
    rec.push(0u8); // attributes
    put_varint(&mut rec, 0); // timestamp delta
    put_varint(&mut rec, 0); // offset delta
    put_varint(&mut rec, key.len() as i64);
    rec.extend_from_slice(key);
    put_varint(&mut rec, value.len() as i64);
    rec.extend_from_slice(value);
    put_varint(&mut rec, 0); // headers
    let mut records = Vec::new();
    put_varint(&mut records, rec.len() as i64);
    records.extend_from_slice(&rec);
    let mut attrs: i16 = 0;
    if codec == "gzip" {
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        e.write_all(&records)?;
        records = e.finish()?;
        attrs = 1;
    }
    let mut body = Vec::new();
    put_i16(&mut body, attrs);
    put_i32(&mut body, 0); // last offset delta
    put_i64(&mut body, ts);
    put_i64(&mut body, ts);
    put_i64(&mut body, -1); // producer id
    put_i16(&mut body, -1); // producer epoch
    put_i32(&mut body, -1); // base sequence
    put_i32(&mut body, 1); // records
    body.extend_from_slice(&records);
    let crc = crc32c::crc32c(&body);
    let mut out = Vec::new();
    put_i64(&mut out, 0); // base offset
    put_i32(&mut out, (4 + 1 + 4 + body.len()) as i32);
    put_i32(&mut out, -1); // partition leader epoch
    out.push(2u8); // magic
    out.extend_from_slice(&crc.to_be_bytes());
    out.extend_from_slice(&body);
    Ok(out)
}
