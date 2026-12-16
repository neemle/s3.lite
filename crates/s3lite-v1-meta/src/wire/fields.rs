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
            let value = cursor.raw()?;
            if let Some(slot) = at {
                values[slot] = Some(value);
            }
        }
        cursor.finish()?;
        Ok(Self { values })
    }

    /// The fields of a map that was checked before; what stands behind the map is not looked at.
    pub(crate) fn leading(map: &'record [u8], keys: &[&str; COUNT]) -> Self {
        let mut cursor = Cursor::new(map);
        let mut values = [None; COUNT];
        for _ in 0..cursor.map().unwrap_or_default() {
            let key = cursor.text().unwrap_or_default();
            let at = keys.iter().position(|known| known.as_bytes() == key);
            let value = cursor.raw().unwrap_or_default();
            if let Some(slot) = at {
                values[slot] = Some(value);
            }
        }
        Self { values }
    }

    pub(crate) fn optional(&self, slot: usize) -> Option<Cursor<'record>> {
        self.values[slot].map(Cursor::new)
    }

    pub(crate) fn read_or_zero<T: Default>(
        &self,
        slot: usize,
        read: impl FnOnce(&mut Cursor<'record>) -> Result<T, MetadataError>,
    ) -> Result<T, MetadataError> {
        self.optional(slot)
            .map_or_else(|| Ok(T::default()), |mut cursor| read(&mut cursor))
    }
}
