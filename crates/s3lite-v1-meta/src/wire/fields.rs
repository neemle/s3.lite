use s3lite_stored_model::MetadataError;

use super::cursor::Cursor;

pub(crate) struct Fields<'record, const COUNT: usize> {
    values: [Option<&'record [u8]>; COUNT],
}

impl<'record, const COUNT: usize> Fields<'record, COUNT> {
    pub(crate) fn read(map: &'record [u8], keys: &[&str; COUNT]) -> Result<Self, MetadataError> {
        let mut cursor = Cursor::new(map);
        let mut values = [None; COUNT];
        for _ in 0..cursor.map()? {
            let key = cursor.text()?;
            let at = keys.iter().position(|known| known.as_bytes() == key);
            let slot = at.ok_or(MetadataError::Corrupt("unknown key"))?;
            if values[slot].replace(cursor.raw()?).is_some() {
                return Err(MetadataError::Corrupt("duplicate key"));
            }
        }
        cursor.finish()?;
        Ok(Self { values })
    }

    pub(crate) fn optional(&self, slot: usize) -> Option<Cursor<'record>> {
        self.values[slot].map(Cursor::new)
    }

    pub(crate) fn required(&self, slot: usize) -> Result<Cursor<'record>, MetadataError> {
        self.optional(slot).ok_or(MetadataError::Corrupt("missing key"))
    }
}
