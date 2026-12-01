use crate::{EtcdClient, KvBackend, RawEvent, RawWatch};
use anyhow::Result;
use std::collections::VecDeque;
use std::sync::Arc;

pub(crate) const ENDPOINT: &str = "https://etcd.example:2379";

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Request {
    Range(Vec<u8>, bool, bool),
    Put(Vec<u8>, Vec<u8>, i64),
    Delete(Vec<u8>, bool),
    Grant(i64),
    Revoke(i64),
    KeepAlive(i64),
    Watch(Vec<u8>),
    Lock(Vec<u8>, i64),
}

pub(crate) enum Reply {
    Done,
    Entries(Vec<(Vec<u8>, Vec<u8>)>),
    Lease(i64),
    Changes(VecDeque<Result<Vec<RawEvent>>>),
    Pending,
}

pub(crate) fn client(
    namespace: &str,
    dispatch: impl Fn(Request) -> Result<Reply> + Send + Sync + 'static,
) -> EtcdClient {
    EtcdClient::with_backend(Arc::new(Backend(dispatch)), namespace)
}

struct Backend<F>(F);

impl<F: Fn(Request) -> Result<Reply>> Backend<F> {
    async fn dispatch(&self, request: Request) -> Result<Reply> {
        match (self.0)(request)? {
            Reply::Pending => std::future::pending().await,
            reply => Ok(reply),
        }
    }

    async fn done(&self, request: Request) -> Result<()> {
        assert!(matches!(self.dispatch(request).await?, Reply::Done));
        Ok(())
    }
}

#[async_trait::async_trait]
impl<F: Fn(Request) -> Result<Reply> + Send + Sync + 'static> KvBackend for Backend<F> {
    fn endpoints(&self) -> Vec<String> {
        vec![ENDPOINT.to_owned()]
    }

    async fn range(&self, key: Vec<u8>, prefix: bool, keys_only: bool) -> Result<Vec<(Vec<u8>, Vec<u8>)>> {
        let Reply::Entries(entries) = self.dispatch(Request::Range(key, prefix, keys_only)).await? else {
            panic!("range must return entries");
        };
        Ok(entries)
    }

    async fn put(&self, key: Vec<u8>, value: Vec<u8>, lease: i64) -> Result<()> {
        self.done(Request::Put(key, value, lease)).await
    }

    async fn delete(&self, key: Vec<u8>, prefix: bool) -> Result<()> {
        self.done(Request::Delete(key, prefix)).await
    }

    async fn grant(&self, ttl: i64) -> Result<i64> {
        let Reply::Lease(lease) = self.dispatch(Request::Grant(ttl)).await? else {
            panic!("grant must return a lease");
        };
        Ok(lease)
    }

    async fn revoke(&self, lease: i64) -> Result<()> {
        self.done(Request::Revoke(lease)).await
    }

    async fn keep_alive(&self, lease: i64) -> Result<()> {
        self.done(Request::KeepAlive(lease)).await
    }

    async fn watch(&self, prefix: Vec<u8>) -> Result<Box<dyn RawWatch>> {
        let Reply::Changes(changes) = self.dispatch(Request::Watch(prefix)).await? else {
            panic!("watch must return changes");
        };
        Ok(Box::new(Watch(changes)))
    }

    async fn lock(&self, name: Vec<u8>, lease: i64) -> Result<()> {
        self.done(Request::Lock(name, lease)).await
    }
}

struct Watch(VecDeque<Result<Vec<RawEvent>>>);

#[async_trait::async_trait]
impl RawWatch for Watch {
    async fn next(&mut self) -> Result<Option<Vec<RawEvent>>> {
        self.0.pop_front().transpose()
    }
}
