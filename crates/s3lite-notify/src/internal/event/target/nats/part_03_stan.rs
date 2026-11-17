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

const stanDefaultDiscoverPrefix: &str = "_STAN.discover";
const stanProtocolOne: i32 = 1;
const stanDefaultPingInterval: i32 = 5;
const stanDefaultPingMaxOut: i32 = 3;
const stanDefaultAckWait: Duration = Duration::from_secs(30);
const stanDefaultConnectWait: Duration = Duration::from_secs(2);

// ---- protobuf wire helpers ----

fn pbVarint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push((v as u8) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn pbBytes(out: &mut Vec<u8>, field: u32, v: &[u8]) {
    if v.is_empty() {
        return; // proto3 default value is not encoded
    }
    pbVarint(out, ((field as u64) << 3) | 2);
    pbVarint(out, v.len() as u64);
    out.extend_from_slice(v);
}

fn pbInt(out: &mut Vec<u8>, field: u32, v: i32) {
    if v == 0 {
        return;
    }
    pbVarint(out, (field as u64) << 3);
    pbVarint(out, v as i64 as u64);
}

fn pbReadVarint(b: &mut &[u8]) -> Result<u64> {
    let (mut v, mut shift) = (0u64, 0u32);
    loop {
        let (c, rest) = b.split_first().ok_or_else(|| anyhow!("stan: truncated protobuf message"))?;
        *b = rest;
        v |= ((c & 0x7f) as u64) << shift;
        if c & 0x80 == 0 {
            return Ok(v);
        }
        shift += 7;
        if shift > 63 {
            return Err(anyhow!("stan: protobuf varint overflow"));
        }
    }
}

// pbTake - splits the next n bytes off the message.
fn pbTake<'a>(b: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
    if b.len() < n {
        return Err(anyhow!("stan: truncated protobuf field"));
    }
    let (head, rest) = b.split_at(n);
    *b = rest;
    Ok(head)
}

// pbParse - decodes a message into (field number, varint value, bytes value) triples.
fn pbParse(mut b: &[u8]) -> Result<Vec<(u32, u64, Vec<u8>)>> {
    let mut out = Vec::new();
    while !b.is_empty() {
        let key = pbReadVarint(&mut b)?;
        let (field, wire) = ((key >> 3) as u32, key & 7);
        match wire {
            0 => out.push((field, pbReadVarint(&mut b)?, Vec::new())),
            2 => {
                let n = pbReadVarint(&mut b)? as usize;
                out.push((field, 0, pbTake(&mut b, n)?.to_vec()));
            }
            1 => {
                pbTake(&mut b, 8)?;
            }
            5 => {
                pbTake(&mut b, 4)?;
            }
            w => return Err(anyhow!("stan: unsupported protobuf wire type {w}")),
        }
    }
    Ok(out)
}

fn pbString(fields: &[(u32, u64, Vec<u8>)], n: u32) -> String {
    fields.iter().find(|f| f.0 == n).map(|f| String::from_utf8_lossy(&f.2).into_owned()).unwrap_or_default()
}

fn pbI32(fields: &[(u32, u64, Vec<u8>)], n: u32) -> i32 {
    fields.iter().find(|f| f.0 == n).map(|f| f.1 as i32).unwrap_or(0)
}

// ---- messages ----

pub(super) fn encodeConnectRequest(clientID: &str, hbInbox: &str, connID: &[u8], pingInterval: i32, pingMaxOut: i32) -> Vec<u8> {
    let mut b = Vec::new();
    pbBytes(&mut b, 1, clientID.as_bytes());
    pbBytes(&mut b, 2, hbInbox.as_bytes());
    pbInt(&mut b, 3, stanProtocolOne);
    pbBytes(&mut b, 4, connID);
    pbInt(&mut b, 5, pingInterval);
    pbInt(&mut b, 6, pingMaxOut);
    b
}

pub(super) fn encodePubMsg(clientID: &str, guid: &str, subject: &str, data: &[u8], connID: &[u8]) -> Vec<u8> {
    let mut b = Vec::new();
    pbBytes(&mut b, 1, clientID.as_bytes());
    pbBytes(&mut b, 2, guid.as_bytes());
    pbBytes(&mut b, 3, subject.as_bytes());
    pbBytes(&mut b, 5, data);
    pbBytes(&mut b, 6, connID);
    b
}

// StanConn - stan.Conn.
pub struct StanConn {
    nc: NatsConn,
    clientID: String,
    connID: Vec<u8>,
    pubPrefix: String,
    closeRequests: String,
    pingRequests: String,
    ackWait: Duration,
    tasks: std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>,
    inflight: Arc<tokio::sync::Semaphore>,
    closed: std::sync::atomic::AtomicBool,
}

impl StanConn {
    // connect - stan.Connect over an established NATS connection.
    pub fn connect(nc: NatsConn, clusterID: &str, clientID: &str, maxPubAcksInflight: i32) -> Result<StanConn> {
        natsBlock(Self::connectAsync(nc, clusterID, clientID, maxPubAcksInflight))
    }

