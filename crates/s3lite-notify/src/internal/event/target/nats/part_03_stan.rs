// NATS Streaming (stan.go) client: the deprecated STAN protocol is plain protobuf messages exchanged over a core
// NATS connection (request/reply), re-implemented here with a minimal hand-written protobuf codec.
//   connect : request "_STAN.discover.<cluster>" <- ConnectRequest, -> ConnectResponse
//   publish : request "<pubPrefix>.<subject>"    <- PubMsg,          -> PubAck
//   ping    : request "<pingRequests>"           <- Ping{connID},    -> PingResponse
//   close   : request "<closeRequests>"          <- CloseRequest,    -> CloseResponse
// The server also sends heartbeats to the client's heartbeat inbox, which must be answered.
use super::*;
use anyhow::{anyhow, Result};
use futures::StreamExt;
use std::sync::Arc;
use std::time::Duration;

const STAN_DEFAULT_DISCOVER_PREFIX: &str = "_STAN.discover";
const STAN_PROTOCOL_ONE: i32 = 1;
const STAN_DEFAULT_PING_INTERVAL: i32 = 5;
const STAN_DEFAULT_PING_MAX_OUT: i32 = 3;
const STAN_DEFAULT_ACK_WAIT: Duration = Duration::from_secs(30);
const STAN_DEFAULT_CONNECT_WAIT: Duration = Duration::from_secs(2);

// ---- protobuf wire helpers ----

