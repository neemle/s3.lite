use anyhow::anyhow;
use crate::prelude::Result;
use crate::xml;
use crate::types::ObjectInfo;
use crate::client::meta_part::{decode_if, parse_list_result};
use crate::client::part_read::version_entry;

/// Where a listing is: the markers of the next request and whether the last page said there is more.
pub(super) struct ListCursor {
    /// continuation token of the objects listing
    pub(super) token: String,
    /// key marker and version marker of the versions listing
    pub(super) key_marker: String,
    pub(super) version_marker: String,
    pub(super) more: bool,
}

impl ListCursor {
/// A page of the versions listing (`Version`, `DeleteMarker` and `CommonPrefixes` entries).
    pub(super) fn take_versions_page(&mut self, body: &[u8]) -> Result<Vec<ObjectInfo>> {
        let root = xml::parse(body).map_err(|error| anyhow!(error))?;
        let decode = root.text_of("EncodingType") == "url";
        let items = root.children.iter().filter_map(|n| version_entry(n, decode)).collect();
        self.more = root.text_of("IsTruncated").trim() == "true";
        self.key_marker = decode_if(decode, root.text_of("NextKeyMarker"));
        self.version_marker = root.text_of("NextVersionIdMarker");
        if self.more && self.key_marker == "" && self.version_marker == "" {
            self.more = false;
        }
        Ok(items)
    }

/// A page of the V2 listing: objects, then the common prefixes.
    pub(super) fn take_result_page(&mut self, body: &[u8], bucket: &str) -> Result<Vec<ObjectInfo>> {
        let page = parse_list_result(body, bucket)?;
        let mut items = page.contents;
        items.extend(page.common_prefixes.into_iter().map(|prefix| ObjectInfo { key: prefix.prefix, ..Default::default() }));
        self.more = page.is_truncated;
        self.token = page.next_continuation_token;
        if self.token.is_empty() {
            self.more = false;
        }
        Ok(items)
    }
}
