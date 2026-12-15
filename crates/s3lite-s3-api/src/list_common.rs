//! What the three listings (ListObjects, ListObjectsV2, ListObjectVersions) share: the paging and display arguments with the
//! validation of `validateListObjectsArgs`, the owner, the storage class, the sealed ETags and the shaping of a stored object
//! into the s3s DTOs.
use crate::convert::{etag, non_empty, ts};
use crate::ctx::Cx;
use crate::errors::from_code;
use crate::reply::XmlDocument;
use crate::sure::sure;
use s3lite_kernel::domain::kernel::objnames::is_valid_object_prefix;
use s3lite_services::cmd::{
    filter_storage_class, GLOBAL_SRV_DEFAULT_OWNER_ID, GLOBAL_SRV_DEFAULT_STORAGE_CLASS, MAX_OBJECT_LIST, s3_encode_name, decrypt_e_tags,
};
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::api_errors::{ERR_INVALID_ENCODING_METHOD, ERR_INVALID_MAX_KEYS, ERR_INVALID_OBJECT_NAME, ERR_NOT_IMPLEMENTED};
use s3s::dto::{CommonPrefix, ETag, EncodingType, Object, Owner};
use s3s::xml::{Serialize, Serializer};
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
            encoding: encoding.map(|encoding_type| encoding_type.as_str().to_string()).unwrap_or_default(),
            max_keys: max_keys.unwrap_or(MAX_OBJECT_LIST as i32),
        }
    }

    /// `validateListObjectsArgs`: the limit, the encoding method, the prefix and a marker that must share the prefix.
    pub(crate) fn check(&self, marker: &str) -> S3Result<()> {
        if self.max_keys < 0 {
            return Err(from_code(ERR_INVALID_MAX_KEYS));
        }
        if !self.encoding.is_empty() && !self.encoding.eq_ignore_ascii_case("url") {
            return Err(from_code(ERR_INVALID_ENCODING_METHOD));
        }
        if !is_valid_object_prefix(&self.prefix) {
            return Err(from_code(ERR_INVALID_OBJECT_NAME));
        }
        if !marker.is_empty() && !marker.starts_with(&self.prefix) {
            return Err(from_code(ERR_NOT_IMPLEMENTED));
        }
        Ok(())
    }

    /// A key, prefix or marker as the response shows it (url-encoded on request).
    pub(crate) fn enc(&self, text: &str) -> String {
        s3_encode_name(text, &self.encoding)
    }

    pub(crate) fn encoded(&self, text: &str) -> Option<String> {
        non_empty(&self.enc(text))
    }

    pub(crate) fn encoding_type(&self) -> Option<EncodingType> {
        non_empty(&self.encoding).map(EncodingType::from)
    }

    pub(crate) fn common_prefixes(&self, list: &[String]) -> Option<Vec<CommonPrefix>> {
        Some(list.iter().map(|common_prefix| CommonPrefix { prefix: Some(self.enc(common_prefix)) }).collect())
    }
}

/// The owner every listed object carries.
pub(crate) fn owner() -> Owner {
    Owner { id: Some(GLOBAL_SRV_DEFAULT_OWNER_ID.to_string()), display_name: Some(OWNER_NAME.to_string()) }
}

/// The ETags of encrypted objects are sealed in the metadata: the client sees the ETag of the data it sent.
pub(crate) async fn reveal_etags(context: &Cx, objects: &mut [ObjectInfo]) -> S3Result<()> {
    decrypt_e_tags(&context.ctx.to_token(), context.host.kms.kms().as_deref(), objects).await.map_err(|error| context.fail(&error))
}

/// The storage class of an object as the client sees it (the deployment default for objects that carry none).
pub(crate) fn storage_class(context: &Cx, object: &ObjectInfo) -> String {
    if object.storage_class.is_empty() {
        return GLOBAL_SRV_DEFAULT_STORAGE_CLASS.to_string();
    }
    filter_storage_class(&context.state.life, &context.ctx, &object.storage_class)
}

/// One stored object as an entry of a (v1 or v2) listing.
pub(crate) fn object_of(context: &Cx, view: &View, object: &ObjectInfo, owner: Option<Owner>) -> Object {
    Object {
        key: Some(view.enc(&object.name)),
        last_modified: Some(ts(&object.mod_time)),
        e_tag: etag(&object.e_tag),
        size: Some(object.size),
        storage_class: Some(storage_class(context, object).into()),
        owner,
        ..Default::default()
    }
}

/// The original writes an `ETag` element in every entry, empty for an object that has none, and s3s leaves it out: the
/// entries with an empty tag where there is none, when there is such an entry.
pub(crate) fn with_every_tag(entries: Option<&[Object]>) -> Option<Vec<Object>> {
    let entries = entries?;
    entries.iter().any(|entry| entry.e_tag.is_none()).then(|| {
        let tagged = |mut entry: Object| {
            entry.e_tag.get_or_insert_with(|| ETag::Strong(String::new()));
            entry
        };
        entries.iter().cloned().map(tagged).collect()
    })
}

/// The document s3s writes of a listing, with its empty tags as empty elements.
pub(crate) fn document_of<T: Serialize>(listing: &T) -> XmlDocument {
    let mut document = Vec::new();
    let mut serializer = Serializer::new(&mut document);
    // the document is written to memory: nothing can fail, and it is UTF-8
    sure(serializer.decl().and_then(|()| listing.serialize(&mut serializer)));
    // s3s puts quotes around a tag, an empty one too; character data cannot spell this markup
    XmlDocument(sure(String::from_utf8(document)).replace("<ETag>\"\"</ETag>", "<ETag></ETag>").into_bytes())
}

/// The objects of a listing that carry a name (a nameless entry is a placeholder of the object layer).
pub(crate) fn named(objects: &[ObjectInfo]) -> impl Iterator<Item = &ObjectInfo> {
    objects.iter().filter(|object| !object.name.is_empty())
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod entry_tag_tests;