fn pb_varint(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push((value as u8) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

fn pb_bytes(out: &mut Vec<u8>, field: u32, bytes: &[u8]) {
    if bytes.is_empty() {
        return; // proto3 default value is not encoded
    }
    pb_varint(out, ((field as u64) << 3) | 2);
    pb_varint(out, bytes.len() as u64);
    out.extend_from_slice(bytes);
}

fn pb_int(out: &mut Vec<u8>, field: u32, value: i32) {
    if value == 0 {
        return;
    }
    pb_varint(out, (field as u64) << 3);
    pb_varint(out, value as i64 as u64);
}

fn pb_read_varint(bytes: &mut &[u8]) -> Result<u64> {
    let (mut value, mut shift) = (0u64, 0u32);
    loop {
        let (byte, rest) = bytes.split_first().ok_or_else(|| anyhow!("stan: truncated protobuf message"))?;
        *bytes = rest;
        value |= ((byte & 0x7f) as u64) << shift;
        if byte & 0x80 == 0 {
            return Ok(value);
        }
        shift += 7;
        if shift > 63 {
            return Err(anyhow!("stan: protobuf varint overflow"));
        }
    }
}

// pbTake - splits the next n bytes off the message.
fn pb_take<'a>(bytes: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
    if bytes.len() < n {
        return Err(anyhow!("stan: truncated protobuf field"));
    }
    let (head, rest) = bytes.split_at(n);
    *bytes = rest;
    Ok(head)
}

// pbParse - decodes a message into (field number, varint value, bytes value) triples.
fn pb_parse(mut bytes: &[u8]) -> Result<Vec<(u32, u64, Vec<u8>)>> {
    let mut out = Vec::new();
    while !bytes.is_empty() {
        let key = pb_read_varint(&mut bytes)?;
        let (field, wire) = ((key >> 3) as u32, key & 7);
        match wire {
            0 => out.push((field, pb_read_varint(&mut bytes)?, Vec::new())),
            2 => {
                let n = pb_read_varint(&mut bytes)? as usize;
                out.push((field, 0, pb_take(&mut bytes, n)?.to_vec()));
            }
            1 => {
                pb_take(&mut bytes, 8)?;
            }
            5 => {
                pb_take(&mut bytes, 4)?;
            }
            w => return Err(anyhow!("stan: unsupported protobuf wire type {w}")),
        }
    }
    Ok(out)
}

fn pb_string(fields: &[(u32, u64, Vec<u8>)], n: u32) -> String {
    fields.iter().find(|f| f.0 == n).map(|f| String::from_utf8_lossy(&f.2).into_owned()).unwrap_or_default()
}

fn pb_i32(fields: &[(u32, u64, Vec<u8>)], n: u32) -> i32 {
    fields.iter().find(|f| f.0 == n).map(|f| f.1 as i32).unwrap_or(0)
}

// ---- messages ----

pub(super) fn encode_connect_request(client_id: &str, hb_inbox: &str, conn_id: &[u8], ping_interval: i32, ping_max_out: i32) -> Vec<u8> {
    let mut buffer = Vec::new();
    pb_bytes(&mut buffer, 1, client_id.as_bytes());
    pb_bytes(&mut buffer, 2, hb_inbox.as_bytes());
    pb_int(&mut buffer, 3, STAN_PROTOCOL_ONE);
    pb_bytes(&mut buffer, 4, conn_id);
    pb_int(&mut buffer, 5, ping_interval);
    pb_int(&mut buffer, 6, ping_max_out);
    buffer
}

pub(super) fn encode_pub_msg(client_id: &str, guid: &str, subject: &str, data: &[u8], conn_id: &[u8]) -> Vec<u8> {
    let mut buffer = Vec::new();
    pb_bytes(&mut buffer, 1, client_id.as_bytes());
    pb_bytes(&mut buffer, 2, guid.as_bytes());
    pb_bytes(&mut buffer, 3, subject.as_bytes());
    pb_bytes(&mut buffer, 5, data);
    pb_bytes(&mut buffer, 6, conn_id);
    buffer
}

// StanConn - stan.Conn.
pub struct StanConn {
    nc: NatsConn,
    client_id: String,
    conn_id: Vec<u8>,
    pub_prefix: String,
    close_requests: String,
    ack_wait: Duration,
    tasks: std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>,
    inflight: Arc<tokio::sync::Semaphore>,
    closed: std::sync::atomic::AtomicBool,
}

impl StanConn {
    // connect - stan.Connect over an established NATS connection.
    pub fn connect(nc: NatsConn, cluster_id: &str, client_id: &str, max_pub_acks_inflight: i32) -> Result<StanConn> {
        nats_block(Self::connect_async(nc, cluster_id, client_id, max_pub_acks_inflight))
    }

    async fn connect_async(nc: NatsConn, cluster_id: &str, client_id: &str, max_pub_acks_inflight: i32) -> Result<StanConn> {
        let conn_id = uuid::Uuid::new_v4().to_string().into_bytes();
        let hb_inbox = nc.new_inbox();
        let hb_task = spawn_heartbeat_responder(&nc, &hb_inbox).await?;
        let f = match stan_handshake(&nc, cluster_id, client_id, &hb_inbox, &conn_id).await {
            Ok(f) => f,
            Err(error) => {
                hb_task.abort();
                return Err(error);
            }
        };
        let ping_requests = pb_string(&f, 7);
        let mut tasks = vec![hb_task];
        // protocol >= 1: the client pings the server; otherwise heartbeats suffice.
        if !ping_requests.is_empty() {
            tasks.push(spawn_pinger(nc.clone(), ping_requests, conn_id.clone(), stan_ping_interval(&f)));
        }
        let permits = if max_pub_acks_inflight > 0 { max_pub_acks_inflight as usize } else { 16384 };
        Ok(StanConn {
            nc,
            client_id: client_id.to_string(),
            conn_id,
            pub_prefix: pb_string(&f, 1),
            close_requests: pb_string(&f, 4),
            ack_wait: STAN_DEFAULT_ACK_WAIT,
            tasks: std::sync::Mutex::new(tasks),
            inflight: Arc::new(tokio::sync::Semaphore::new(permits)),
            closed: std::sync::atomic::AtomicBool::new(false),
        })
    }

    fn pub_msg(&self, subject: &str, data: &[u8]) -> (String, String, bytes::Bytes) {
        let guid = uuid::Uuid::new_v4().simple().to_string();
        let message = encode_pub_msg(&self.client_id, &guid, subject, data, &self.conn_id);
        (guid, format!("{}.{}", self.pub_prefix, subject), message.into())
    }

    fn check_ack(guid: &str, payload: &[u8]) -> Result<()> {
        let f = pb_parse(payload)?;
        let error_message = pb_string(&f, 2);
        if !error_message.is_empty() {
            return Err(anyhow!("stan: {error_message}"));
        }
        let acknowledged_guid = pb_string(&f, 1);
        if acknowledged_guid != guid {
            return Err(anyhow!("stan: unexpected publish ack guid {acknowledged_guid:?}"));
        }
        Ok(())
    }

    pub fn nats_conn(&self) -> Option<&NatsConn> {
        if self.closed.load(std::sync::atomic::Ordering::SeqCst) {
            None
        } else {
            Some(&self.nc)
        }
    }

    // PublishAsync - publishes without waiting for the ack; the ack is checked in the background. Returns the GUID.
    pub fn publish_async(&self, subject: &str, data: &[u8]) -> Result<String> {
        let (guid, subj, message) = self.pub_msg(subject, data);
        let nc = self.nc.clone();
        let sem = self.inflight.clone();
        let ack_wait = self.ack_wait;
        let task_guid = guid.clone();
        // MaxPubAcksInflight: block the publisher while too many acks are outstanding.
        let permit = nats_block(sem.acquire_owned()).map_err(|error| anyhow!("stan: {error}"))?;
        tokio::spawn(async move {
            let _permit = permit;
            check_async_publish_ack(nc, subj, message, ack_wait, task_guid).await;
        });
        Ok(guid)
    }

    // Publish - publishes and waits for the server ack.
    pub fn publish(&self, subject: &str, data: &[u8]) -> Result<()> {
        let (guid, subj, message) = self.pub_msg(subject, data);
        let ack_wait = self.ack_wait;
        let nc = self.nc.clone();
        let response = nats_block(async move { tokio::time::timeout(ack_wait, nc.request(subj, message)).await });
        match response {
            Ok(Ok(message)) => Self::check_ack(&guid, &message.payload),
            Ok(Err(error)) => Err(anyhow!("stan: publish failed: {error}")),
            Err(_) => Err(anyhow!("stan: publish ack timeout")),
        }
    }

    // Close - sends the CloseRequest and stops the background tasks.
    pub fn close(&self) -> Result<()> {
        if self.closed.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return Ok(());
        }
        for task in self.tasks.lock().unwrap().drain(..) {
            task.abort();
        }
        let mut req = Vec::new();
        pb_bytes(&mut req, 1, self.client_id.as_bytes());
        let (nc, subj) = (self.nc.clone(), self.close_requests.clone());
        if subj.is_empty() {
            return Ok(());
        }
        let response = nats_block(async move { tokio::time::timeout(STAN_DEFAULT_CONNECT_WAIT, nc.request(subj, req.into())).await });
        match response {
            Ok(Ok(message)) => {
                let error_message = pb_string(&pb_parse(&message.payload)?, 1);
                if error_message.is_empty() {
                    Ok(())
                } else {
                    Err(anyhow!("stan: {error_message}"))
                }
            }
            Ok(Err(error)) => Err(anyhow!("stan: close failed: {error}")),
            Err(_) => Err(anyhow!("stan: close timeout")),
        }
    }
}

