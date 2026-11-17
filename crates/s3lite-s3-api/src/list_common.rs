//! What the three listings (ListObjects, ListObjectsV2, ListObjectVersions) share: the paging and display arguments with the
//! validation of `validateListObjectsArgs`, the owner, the storage class, the sealed ETags and the shaping of a stored object
//! into the s3s DTOs.
use crate::convert::{etag, non_empty, ts};
use crate::ctx::Cx;
use crate::errors::from_code;
use s3lite_kernel::domain::kernel::objnames::IsValidObjectPrefix;
use s3lite_services::cmd::{
    filterStorageClass, globalSrvDefaultOwnerID, globalSrvDefaultStorageClass, maxObjectList, s3EncodeName, DecryptETags,
};
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::api_errors::{ErrInvalidEncodingMethod, ErrInvalidMaxKeys, ErrInvalidObjectName, ErrNotImplemented};
use s3s::dto::{CommonPrefix, EncodingType, Object, Owner};
use s3s::S3Result;

/// The display name every listing gives the owner of the objects of the deployment.
const OWNER_NAME: &str = "s3lite";

/// How a listing is paged and shown: the arguments all three listings take.
pub(crate) struct View {
    pub prefix: String,
    pub delimiter: String,
    pub encoding: String,
    pub max_keys: i32,
}

impl View {
    pub(crate) fn of(prefix: Option<&String>, delimiter: Option<&String>, encoding: Option<&EncodingType>, max_keys: Option<i32>) -> View {
        View {
            prefix: prefix.cloned().unwrap_or_default(),
            delimiter: delimiter.cloned().unwrap_or_default(),
            encoding: encoding.map(|e| e.as_str().to_string()).unwrap_or_default(),
            max_keys: max_keys.unwrap_or(maxObjectList as i32),
        }
    }

    /// `validateListObjectsArgs`: the limit, the encoding method, the prefix and a marker that must share the prefix.
    pub(crate) fn check(&self, marker: &str) -> S3Result<()> {
        if self.max_keys < 0 {
            return Err(from_code(ErrInvalidMaxKeys));
        }
        if !self.encoding.is_empty() && !self.encoding.eq_ignore_ascii_case("url") {
            return Err(from_code(ErrInvalidEncodingMethod));
        }
        if !IsValidObjectPrefix(&self.prefix) {
            return Err(from_code(ErrInvalidObjectName));
        }
        if !marker.is_empty() && !marker.starts_with(&self.prefix) {
            return Err(from_code(ErrNotImplemented));
        }
        Ok(())
    }

    /// A key, prefix or marker as the response shows it (url-encoded on request).
    pub(crate) fn enc(&self, s: &str) -> String {
        s3EncodeName(s, &self.encoding)
    }

    pub(crate) fn encoded(&self, s: &str) -> Option<String> {
        non_empty(&self.enc(s))
    }

    pub(crate) fn encoding_type(&self) -> Option<EncodingType> {
        non_empty(&self.encoding).map(EncodingType::from)
    }

    pub(crate) fn common_prefixes(&self, list: &[String]) -> Option<Vec<CommonPrefix>> {
        Some(list.iter().map(|p| CommonPrefix { prefix: Some(self.enc(p)) }).collect())
    }
}

/// The owner every listed object carries.
pub(crate) fn owner() -> Owner {
    Owner { id: Some(globalSrvDefaultOwnerID.to_string()), display_name: Some(OWNER_NAME.to_string()) }
}

/// The ETags of encrypted objects are sealed in the metadata: the client sees the ETag of the data it sent.
pub(crate) async fn reveal_etags(cx: &Cx, objects: &mut [ObjectInfo]) -> S3Result<()> {
    DecryptETags(&cx.ctx.to_token(), cx.state.cfg.kms.as_ref().as_deref(), objects).await.map_err(|e| cx.fail(&e))
}

/// The storage class of an object as the client sees it (the deployment default for objects that carry none).
pub(crate) fn storage_class(cx: &Cx, o: &ObjectInfo) -> String {
    if o.StorageClass.is_empty() {
        return globalSrvDefaultStorageClass.to_string();
    }
    filterStorageClass(&cx.state.life, &cx.ctx, &o.StorageClass)
}

/// One stored object as an entry of a (v1 or v2) listing.
pub(crate) fn object_of(cx: &Cx, view: &View, o: &ObjectInfo, owner: Option<Owner>) -> Object {
    Object {
        key: Some(view.enc(&o.Name)),
        last_modified: Some(ts(&o.ModTime)),
        e_tag: etag(&o.ETag),
        size: Some(o.Size),
        storage_class: Some(storage_class(cx, o).into()),
        owner,
        ..Default::default()
    }
}

/// The objects of a listing that carry a name (a nameless entry is a placeholder of the object layer).
pub(crate) fn named(objects: &[ObjectInfo]) -> impl Iterator<Item = &ObjectInfo> {
    objects.iter().filter(|o| !o.Name.is_empty())
}
