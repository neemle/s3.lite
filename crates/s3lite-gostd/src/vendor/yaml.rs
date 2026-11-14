//! vendor shim `yaml` (owner: G3) -- stand-in for gopkg.in/yaml.v2 / yaml.v3 over `serde_yaml`.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use serde::de::DeserializeOwned;

/// Kind represents the type of a yaml.v3 Node.
pub type Kind = u32;
pub const DocumentNode: Kind = 1 << 0;
pub const SequenceNode: Kind = 1 << 1;
pub const MappingNode: Kind = 1 << 2;
pub const ScalarNode: Kind = 1 << 3;
pub const AliasNode: Kind = 1 << 4;

/// Node represents an element in the YAML document hierarchy (yaml.v3).
///
/// serde_yaml does not expose source marks for nested values, so `Line` and
/// `Column` are only filled when the node was produced by `Unmarshal*` on a
/// parse error location; otherwise they are zero.
#[derive(Debug, Clone)]
pub struct Node {
    pub Kind: Kind,
    pub Tag: String,
    /// Value is the scalar value (for scalar nodes).
    pub Value: String,
    pub Anchor: String,
    pub Content: Vec<Node>,
    pub HeadComment: String,
    pub LineComment: String,
    pub FootComment: String,
    pub Line: i64,
    pub Column: i64,
    raw: serde_yaml::Value,
}

impl Default for Node {
    fn default() -> Self {
        Node::FromValue(serde_yaml::Value::Null)
    }
}

fn scalar_text(v: &serde_yaml::Value) -> String {
    match v {
        serde_yaml::Value::Null => "null".to_string(),
        serde_yaml::Value::Bool(b) => b.to_string(),
        serde_yaml::Value::Number(n) => n.to_string(),
        serde_yaml::Value::String(s) => s.clone(),
        _ => String::new(),
    }
}

impl Node {
    /// FromValue wraps a serde_yaml value in a Node.
    pub fn FromValue(v: serde_yaml::Value) -> Node {
        let mut n = Node {
            Kind: ScalarNode,
            Tag: String::new(),
            Value: String::new(),
            Anchor: String::new(),
            Content: Vec::new(),
            HeadComment: String::new(),
            LineComment: String::new(),
            FootComment: String::new(),
            Line: 0,
            Column: 0,
            raw: serde_yaml::Value::Null,
        };
        match &v {
            serde_yaml::Value::Sequence(seq) => {
                n.Kind = SequenceNode;
                n.Tag = "!!seq".to_string();
                n.Content = seq.iter().cloned().map(Node::FromValue).collect();
            }
            serde_yaml::Value::Mapping(m) => {
                n.Kind = MappingNode;
                n.Tag = "!!map".to_string();
                for (k, val) in m.iter() {
                    n.Content.push(Node::FromValue(k.clone()));
                    n.Content.push(Node::FromValue(val.clone()));
                }
            }
            serde_yaml::Value::Tagged(t) => {
                let mut inner = Node::FromValue(t.value.clone());
                inner.Tag = t.tag.to_string();
                return inner;
            }
            other => {
                n.Tag = match other {
                    serde_yaml::Value::Null => "!!null",
                    serde_yaml::Value::Bool(_) => "!!bool",
                    serde_yaml::Value::Number(num) => {
                        if num.is_f64() {
                            "!!float"
                        } else {
                            "!!int"
                        }
                    }
                    _ => "!!str",
                }
                .to_string();
                n.Value = scalar_text(other);
            }
        }
        n.raw = v;
        n
    }

    /// Decode decodes the node and stores its data into the value (T is inferred from the call site).
    pub fn Decode<T: DeserializeOwned>(&self) -> Result<T> {
        serde_yaml::from_value::<T>(self.raw.clone()).map_err(|e| anyhow!("yaml: {}", e))
    }

    /// DecodeInto decodes the node into the given value.
    pub fn DecodeInto<T: DeserializeOwned>(&self, v: &mut T) -> Result<()> {
        *v = self.Decode()?;
        Ok(())
    }

    /// IsZero returns whether the node has all of its fields unset.
    pub fn IsZero(&self) -> bool {
        matches!(self.raw, serde_yaml::Value::Null) && self.Value == "null" && self.Content.is_empty()
    }

    pub fn ShortTag(&self) -> String {
        self.Tag.clone()
    }

    pub fn LongTag(&self) -> String {
        self.Tag.replacen("!!", "tag:yaml.org,2002:", 1)
    }

    pub fn Value_(&self) -> &serde_yaml::Value {
        &self.raw
    }
}

/// Unmarshal decodes the first document found within the in byte slice (T is inferred from the call site).
pub fn Unmarshal<T: DeserializeOwned>(data: &[u8]) -> Result<T> {
    serde_yaml::from_slice::<T>(data).map_err(|e| anyhow!("yaml: unmarshal errors: {}", e))
}

/// UnmarshalInto is Unmarshal with an out parameter (Go's yaml.Unmarshal(in, &out)).
pub fn UnmarshalInto<T: DeserializeOwned>(data: &[u8], out: &mut T) -> Result<()> {
    *out = Unmarshal(data)?;
    Ok(())
}

/// UnmarshalStrict is Unmarshal; unknown fields are rejected by types carrying `deny_unknown_fields`.
pub fn UnmarshalStrict<T: DeserializeOwned>(data: &[u8]) -> Result<T> {
    Unmarshal(data)
}

/// Marshal serializes the value provided into a YAML document.
pub fn Marshal<T: serde::Serialize + ?Sized>(v: &T) -> Result<Vec<u8>> {
    Ok(serde_yaml::to_string(v).map_err(|e| anyhow!("yaml: {}", e))?.into_bytes())
}

/// ParseNode parses a YAML document into a Node (equivalent of Unmarshal into a yaml.Node).
pub fn ParseNode(data: &[u8]) -> Result<Node> {
    let v: serde_yaml::Value = serde_yaml::from_slice(data).map_err(|e| anyhow!("yaml: {}", e))?;
    let mut doc = Node::FromValue(v.clone());
    doc.Line = 1;
    doc.Column = 1;
    Ok(doc)
}
