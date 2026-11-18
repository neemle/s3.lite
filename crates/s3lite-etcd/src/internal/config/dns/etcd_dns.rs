//! PORT OF go-src/internal/config/dns/etcd_dns.go (291 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;
use crate::client::{EtcdClient, EtcdConfig};

pub const ETCD_PATH_SEPARATOR: &str = "/";

// stands in for context.WithTimeout(context.Background(), defaultContextTimeout) + cancel()
async fn with_default_timeout<T>(fut: impl std::future::Future<Output = Result<T>>) -> Result<T> {
    match tokio::time::timeout(DEFAULT_CONTEXT_TIMEOUT, fut).await {
        Ok(value) => value,
        Err(_) => Err(anyhow!("context deadline exceeded")),
    }
}

// create a new coredns service record for the bucket.
pub fn new_core_dns_msg(ip: &str, port: &str, ttl: u32, timestamp: Timestamp) -> Result<Vec<u8>> {
    Ok(serde_json::to_vec(&SrvRecord {
        host: ip.to_string(),
        port: Some(port.parse::<serde_json::Number>()?),
        ttl: ttl,
        creation_date: timestamp,
        ..Default::default()
    })?)
}

// CoreDNS - represents dns config for coredns server.
pub struct CoreDNS {
    pub domain_names: Vec<String>,
    pub domain_i_ps: HashSet<String>, // set.StringSet
    pub domain_port: String,
    pub prefix_path: String,
    pub etcd_client: Option<EtcdClient>,
}

impl CoreDNS {
    // Retrieves list of entries under the key passed.
    // Note that this method fetches entries upto only two levels deep.
    pub async fn list(&self, key: &str, domain: bool) -> Result<Vec<SrvRecord>> {
        let mut key = key.to_string();
        let etcd_client = self.etcd_client.as_ref().ok_or_else(|| anyhow!("etcd client is nil"))?;
        let mut kvs = with_default_timeout(etcd_client.get_prefix(&key, false)).await?;

        if kvs.is_empty() {
            key = key.strip_suffix(ETCD_PATH_SEPARATOR).unwrap_or(&key).to_string();
            kvs = with_default_timeout(etcd_client.get(&key))
                .await?
                .map(|value| vec![crate::client::KeyValue { key: key.clone(), value }])
                .unwrap_or_default();
            // only if we are looking at `domain` as true
            // we should return error here.
            if domain && kvs.is_empty() {
                return Err(anyhow::Error::new(DnsError::DomainMissing));
            }
        }

        let mut srv_records: Vec<SrvRecord> = Vec::new();
        for n in &kvs {
            let mut srv_record: SrvRecord = serde_json::from_slice(&n.value)?;
            srv_record.key = n.key.strip_prefix(key.as_str()).unwrap_or(&n.key).to_string();
            srv_record.key = srv_record.key.strip_suffix(srv_record.host.as_str()).unwrap_or(&srv_record.key).to_string();

            // Skip non-bucket entry like for a key
            // /skydns/net/s3litecloud/10.0.0.1 that may exist as
            // dns entry for the server (rather than the bucket
            // itself).
            if srv_record.key == "" {
                continue;
            }

            srv_record.key = msg_un_path(&srv_record.key);
            srv_records.push(srv_record);
        }
        srv_records.sort_by(|left, right| left.key.cmp(&right.key));
        Ok(srv_records)
    }
}

#[async_trait::async_trait]
impl Store for CoreDNS {
    // Close closes the internal etcd client and cannot be used further
    async fn close(&self) -> Result<()> {
        // the connection closes with the last clone of the client
        Ok(())
    }

    // List - Retrieves list of DNS entries for the domain.
    async fn list_all(&self) -> Result<HashMap<String, Vec<SrvRecord>>> {
        let mut srv_records: HashMap<String, Vec<SrvRecord>> = HashMap::new();
        for domain_name in &self.domain_names {
            let key = msg_path(&format!("{domain_name}."), &self.prefix_path);
            let records = self.list(&(key + ETCD_PATH_SEPARATOR), true).await?;
            for record in records {
                if record.key == "" {
                    continue;
                }
                srv_records.entry(record.key.clone()).or_default().push(record);
            }
        }
        Ok(srv_records)
    }

    // Get - Retrieves DNS records for a bucket.
    async fn get_value(&self, bucket: &str) -> Result<Vec<SrvRecord>> {
        let mut srv_records: Vec<SrvRecord> = Vec::new();
        for domain_name in &self.domain_names {
            let key = msg_path(&format!("{bucket}.{domain_name}."), &self.prefix_path);
            let records = self.list(&key, false).await?;
            // Make sure we have record.Key is empty
            // this can only happen when record.Key
            // has bucket entry with exact prefix
            // match any record.Key which do not
            // match the prefixes we skip them.
            for record in records {
                if record.key != "" {
                    continue;
                }
                srv_records.push(record);
            }
        }
        if srv_records.is_empty() {
            return Err(anyhow::Error::new(DnsError::NoEntriesFound));
        }
        Ok(srv_records)
    }