// The ping interval in seconds the server asked for in its ConnectResponse.
fn stan_ping_interval(f: &[(u32, u64, Vec<u8>)]) -> i32 {
    match pb_i32(f, 8) {
        n if n > 0 => n,
        _ => STAN_DEFAULT_PING_INTERVAL,
    }
}

// Answers the heartbeats the server sends to the client's heartbeat inbox.
async fn spawn_heartbeat_responder(nc: &NatsConn, hb_inbox: &str) -> Result<tokio::task::JoinHandle<()>> {
    let mut hb = nc.subscribe(hb_inbox.to_string()).await.map_err(|error| anyhow!("stan: {error}"))?;
    let hb_client = nc.clone();
    Ok(tokio::spawn(async move {
        while let Some(message) = hb.next().await {
            if let Some(reply) = message.reply {
                let _ = hb_client.publish(reply, bytes::Bytes::new()).await;
            }
        }
    }))
}

// The connect request/response exchange; returns the decoded ConnectResponse.
async fn stan_handshake(nc: &NatsConn, cluster_id: &str, client_id: &str, hb_inbox: &str, conn_id: &[u8]) -> Result<Vec<(u32, u64, Vec<u8>)>> {
    let req = encode_connect_request(client_id, hb_inbox, conn_id, STAN_DEFAULT_PING_INTERVAL, STAN_DEFAULT_PING_MAX_OUT);
    let subject = format!("{STAN_DEFAULT_DISCOVER_PREFIX}.{cluster_id}");
    let response = match tokio::time::timeout(STAN_DEFAULT_CONNECT_WAIT, nc.request(subject, req.into())).await {
        Ok(Ok(message)) => message,
        Ok(Err(error)) => return Err(anyhow!("stan: connect request failed: {error} (nats: no responders / bad cluster id?)")),
        Err(_) => return Err(anyhow!("stan: connect request timeout (cluster id {cluster_id:?})")),
    };
    let f = pb_parse(&response.payload)?;
    let err_str = pb_string(&f, 5);
    if !err_str.is_empty() {
        return Err(anyhow!("stan: {err_str}"));
    }
    Ok(f)
}

