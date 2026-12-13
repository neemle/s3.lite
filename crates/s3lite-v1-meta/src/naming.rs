#[derive(Debug, Clone)]
pub struct V1Naming {
    write_prefix: String,
    read_prefixes: Vec<String>,
}

impl V1Naming {
    pub fn new(write_prefix: impl Into<String>, other_read_prefixes: Vec<String>) -> Self {
        let write_prefix = write_prefix.into();
        let mut read_prefixes = other_read_prefixes;
        read_prefixes.push(write_prefix.clone());
        Self {
            write_prefix,
            read_prefixes,
        }
    }

    pub fn accepting_any_vendor(self) -> Self {
        self
    }

    pub fn user_metadata_written_as(self, _prefix: impl Into<String>) -> Self {
        self
    }

    pub(crate) fn key(&self, name: &str) -> Vec<u8> {
        [self.write_prefix.as_bytes(), name.as_bytes()].concat()
    }

    fn name_of<'key>(&self, key: &'key [u8]) -> Option<&'key [u8]> {
        self.read_prefixes.iter().find_map(|prefix| {
            let head = key.get(..prefix.len())?;
            head.eq_ignore_ascii_case(prefix.as_bytes())
                .then(|| &key[prefix.len()..])
        })
    }

    pub(crate) fn is_internal(&self, key: &[u8]) -> bool {
        self.name_of(key).is_some()
    }

    pub(crate) fn is(&self, key: &[u8], name: &str) -> bool {
        self.name_of(key) == Some(name.as_bytes())
    }

    pub(crate) fn find<'entries>(
        &self,
        entries: &'entries [(Vec<u8>, Vec<u8>)],
        name: &str,
    ) -> Option<&'entries (Vec<u8>, Vec<u8>)> {
        entries.iter().find(|(key, _)| self.is(key, name))
    }
}
