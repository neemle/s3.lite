//! PORT OF go-src/internal/config/dns/etcd_dns.go (291 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;
use crate::client::{EtcdClient, EtcdConfig};

pub const etcdPathSeparator: &str = "/";

// stands in for context.WithTimeout(context.Background(), defaultContextTimeout) + cancel()
async fn withDefaultTimeout<T>(fut: impl std::future::Future<Output = Result<T>>) -> Result<T> {
    match tokio::time::timeout(defaultContextTimeout, fut).await {
        Ok(r) => r,
        Err(_) => Err(anyhow!("context deadline exceeded")),
    }
}

// create a new coredns service record for the bucket.
pub fn newCoreDNSMsg(ip: &str, port: &str, ttl: u32, t: Timestamp) -> Result<Vec<u8>> {
    Ok(serde_json::to_vec(&SrvRecord {
        Host: ip.to_string(),
        Port: Some(port.parse::<serde_json::Number>()?),
        TTL: ttl,
        CreationDate: t,
        ..Default::default()
    })?)
}

// CoreDNS - represents dns config for coredns server.
pub struct CoreDNS {
    pub domainNames: Vec<String>,
    pub domainIPs: HashSet<String>, // set.StringSet
    pub domainPort: String,
    pub prefixPath: String,
    pub etcdClient: Option<EtcdClient>,
}

impl CoreDNS {
    // Retrieves list of entries under the key passed.
    // Note that this method fetches entries upto only two levels deep.
    pub async fn list(&self, key: &str, domain: bool) -> Result<Vec<SrvRecord>> {
        let mut key = key.to_string();
        let etcdClient = self.etcdClient.as_ref().ok_or_else(|| anyhow!("etcd client is nil"))?;
        let mut kvs = withDefaultTimeout(etcdClient.get_prefix(&key, false)).await?;

        if kvs.is_empty() {
            key = key.strip_suffix(etcdPathSeparator).unwrap_or(&key).to_string();
            kvs = withDefaultTimeout(etcdClient.get(&key))
                .await?
                .map(|value| vec![crate::client::KeyValue { key: key.clone(), value }])
                .unwrap_or_default();
            // only if we are looking at `domain` as true
            // we should return error here.
            if domain && kvs.is_empty() {
                return Err(anyhow::Error::new(DnsError::DomainMissing));
            }
        }

        let mut srvRecords: Vec<SrvRecord> = Vec::new();
        for n in &kvs {
            let mut srvRecord: SrvRecord = serde_json::from_slice(&n.value)?;
            srvRecord.Key = n.key.strip_prefix(key.as_str()).unwrap_or(&n.key).to_string();
            srvRecord.Key = srvRecord.Key.strip_suffix(srvRecord.Host.as_str()).unwrap_or(&srvRecord.Key).to_string();

            // Skip non-bucket entry like for a key
            // /skydns/net/s3litecloud/10.0.0.1 that may exist as
            // dns entry for the server (rather than the bucket
            // itself).
            if srvRecord.Key == "" {
                continue;
            }

            srvRecord.Key = msgUnPath(&srvRecord.Key);
            srvRecords.push(srvRecord);
        }
        srvRecords.sort_by(|a, b| a.Key.cmp(&b.Key));
        Ok(srvRecords)
    }
}

#[async_trait::async_trait]
impl Store for CoreDNS {
    // Close closes the internal etcd client and cannot be used further
    async fn Close(&self) -> Result<()> {
        // the connection closes with the last clone of the client
        Ok(())
    }

    // List - Retrieves list of DNS entries for the domain.
    async fn List(&self) -> Result<HashMap<String, Vec<SrvRecord>>> {
        let mut srvRecords: HashMap<String, Vec<SrvRecord>> = HashMap::new();
        for domainName in &self.domainNames {
            let key = msgPath(&format!("{}.", domainName), &self.prefixPath);
            let records = self.list(&(key + etcdPathSeparator), true).await?;
            for record in records {
                if record.Key == "" {
                    continue;
                }
                srvRecords.entry(record.Key.clone()).or_default().push(record);
            }
        }
        Ok(srvRecords)
    }

    // Get - Retrieves DNS records for a bucket.
    async fn Get(&self, bucket: &str) -> Result<Vec<SrvRecord>> {
        let mut srvRecords: Vec<SrvRecord> = Vec::new();
        for domainName in &self.domainNames {
            let key = msgPath(&format!("{}.{}.", bucket, domainName), &self.prefixPath);
            let records = self.list(&key, false).await?;
            // Make sure we have record.Key is empty
            // this can only happen when record.Key
            // has bucket entry with exact prefix
            // match any record.Key which do not
            // match the prefixes we skip them.
            for record in records {
                if record.Key != "" {
                    continue;
                }
                srvRecords.push(record);
            }
        }
        if srvRecords.len() == 0 {
            return Err(anyhow::Error::new(DnsError::NoEntriesFound));
        }
        Ok(srvRecords)
    }