    async fn connectAsync(nc: NatsConn, clusterID: &str, clientID: &str, maxPubAcksInflight: i32) -> Result<StanConn> {
        let connID = uuid::Uuid::new_v4().to_string().into_bytes();
        let hbInbox = nc.new_inbox();
        let hbTask = spawnHeartbeatResponder(&nc, &hbInbox).await?;
        let f = match stanHandshake(&nc, clusterID, clientID, &hbInbox, &connID).await {
            Ok(f) => f,
            Err(e) => {
                hbTask.abort();
                return Err(e);
            }
        };
        let pingRequests = pbString(&f, 7);
        let mut tasks = vec![hbTask];
        // protocol >= 1: the client pings the server; otherwise heartbeats suffice.
        if !pingRequests.is_empty() {
            tasks.push(spawnPinger(nc.clone(), pingRequests.clone(), connID.clone(), stanPingInterval(&f)));
        }
        let permits = if maxPubAcksInflight > 0 { maxPubAcksInflight as usize } else { 16384 };
        Ok(StanConn {
            nc,
            clientID: clientID.to_string(),
            connID,
            pubPrefix: pbString(&f, 1),
            closeRequests: pbString(&f, 4),
            pingRequests,
            ackWait: stanDefaultAckWait,
            tasks: std::sync::Mutex::new(tasks),
            inflight: Arc::new(tokio::sync::Semaphore::new(permits)),
            closed: std::sync::atomic::AtomicBool::new(false),
        })
    }

    fn pubMsg(&self, subject: &str, data: &[u8]) -> (String, String, bytes::Bytes) {
        let guid = uuid::Uuid::new_v4().simple().to_string();
        let msg = encodePubMsg(&self.clientID, &guid, subject, data, &self.connID);
        (guid, format!("{}.{}", self.pubPrefix, subject), msg.into())
    }

    fn checkAck(guid: &str, payload: &[u8]) -> Result<()> {
        let f = pbParse(payload)?;
        let e = pbString(&f, 2);
        if !e.is_empty() {
            return Err(anyhow!("stan: {e}"));
        }
        let g = pbString(&f, 1);
        if g != guid {
            return Err(anyhow!("stan: unexpected publish ack guid {g:?}"));
        }
        Ok(())
    }

    pub fn NatsConn(&self) -> Option<&NatsConn> {
        if self.closed.load(std::sync::atomic::Ordering::SeqCst) {
            None
        } else {
            Some(&self.nc)
        }
    }

    // PublishAsync - publishes without waiting for the ack; the ack is checked in the background. Returns the GUID.
    pub fn PublishAsync(&self, subject: &str, data: &[u8]) -> Result<String> {
        let (guid, subj, msg) = self.pubMsg(subject, data);
        let nc = self.nc.clone();
        let sem = self.inflight.clone();
        let ackWait = self.ackWait;
        let g = guid.clone();
        // MaxPubAcksInflight: block the publisher while too many acks are outstanding.
        let permit = natsBlock(sem.acquire_owned()).map_err(|e| anyhow!("stan: {e}"))?;
        tokio::spawn(async move {
            let _permit = permit;
            checkAsyncPublishAck(nc, subj, msg, ackWait, g).await;
        });
        Ok(guid)
    }

    // Publish - publishes and waits for the server ack.
    pub fn Publish(&self, subject: &str, data: &[u8]) -> Result<()> {
        let (guid, subj, msg) = self.pubMsg(subject, data);
        let ackWait = self.ackWait;
        let nc = self.nc.clone();
        let resp = natsBlock(async move { tokio::time::timeout(ackWait, nc.request(subj, msg)).await });
        match resp {
            Ok(Ok(m)) => Self::checkAck(&guid, &m.payload),
            Ok(Err(e)) => Err(anyhow!("stan: publish failed: {e}")),
            Err(_) => Err(anyhow!("stan: publish ack timeout")),
        }
    }

    // Close - sends the CloseRequest and stops the background tasks.
    pub fn Close(&self) -> Result<()> {
        if self.closed.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return Ok(());
        }
        for t in self.tasks.lock().unwrap().drain(..) {
            t.abort();
        }
        let mut req = Vec::new();
        pbBytes(&mut req, 1, self.clientID.as_bytes());
        let (nc, subj) = (self.nc.clone(), self.closeRequests.clone());
        if subj.is_empty() {
            return Ok(());
        }
        let resp = natsBlock(async move { tokio::time::timeout(stanDefaultConnectWait, nc.request(subj, req.into())).await });
        match resp {
            Ok(Ok(m)) => {
                let e = pbString(&pbParse(&m.payload)?, 1);
                if e.is_empty() {
                    Ok(())
                } else {
                    Err(anyhow!("stan: {e}"))
                }
            }
            Ok(Err(e)) => Err(anyhow!("stan: close failed: {e}")),
            Err(_) => Err(anyhow!("stan: close timeout")),
        }
    }
}

