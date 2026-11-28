use anyhow::Result;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{RemoteVersionID, WarmBackendGetOpts};
use s3lite_ports::ports::{object::ObjectLayer, tier::WarmBackend};
use s3lite_service_core::admin_types::{TierConfig, TierCreds};
use s3lite_service_core::cmd::{TierConfigEditing, TierConfigReloading, TierLookup};
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::io::Cursor;
use std::sync::Arc;
use tokio::io::AsyncRead;

pub(super) const TIER: &str = "COLD";
pub(super) const REMOTE_NAME: &str = "stored-report";
pub(super) const REMOTE_VERSION: &str = "stored-revision";

pub(super) struct ReadOnlyTier {
    pub(super) bytes: Option<&'static [u8]>,
    pub(super) length: i64,
}

s3lite_service_core::impl_hub_any!(ReadOnlyTier);

impl TierLookup for ReadOnlyTier {
    fn empty(&self) -> bool {
        false
    }
    fn tier_type(&self, _: &str) -> String {
        "test tier".into()
    }
    fn list_tiers(&self) -> Vec<TierConfig> {
        unreachable!()
    }
    fn is_tier_valid(&self, name: &str) -> bool {
        name == TIER
    }

    fn get_driver<'s, 'c, 'name, 'a>(
        &'s self,
        _: &'c Ctx,
        name: &'name str,
    ) -> BoxFuture<'a, Result<Arc<dyn WarmBackend>>>
    where
        's: 'a,
        'c: 'a,
        'name: 'a,
        Self: 'a,
    {
        Box::pin(async move {
            assert_eq!(name, TIER);
            if self.bytes.is_none() {
                anyhow::bail!("tier removed from configuration");
            }
            Ok(Arc::new(Self {
                bytes: self.bytes,
                length: self.length,
            }) as Arc<dyn WarmBackend>)
        })
    }
}

// These methods belong to the tier configuration port. Restore only uses its lookup.
macro_rules! unused_tier_calls {
    ($(fn $name:ident<$($bound:lifetime),*>($receiver:ty $(, $param:ident: $kind:ty)*) -> $out:ty;)+) => {
        $(
            fn $name<$($bound,)* 'a>(self: $receiver $(, $param: $kind)*) -> BoxFuture<'a, $out>
            where
                $($bound: 'a,)*
                Self: 'a,
            {
                panic!("unexpected tier operation: {}", stringify!($name));
            }
        )+
    };
}

impl TierConfigEditing for ReadOnlyTier {
    unused_tier_calls! {
        fn add_entry<'s, 'c>(&'s Self, _ctx: &'c Ctx, _tier: TierConfig, _ignore: bool) -> Result<()>;
        fn edit<'s, 'c, 'n>(&'s Self, _ctx: &'c Ctx, _name: &'n str, _creds: TierCreds) -> Result<()>;
        fn remove_entries<'s, 'c, 'n>(&'s Self, _ctx: &'c Ctx, _name: &'n str, _force: bool) -> Result<()>;
        fn verify<'s, 'c, 'n>(&'s Self, _ctx: &'c Ctx, _name: &'n str) -> Result<()>;
        fn save<'s, 'c, 'o>(&'s Self, _ctx: &'c Ctx, _object: &'o dyn ObjectLayer) -> Result<()>;
    }
}

impl TierConfigReloading for ReadOnlyTier {
    fn refreshed_at(&self) -> Timestamp {
        unreachable!()
    }

    unused_tier_calls! {
        fn reload<'s, 'c, 'o>(&'s Self, _ctx: &'c Ctx, _object: &'o dyn ObjectLayer) -> Result<()>;
        fn initialize<'c>(Arc<Self>, _ctx: &'c Ctx, _object: Arc<dyn ObjectLayer>) -> Result<()>;
    }
}

type TierReader = Box<dyn AsyncRead + Unpin + Send>;

impl WarmBackend for ReadOnlyTier {
    fn get_value<'s, 'n, 'a>(
        &'s self,
        name: &'n str,
        version: RemoteVersionID,
        options: WarmBackendGetOpts,
    ) -> BoxFuture<'a, Result<TierReader>>
    where
        's: 'a,
        'n: 'a,
        Self: 'a,
    {
        Box::pin(async move {
            assert_eq!(name, REMOTE_NAME);
            assert_eq!(version.0, REMOTE_VERSION);
            assert_eq!(options.start_offset, 0);
            assert_eq!(options.length, self.length);
            Ok(Box::new(Cursor::new(self.bytes.expect("driver was configured"))) as TierReader)
        })
    }

    unused_tier_calls! {
        fn put<'s, 'n>(&'s Self, _name: &'n str, _reader: TierReader, _len: i64) -> Result<RemoteVersionID>;
        fn put_with_meta<'s, 'n>(
            &'s Self, _name: &'n str, _reader: TierReader, _len: i64, _meta: HashMap<String, String>
        ) -> Result<RemoteVersionID>;
        fn remove_entries<'s, 'n>(&'s Self, _name: &'n str, _version: RemoteVersionID) -> Result<()>;
        fn in_use<'s>(&'s Self) -> Result<bool>;
    }
}