    // Put - Adds DNS entries into etcd endpoint in CoreDNS etcd message format.
    async fn Put(&self, bucket: &str) -> Result<()> {
        let _ = self.Delete(bucket).await; // delete any existing entries.

        let etcdClient = self.etcdClient.as_ref().ok_or_else(|| anyhow!("etcd client is nil"))?;
        let t = Timestamp::now();
        for ip in &self.domainIPs {
            let bucketMsg = newCoreDNSMsg(ip, &self.domainPort, defaultTTL, t)?;
            for domainName in &self.domainNames {
                let mut key = msgPath(&format!("{}.{}", bucket, domainName), &self.prefixPath);
                key = key + etcdPathSeparator + ip;
                let res = withDefaultTimeout(etcdClient.put(&key, &bucketMsg, None)).await;
                if let Err(err) = res {
                    let _ = withDefaultTimeout(etcdClient.delete(&key)).await;
                    return Err(err);
                }
            }
        }
        Ok(())
    }

    // Delete - Removes DNS entries added in Put().
    async fn Delete(&self, bucket: &str) -> Result<()> {
        let etcdClient = self.etcdClient.as_ref().ok_or_else(|| anyhow!("etcd client is nil"))?;
        for domainName in &self.domainNames {
            let key = msgPath(&format!("{}.{}.", bucket, domainName), &self.prefixPath);
            withDefaultTimeout(etcdClient.delete_prefix(&(key + etcdPathSeparator))).await?;
        }
        Ok(())
    }

    // DeleteRecord - Removes a specific DNS entry
    async fn DeleteRecord(&self, record: SrvRecord) -> Result<()> {
        let etcdClient = self.etcdClient.as_ref().ok_or_else(|| anyhow!("etcd client is nil"))?;
        for domainName in &self.domainNames {
            let key = msgPath(&format!("{}.{}.", record.Key, domainName), &self.prefixPath);

            withDefaultTimeout(etcdClient.delete(&(key + etcdPathSeparator + &record.Host))).await?;
        }
        Ok(())
    }

    // String stringer name for this implementation of dns.Store
    fn String(&self) -> String {
        "etcdDNS".to_string()
    }
}

// EtcdOption - functional options pattern style
pub type EtcdOption = Box<dyn Fn(&mut CoreDNS) + Send + Sync>;

// DomainNames set a list of domain names used by this CoreDNS
// client setting, note this will fail if set to empty when
// constructor initializes.
pub fn DomainNames(domainNames: Vec<String>) -> EtcdOption {
    Box::new(move |args: &mut CoreDNS| {
        args.domainNames = domainNames.clone();
    })
}

// DomainIPs set a list of custom domain IPs, note this will
// fail if set to empty when constructor initializes.
pub fn DomainIPs(domainIPs: HashSet<String>) -> EtcdOption {
    Box::new(move |args: &mut CoreDNS| {
        args.domainIPs = domainIPs.clone();
    })
}

// DomainPort - is a string version of server port
pub fn DomainPort(domainPort: String) -> EtcdOption {
    Box::new(move |args: &mut CoreDNS| {
        args.domainPort = domainPort.clone();
    })
}

// CoreDNSPath - custom prefix on etcd to populate DNS
// service records, optional and can be empty.
// if empty then c.prefixPath is used i.e "/skydns"
pub fn CoreDNSPath(prefix: impl Into<String>) -> EtcdOption {
    let prefix: String = prefix.into();
    Box::new(move |args: &mut CoreDNS| {
        args.prefixPath = prefix.clone();
    })
}

// NewCoreDNS - initialize a new coreDNS set/unset values.
pub async fn NewCoreDNS(cfg: EtcdConfig, setters: Vec<EtcdOption>) -> Result<Arc<dyn Store>> {
    // the DNS records live below the CoreDNS path, outside of the path prefix of the other keys
    NewCoreDNSWith(EtcdClient::connect(&cfg, "").await?, setters)
}

// NewCoreDNSWith - the same over a client the caller connected.
pub fn NewCoreDNSWith(etcdClient: EtcdClient, setters: Vec<EtcdOption>) -> Result<Arc<dyn Store>> {

    let mut args = CoreDNS {
        domainNames: Vec::new(),
        domainIPs: HashSet::new(),
        domainPort: String::new(),
        prefixPath: String::new(),
        etcdClient: Some(etcdClient),
    };

    for setter in &setters {
        setter(&mut args);
    }

    if args.domainNames.len() == 0 || args.domainIPs.is_empty() {
        return Err(anyhow!("invalid argument"));
    }

    // strip ports off of domainIPs
    // set.StringSet.ApplyFunc
    let domainIPsWithoutPorts: HashSet<String> = args.domainIPs.iter().map(|ip| {
        // net.SplitHostPort(ip)
        let host: String = match crate::pkg::net::SplitHostPort(ip) {
            Ok((host, _port)) => host,
            Err(err) => {
                let mut host = String::new();
                if err.to_string().contains("missing port in address") {
                    host = ip.clone();
                }
                host
            }
        };
        host
    }).collect();
    args.domainIPs = domainIPsWithoutPorts;

    Ok(Arc::new(args))
}

// Failures of the DNS (bucket federation) stores.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum DnsError {
    /// ErrNoEntriesFound - Indicates no entries were found for the given key (directory)
    #[error("No entries found for this key")]
    NoEntriesFound,
    /// ErrDomainMissing - Indicates domain is missing
    #[error("domain is missing")]
    DomainMissing,
    /// ErrNotImplemented - Indicates the functionality which is not implemented
    #[error("The method is not implemented")]
    NotImplemented,
}