// Pings the server every `interval` seconds; a missed ping response is retried on the next tick, the server
// closes dead clients itself.
fn spawn_pinger(connection: NatsConn, subj: String, id: Vec<u8>, interval: i32) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut ping = Vec::new();
        pb_bytes(&mut ping, 1, &id);
        loop {
            tokio::time::sleep(Duration::from_secs(interval as u64)).await;
            let _ = tokio::time::timeout(Duration::from_secs(interval as u64), connection.request(subj.clone(), ping.clone().into())).await;
        }
    })
}

// Waits for the ack of an async publish and reports a failure.
async fn check_async_publish_ack(nc: NatsConn, subj: String, message: bytes::Bytes, ack_wait: Duration, guid: String) {
    match tokio::time::timeout(ack_wait, nc.request(subj, message)).await {
        Ok(Ok(message)) => {
            if let Err(error) = StanConn::check_ack(&guid, &message.payload) {
                eprintln!("stan: async publish {guid} failed: {error}");
            }
        }
        Ok(Err(error)) => eprintln!("stan: async publish {guid} failed: {error}"),
        Err(_) => eprintln!("stan: async publish {guid} timed out"),
    }
}

#[cfg(test)]
mod stan_tests {
    use super::*;

    #[test]
    fn connect_request_round_trip() {
        let request = encode_connect_request("cid", "_INBOX.x", b"conn-1", 5, 3);
        let f = pb_parse(&request).unwrap();
        assert_eq!(pb_string(&f, 1), "cid");
        assert_eq!(pb_string(&f, 2), "_INBOX.x");
        assert_eq!(pb_i32(&f, 3), 1);
        assert_eq!(pb_string(&f, 4), "conn-1");
        assert_eq!(pb_i32(&f, 5), 5);
        assert_eq!(pb_i32(&f, 6), 3);
    }

    #[test]
    fn pub_msg_round_trip() {
        let message = encode_pub_msg("cid", "g1", "subj", &[1, 2, 3], b"c");
        let f = pb_parse(&message).unwrap();
        assert_eq!(pb_string(&f, 2), "g1");
        assert_eq!(pb_string(&f, 3), "subj");
        assert_eq!(f.iter().find(|x| x.0 == 5).unwrap().2, vec![1, 2, 3]);
        assert!(pb_parse(&[0x0a, 0x05, 1]).is_err());
    }

    #[test]
    fn publish_acks() {
        // PubAck{guid:"g1"} ok, PubAck{error} fails
        let mut ack = Vec::new();
        pb_bytes(&mut ack, 1, b"g1");
        assert!(StanConn::check_ack("g1", &ack).is_ok());
        assert!(StanConn::check_ack("g2", &ack).is_err());
        let mut nack = Vec::new();
        pb_bytes(&mut nack, 2, b"bad subject");
        assert!(StanConn::check_ack("g1", &nack).unwrap_err().to_string().contains("bad subject"));
    }
}
