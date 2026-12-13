//! A MessagePack reader that keeps what a comparison needs: the order of map entries and the kind of every value.

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Nil,
    Bool(bool),
    Int(i128),
    Float(f64),
    Str(Vec<u8>),
    Bin(Vec<u8>),
    Ext,
    List(Vec<Value>),
    Map(Vec<(Value, Value)>),
}

impl Value {
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.entries().iter().find(|(name, _)| name.bytes() == Some(key.as_bytes())).map(|(_, value)| value)
    }

    pub fn entries(&self) -> &[(Value, Value)] {
        match self {
            Value::Map(entries) => entries,
            _ => &[],
        }
    }

    pub fn items(&self) -> &[Value] {
        match self {
            Value::List(items) => items,
            _ => &[],
        }
    }

    pub fn bytes(&self) -> Option<&[u8]> {
        match self {
            Value::Str(bytes) | Value::Bin(bytes) => Some(bytes),
            _ => None,
        }
    }

    pub fn int(&self) -> Option<i128> {
        match self {
            Value::Int(number) => Some(*number),
            _ => None,
        }
    }

    /// the name a map key has in the reports
    pub fn name(&self) -> String {
        match self {
            Value::Int(number) => number.to_string(),
            other => other.bytes().map_or_else(|| format!("{other:?}"), |b| String::from_utf8_lossy(b).into_owned()),
        }
    }

    /// false for what the original leaves unset: nothing, false, zero and the empty value
    pub fn is_set(&self) -> bool {
        match self {
            Value::Nil => false,
            Value::Bool(value) => *value,
            Value::Int(number) => *number != 0,
            Value::Float(number) => *number != 0.0,
            Value::Str(bytes) | Value::Bin(bytes) => !bytes.is_empty(),
            Value::List(items) => !items.is_empty(),
            Value::Map(entries) => !entries.is_empty(),
            Value::Ext => true,
        }
    }
}

pub struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8], at: usize) -> Self {
        Self { data, at }
    }

    pub fn position(&self) -> usize {
        self.at
    }

    pub fn take(&mut self, count: usize) -> Result<&'a [u8], String> {
        let end = self.at.checked_add(count).filter(|end| *end <= self.data.len());
        let end = end.ok_or_else(|| format!("MessagePack value cut off at byte {}", self.at))?;
        let taken = &self.data[self.at..end];
        self.at = end;
        Ok(taken)
    }

    /// a big-endian unsigned number of `width` bytes
    fn number(&mut self, width: usize) -> Result<u64, String> {
        Ok(self.take(width)?.iter().fold(0, |sum, byte| (sum << 8) | u64::from(*byte)))
    }

    fn length(&mut self, width: usize) -> Result<usize, String> {
        usize::try_from(self.number(width)?).map_err(|_| "MessagePack length out of range".to_string())
    }

    pub fn value(&mut self) -> Result<Value, String> {
        let code = self.take(1)?[0];
        Ok(match code {
            0x00..=0x7f => Value::Int(i128::from(code)),
            0xe0..=0xff => Value::Int(i128::from(code) - 0x100),
            0x80..=0x8f => self.map(usize::from(code & 0x0f))?,
            0x90..=0x9f => self.list(usize::from(code & 0x0f))?,
            0xa0..=0xbf => Value::Str(self.take(usize::from(code & 0x1f))?.to_vec()),
            0xc0 => Value::Nil,
            0xc2 | 0xc3 => Value::Bool(code == 0xc3),
            0xc4..=0xc6 => Value::Bin(self.sized(1 << (code - 0xc4))?),
            0xd9..=0xdb => Value::Str(self.sized(1 << (code - 0xd9))?),
            0xc7..=0xc9 => {
                let length = self.length(1 << (code - 0xc7))?;
                self.extension(length)?
            }
            0xd4..=0xd8 => self.extension(1 << (code - 0xd4))?,
            0xca => Value::Float(f64::from(f32::from_bits(self.number(4)? as u32))),
            0xcb => Value::Float(f64::from_bits(self.number(8)?)),
            0xcc..=0xcf => Value::Int(i128::from(self.number(1 << (code - 0xcc))?)),
            0xd0..=0xd3 => self.signed(1 << (code - 0xd0))?,
            0xdc | 0xdd => {
                let count = self.length(if code == 0xdc { 2 } else { 4 })?;
                self.list(count)?
            }
            0xde | 0xdf => {
                let count = self.length(if code == 0xde { 2 } else { 4 })?;
                self.map(count)?
            }
            _ => return Err(format!("MessagePack byte {code:02x}")),
        })
    }

    fn sized(&mut self, width: usize) -> Result<Vec<u8>, String> {
        let length = self.length(width)?;
        Ok(self.take(length)?.to_vec())
    }

    fn signed(&mut self, width: usize) -> Result<Value, String> {
        let unused = 64 - 8 * width as u32;
        let raw = self.number(width)?;
        Ok(Value::Int(i128::from(((raw << unused) as i64) >> unused)))
    }

    fn extension(&mut self, length: usize) -> Result<Value, String> {
        self.take(1)?;
        self.take(length)?;
        Ok(Value::Ext)
    }

    fn list(&mut self, count: usize) -> Result<Value, String> {
        let mut items = Vec::new();
        for _ in 0..count {
            items.push(self.value()?);
        }
        Ok(Value::List(items))
    }

    fn map(&mut self, count: usize) -> Result<Value, String> {
        let mut entries = Vec::new();
        for _ in 0..count {
            let key = self.value()?;
            entries.push((key, self.value()?));
        }
        Ok(Value::Map(entries))
    }
}

/// the first value of `data`
pub fn unpack(data: &[u8]) -> Result<Value, String> {
    Reader::new(data, 0).value()
}