// The ping interval in seconds the server asked for in its ConnectResponse.
fn stanPingInterval(f: &[(u32, u64, Vec<u8>)]) -> i32 {
    match pbI32(f, 8) {
        n if n > 0 => n,
        _ => stanDefaultPingInterval,
    }
}

// Answers the heartbeats the server sends to the client's heartbeat inbox.
async fn spawnHeartbeatResponder(nc: &NatsConn, hbInbox: &str) -> Result<tokio::task::JoinHandle<()>> {
    let mut hb = nc.subscribe(hbInbox.to_string()).await.map_err(|e| anyhow!("stan: {e}"))?;
    let hbClient = nc.clone();
    Ok(tokio::spawn(async move {
        while let Some(m) = hb.next().await {
            if let Some(reply) = m.reply {
                let _ = hbClient.publish(reply, bytes::Bytes::new()).await;
            }
        }
    }))
}

// The connect request/response exchange; returns the decoded ConnectResponse.
async fn stanHandshake(nc: &NatsConn, clusterID: &str, clientID: &str, hbInbox: &str, connID: &[u8]) -> Result<Vec<(u32, u64, Vec<u8>)>> {
    let req = encodeConnectRequest(clientID, hbInbox, connID, stanDefaultPingInterval, stanDefaultPingMaxOut);
    let subject = format!("{stanDefaultDiscoverPrefix}.{clusterID}");
    let resp = match tokio::time::timeout(stanDefaultConnectWait, nc.request(subject, req.into())).await {
        Ok(Ok(m)) => m,
        Ok(Err(e)) => return Err(anyhow!("stan: connect request failed: {e} (nats: no responders / bad cluster id?)")),
        Err(_) => return Err(anyhow!("stan: connect request timeout (cluster id {clusterID:?})")),
    };
    let f = pbParse(&resp.payload)?;
    let errStr = pbString(&f, 5);
    if !errStr.is_empty() {
        return Err(anyhow!("stan: {errStr}"));
    }
    Ok(f)
}

// Pings the server every `interval` seconds; a missed ping response is retried on the next tick, the server
// closes dead clients itself.
fn spawnPinger(c: NatsConn, subj: String, id: Vec<u8>, interval: i32) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut ping = Vec::new();
        pbBytes(&mut ping, 1, &id);
        loop {
            tokio::time::sleep(Duration::from_secs(interval as u64)).await;
            let _ = tokio::time::timeout(Duration::from_secs(interval as u64), c.request(subj.clone(), ping.clone().into())).await;
        }
    })
}

// Waits for the ack of an async publish and reports a failure.
async fn checkAsyncPublishAck(nc: NatsConn, subj: String, msg: bytes::Bytes, ackWait: Duration, guid: String) {
    match tokio::time::timeout(ackWait, nc.request(subj, msg)).await {
        Ok(Ok(m)) => {
            if let Err(e) = StanConn::checkAck(&guid, &m.payload) {
                eprintln!("stan: async publish {guid} failed: {e}");
            }
        }
        Ok(Err(e)) => eprintln!("stan: async publish {guid} failed: {e}"),
        Err(_) => eprintln!("stan: async publish {guid} timed out"),
    }
}

#[cfg(test)]
mod stan_tests {
    use super::*;

    #[test]
    fn connectRequestRoundTrip() {
        let b = encodeConnectRequest("cid", "_INBOX.x", b"conn-1", 5, 3);
        let f = pbParse(&b).unwrap();
        assert_eq!(pbString(&f, 1), "cid");
        assert_eq!(pbString(&f, 2), "_INBOX.x");
        assert_eq!(pbI32(&f, 3), 1);
        assert_eq!(pbString(&f, 4), "conn-1");
        assert_eq!(pbI32(&f, 5), 5);
        assert_eq!(pbI32(&f, 6), 3);
    }

    #[test]
    fn pubMsgRoundTrip() {
        let p = encodePubMsg("cid", "g1", "subj", &[1, 2, 3], b"c");
        let f = pbParse(&p).unwrap();
        assert_eq!(pbString(&f, 2), "g1");
        assert_eq!(pbString(&f, 3), "subj");
        assert_eq!(f.iter().find(|x| x.0 == 5).unwrap().2, vec![1, 2, 3]);
        assert!(pbParse(&[0x0a, 0x05, 1]).is_err());
    }

    #[test]
    fn publishAcks() {
        // PubAck{guid:"g1"} ok, PubAck{error} fails
        let mut ack = Vec::new();
        pbBytes(&mut ack, 1, b"g1");
        assert!(StanConn::checkAck("g1", &ack).is_ok());
        assert!(StanConn::checkAck("g2", &ack).is_err());
        let mut nack = Vec::new();
        pbBytes(&mut nack, 2, b"bad subject");
        assert!(StanConn::checkAck("g1", &nack).unwrap_err().to_string().contains("bad subject"));
    }
}
