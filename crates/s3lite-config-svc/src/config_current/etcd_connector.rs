use anyhow::Result;
use s3lite_etcd::{EtcdClient, EtcdConfig};

#[async_trait::async_trait]
pub(crate) trait EtcdConnector: Sync {
    async fn connect(&self, settings: &EtcdConfig, path_prefix: &str) -> Result<EtcdClient>;
}

pub(crate) struct LiveEtcdConnector;

#[async_trait::async_trait]
impl EtcdConnector for LiveEtcdConnector {
    async fn connect(&self, settings: &EtcdConfig, path_prefix: &str) -> Result<EtcdClient> {
        EtcdClient::connect(settings, path_prefix).await
    }
}
