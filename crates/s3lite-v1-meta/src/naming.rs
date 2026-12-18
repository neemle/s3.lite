const INTERNAL: &str = "-internal-";
const META: &str = "-meta-";

#[derive(Debug, Clone)]
pub struct V1Naming {
    write_prefix: String,
    read_prefixes: Vec<String>,
    any_vendor: bool,
    meta_prefix: String,
    decoded_prefix: String,
    legacy_section: String,
}

fn capitalised(prefix: &str) -> String {
    let words = prefix.split('-').map(|word| {
        let mut letters = word.chars();
        let first = letters.next().map(|letter| letter.to_ascii_uppercase());
        first.into_iter().chain(letters).collect::<String>()
    });
    words.collect::<Vec<_>>().join("-")
}

fn starts_like(key: &[u8], prefix: &str) -> bool {
    key.get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
}

fn vendor_length(key: &[u8]) -> Option<usize> {
    let rest = key.get(2..).filter(|_| starts_like(key, "x-"))?;
    let name = rest.iter().take_while(|letter| letter.is_ascii_alphanumeric()).count();
    let found = name > 0 && starts_like(&rest[name..], INTERNAL);
    found.then(|| 2 + name + INTERNAL.len())
}

fn respelled(key: &[u8], length: usize, prefix: &str, capital: bool) -> Option<Vec<u8>> {
    let wanted = if capital {
        capitalised(prefix)
    } else {
        prefix.to_string()
    };
    let changed = !key.starts_with(wanted.as_bytes());
    changed.then(|| [wanted.as_bytes(), &key[length..]].concat())
}

impl V1Naming {
    pub fn new(write_prefix: impl Into<String>, other_read_prefixes: Vec<String>) -> Self {
        let write_prefix = write_prefix.into();
        let meta_prefix = write_prefix.replace(INTERNAL, META);
        let decoded_prefix = write_prefix.clone();
        let mut read_prefixes = other_read_prefixes;
        read_prefixes.push(write_prefix.clone());
        Self {
            write_prefix,
            read_prefixes,
            any_vendor: false,
            meta_prefix,
            decoded_prefix,
            legacy_section: String::new(),
        }
    }

    pub fn accepting_any_vendor(self) -> Self {
        Self {
            any_vendor: true,
            ..self
        }
    }

    pub fn user_metadata_written_as(self, prefix: impl Into<String>) -> Self {
        Self {
            meta_prefix: prefix.into(),
            ..self
        }
    }

    pub fn read_as(mut self, prefix: impl Into<String>) -> Self {
        self.decoded_prefix = prefix.into();
        self.read_prefixes.push(self.decoded_prefix.clone());
        self
    }

    /// The key under which a version of the first form keeps the record of the vendor that wrote it.
    pub fn legacy_section_named(self, name: impl Into<String>) -> Self {
        Self {
            legacy_section: name.into(),
            ..self
        }
    }

    pub(crate) fn legacy_section(&self) -> &str {
        &self.legacy_section
    }

    pub(crate) fn key(&self, name: &str) -> Vec<u8> {
        [self.write_prefix.as_bytes(), name.as_bytes()].concat()
    }

    fn internal_length(&self, key: &[u8]) -> Option<usize> {
        let known = self
            .read_prefixes
            .iter()
            .find(|prefix| starts_like(key, prefix))
            .map(String::len);
        known.or_else(|| vendor_length(key).filter(|_| self.any_vendor))
    }

    fn meta_length(&self, key: &[u8]) -> Option<usize> {
        let prefixes = self.read_prefixes.iter().map(|prefix| prefix.replace(INTERNAL, META));
        prefixes
            // `x-amz-meta-*` is the namespace of every S3 client, never the metadata of a vendor
            .filter(|prefix| !starts_like(prefix.as_bytes(), "x-amz-"))
            .filter(|prefix| starts_like(key, prefix))
            .map(|prefix| prefix.len())
            .next()
    }

    /// Where the server finds the internal entry `name`: the key spelled exactly that way, else the first alias of it.
    pub(crate) fn position<V>(&self, entries: &[(Vec<u8>, V)], name: &str) -> Option<usize> {
        let exact = [self.decoded_prefix.as_bytes(), name.as_bytes()].concat();
        let found = entries.iter().position(|(key, _)| *key == exact);
        found.or_else(|| entries.iter().position(|(key, _)| self.means(key, name)))
    }

    /// The internal entry `name` as the server reads it: the key spelled exactly that way, and no alias of it.
    pub(crate) fn exact<'entries>(
        &self,
        entries: &'entries [(Vec<u8>, Vec<u8>)],
        name: &str,
    ) -> Option<&'entries (Vec<u8>, Vec<u8>)> {
        let wanted = [self.decoded_prefix.as_bytes(), name.as_bytes()].concat();
        entries.iter().find(|(key, _)| *key == wanted)
    }

    /// Whether the key names the internal entry `name` in the spelling it is read in, by any vendor the drive knows.
    pub(crate) fn means(&self, key: &[u8], name: &str) -> bool {
        let spelled = self.read_spelling(key).unwrap_or_else(|| key.to_vec());
        spelled == [self.decoded_prefix.as_bytes(), name.as_bytes()].concat()
    }

    pub(crate) fn is_internal(&self, key: &[u8]) -> bool {
        self.internal_length(key).is_some()
    }

    pub(crate) fn is(&self, key: &[u8], name: &str) -> bool {
        self.internal_length(key)
            .is_some_and(|length| key[length..] == *name.as_bytes())
    }

    fn spelled(&self, key: &[u8], internal: &str, meta: &str) -> Option<Vec<u8>> {
        if let Some(length) = self.internal_length(key) {
            let head = String::from_utf8_lossy(&key[..length]);
            let capital = head == capitalised(&head.to_ascii_lowercase());
            return respelled(key, length, internal, capital);
        }
        let length = self.meta_length(key)?;
        respelled(key, length, meta, key.starts_with(b"X-"))
    }

    pub(crate) fn write_spelling(&self, key: &[u8]) -> Option<Vec<u8>> {
        self.spelled(key, &self.write_prefix, &self.meta_prefix)
    }

    pub(crate) fn read_spelling(&self, key: &[u8]) -> Option<Vec<u8>> {
        self.spelled(key, &self.decoded_prefix, &self.decoded_prefix.replace(INTERNAL, META))
    }
}