    // Put - Adds DNS entries into etcd endpoint in CoreDNS etcd message format.
    async fn put(&self, bucket: &str) -> Result<()> {
        let _ = self.delete(bucket).await; // delete any existing entries.

        let etcd_client = self.etcd_client.as_ref().ok_or_else(|| anyhow!("etcd client is nil"))?;
        let timestamp = Timestamp::now();
        for ip in &self.domain_i_ps {
            let bucket_msg = new_core_dns_msg(ip, &self.domain_port, DEFAULT_TTL, timestamp)?;
            for domain_name in &self.domain_names {
                let mut key = msg_path(&format!("{bucket}.{domain_name}"), &self.prefix_path);
                key = key + ETCD_PATH_SEPARATOR + ip;
                let res = with_default_timeout(etcd_client.put(&key, &bucket_msg, None)).await;
                if let Err(error) = res {
                    let _ = with_default_timeout(etcd_client.delete(&key)).await;
                    return Err(error);
                }
            }
        }
        Ok(())
    }

    // Delete - Removes DNS entries added in Put().
    async fn delete(&self, bucket: &str) -> Result<()> {
        let etcd_client = self.etcd_client.as_ref().ok_or_else(|| anyhow!("etcd client is nil"))?;
        for domain_name in &self.domain_names {
            let key = msg_path(&format!("{bucket}.{domain_name}."), &self.prefix_path);
            with_default_timeout(etcd_client.delete_prefix(&(key + ETCD_PATH_SEPARATOR))).await?;
        }
        Ok(())
    }

    // DeleteRecord - Removes a specific DNS entry
    async fn delete_record(&self, record: SrvRecord) -> Result<()> {
        let etcd_client = self.etcd_client.as_ref().ok_or_else(|| anyhow!("etcd client is nil"))?;
        for domain_name in &self.domain_names {
            let key = msg_path(&format!("{}.{}.", record.key, domain_name), &self.prefix_path);

            with_default_timeout(etcd_client.delete(&(key + ETCD_PATH_SEPARATOR + &record.host))).await?;
        }
        Ok(())
    }

    // String stringer name for this implementation of dns.Store
    fn string(&self) -> String {
        "etcdDNS".to_string()
    }
}

// EtcdOption - functional options pattern style
pub type EtcdOption = Box<dyn Fn(&mut CoreDNS) + Send + Sync>;

// DomainNames set a list of domain names used by this CoreDNS
// client setting, note this will fail if set to empty when
// constructor initializes.
pub fn domain_names(domain_names: Vec<String>) -> EtcdOption {
    Box::new(move |args: &mut CoreDNS| {
        args.domain_names = domain_names.clone();
    })
}

// DomainIPs set a list of custom domain IPs, note this will
// fail if set to empty when constructor initializes.
pub fn domain_i_ps(domain_i_ps: HashSet<String>) -> EtcdOption {
    Box::new(move |args: &mut CoreDNS| {
        args.domain_i_ps = domain_i_ps.clone();
    })
}

// DomainPort - is a string version of server port
pub fn domain_port(domain_port: String) -> EtcdOption {
    Box::new(move |args: &mut CoreDNS| {
        args.domain_port = domain_port.clone();
    })
}

// CoreDNSPath - custom prefix on etcd to populate DNS
// service records, optional and can be empty.
// if empty then c.prefixPath is used i.e "/skydns"
pub fn core_dns_path(prefix: impl Into<String>) -> EtcdOption {
    let prefix: String = prefix.into();
    Box::new(move |args: &mut CoreDNS| {
        args.prefix_path = prefix.clone();
    })
}

// NewCoreDNS - initialize a new coreDNS set/unset values.
pub async fn new_core_dns(config: EtcdConfig, setters: Vec<EtcdOption>) -> Result<Arc<dyn Store>> {
    // the DNS records live below the CoreDNS path, outside of the path prefix of the other keys
    new_core_dns_with(EtcdClient::connect(&config, "").await?, setters)
}

// NewCoreDNSWith - the same over a client the caller connected.
pub fn new_core_dns_with(etcd_client: EtcdClient, setters: Vec<EtcdOption>) -> Result<Arc<dyn Store>> {

    let mut args = CoreDNS {
        domain_names: Vec::new(),
        domain_i_ps: HashSet::new(),
        domain_port: String::new(),
        prefix_path: String::new(),
        etcd_client: Some(etcd_client),
    };

    for setter in &setters {
        setter(&mut args);
    }

    if args.domain_names.is_empty() || args.domain_i_ps.is_empty() {
        return Err(anyhow!("invalid argument"));
    }

    // strip ports off of domainIPs
    // set.StringSet.ApplyFunc
    let domain_i_ps_without_ports: HashSet<String> = args.domain_i_ps.iter().map(|ip| {
        // net.SplitHostPort(ip)
        let host: String = match crate::pkg::net::split_host_and_port(ip) {
            Ok((host, _port)) => host,
            Err(error) => {
                let mut host = String::new();
                if error.to_string().contains("missing port in address") {
                    host = ip.clone();
                }
                host
            }
        };
        host
    }).collect();
    args.domain_i_ps = domain_i_ps_without_ports;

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
