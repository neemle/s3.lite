//! Key and KeySet (key.go).
use super::*;

/// Key - conditional key whose name and it's optional variable.
/// Examples are `aws:SourceIp`, `s3:ExistingObjectTag/tag-key`.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct Key {
    pub name: KeyName,
    pub variable: String,
}

/// NewKey - creates new key with name and variable.
pub fn NewKey(name: KeyName, variable: &str) -> Key {
    Key { name, variable: variable.to_string() }
}

/// parseKey - parses a key string such as `s3:prefix` or `s3:ExistingObjectTag/foo`: the part before the first '/'
/// has to be exactly one of AllSupportedKeys, the variable is not checked.
pub fn parseKey(s: &str) -> std::result::Result<Key, String> {
    let (name, variable) = match s.find('/') {
        Some(i) => (&s[..i], &s[i + 1..]),
        None => (s, ""),
    };
    let key = NewKey(KeyName::from(name), variable);
    if key.IsValid() {
        return Ok(key);
    }
    Err(format!("invalid condition key '{}'", s))
}

/// ParseKey - parseKey as a policy Result.
pub fn ParseKey(s: &str) -> Result<Key> {
    parseKey(s).map_err(|e| perr!("{}", e))
}

impl Key {
    /// IsValid - checks if key is valid or not.
    pub fn IsValid(&self) -> bool {
        AllSupportedKeys.iter().any(|name| *name == self.name)
    }

    /// Is - checks if this key has same key name or not.
    pub fn Is(&self, name: KeyName) -> bool {
        self.name == name
    }

    /// VarName - returns variable key name, such as "${aws:username}"
    pub fn VarName(&self) -> String {
        self.name.VarName()
    }

    /// Name - returns key name which is stripped value of prefixes "aws:" and "s3:"
    pub fn Name(&self) -> String {
        let name = self.name.Name();
        if self.variable != "" {
            return format!("{}/{}", name, self.variable);
        }
        name
    }

    /// String - returns string representation of the key.
    pub fn String(&self) -> String {
        if self.variable != "" {
            return format!("{}/{}", self.name.0, self.variable);
        }
        self.name.0.to_string()
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.String())
    }
}

/// KeySet - set representation of slice of keys.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeySet(pub BTreeSet<Key>);

impl Deref for KeySet {
    type Target = BTreeSet<Key>;
    fn deref(&self) -> &BTreeSet<Key> {
        &self.0
    }
}
impl DerefMut for KeySet {
    fn deref_mut(&mut self) -> &mut BTreeSet<Key> {
        &mut self.0
    }
}
impl<'a> IntoIterator for &'a KeySet {
    type Item = &'a Key;
    type IntoIter = std::collections::btree_set::Iter<'a, Key>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}
impl IntoIterator for KeySet {
    type Item = Key;
    type IntoIter = std::collections::btree_set::IntoIter<Key>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

/// NewKeySet - returns new KeySet contains given keys.
pub fn NewKeySet(keys: impl IntoIterator<Item = Key>) -> KeySet {
    KeySet(keys.into_iter().collect())
}

impl KeySet {
    /// Add - add a key to key set.
    pub fn Add(&mut self, key: Key) {
        self.0.insert(key);
    }

    /// Merge merges two key sets, duplicates are overwritten
    pub fn Merge(&mut self, mset: &KeySet) {
        for k in mset.0.iter() {
            self.0.insert(k.clone());
        }
    }

    /// Match matches the input key name with current keySet
    pub fn Match(&self, key: &Key) -> bool {
        self.0.contains(key) || self.0.contains(&key.name.ToKey())
    }

    /// Difference - returns a key set contains difference of two keys.
    pub fn Difference(&self, sset: &KeySet) -> KeySet {
        KeySet(self.0.iter().filter(|k| !sset.Match(k)).cloned().collect())
    }

    /// IsEmpty - returns whether key set is empty or not.
    pub fn IsEmpty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn Contains(&self, key: &Key) -> bool {
        self.0.contains(key)
    }

    /// ToSlice - returns slice of keys.
    pub fn ToSlice(&self) -> Vec<Key> {
        self.0.iter().cloned().collect()
    }

    /// String - fmt.Sprintf("%v", set.ToSlice()).
    pub fn String(&self) -> String {
        keySetGoFmt(self)
    }

    pub fn Clone(&self) -> KeySet {
        self.clone()
    }
}

/// keySetDifference - KeySet.Difference: keys of `a` that `b` neither contains verbatim nor by their bare key name.
pub fn keySetDifference(a: &KeySet, b: &KeySet) -> KeySet {
    a.Difference(b)
}

/// keySetGoFmt - Go's `%v` of a KeySet (slice form, sorted here since Go's map order is random).
pub fn keySetGoFmt(s: &KeySet) -> String {
    let v: Vec<String> = s.0.iter().map(|k| k.String()).collect();
    format!("[{}]", v.join(" "))
}
