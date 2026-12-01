use crate::cmd::metacache_entries::MetaCacheEntry;
use crate::cmd::metacache_entries::MatchSide;
use crate::cmd::metacache_entries::MetadataResolutionParams;

// ResolveScan is the outcome of the first pass of `metaCacheEntries::resolve` over the entries.
#[derive(Default)]
pub(super) struct ResolveScan {
    // selected is the index of the directory or the object the others are compared with; None if there is none.
    pub(super) selected: Option<usize>,
    // A directory vote can update selected without changing the agreeing object replicas.
    pub(super) agreed_object: Option<usize>,
    pub(super) dir_exists: i32,
    pub(super) objs_agree: i32,
    pub(super) objs_valid: i32,
}

impl ResolveScan {
// consider counts the entry at `index` and updates the selection.
    pub(super) fn consider(&mut self, entries: &mut [MetaCacheEntry], index: usize, params: &mut MetadataResolutionParams) {
        let entry = &mut entries[index];
        // Empty entry
        if entry.name.is_empty() {
            return;
        }

        if entry.is_dir() {
            self.dir_exists += 1;
            self.selected = Some(index);
            return;
        }

        // Get new entry metadata,
        // shallow decode.
        let Ok(xl) = entry.xlmeta() else { return };
        self.objs_valid += 1;

        // Add all valid to candidates.
        params.candidates.push(xl.versions.clone());

        // We select the first object we find as a candidate and see if all match that.
        // This is to quickly identify if all agree.
        let Some(selected) = self.selected else {
            self.selected = Some(index);
            self.agreed_object = self.selected;
            self.objs_agree = 1;
            return;
        };
        // Names match, check meta; the selection is an earlier element.
        let (earlier, rest) = entries.split_at_mut(index);
        let (side, ok) = rest[0].matches(&mut earlier[selected], params.strict);
        if ok {
            self.selected = Some(if side == MatchSide::This { index } else { selected });
            self.agreed_object = self.selected;
            self.objs_agree += 1;
        }
    }
}
