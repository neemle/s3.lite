//! The reflection half of `encoding/xml` that the select request needs: `unmarshal` into strings, booleans, unsigned
//! integers and structs (a loop over the child elements), and the `Unmarshaler` hand over (`unmarshalInterface`).
use super::decoder::{Decoder, StartElement, Token, XmlErr};
use anyhow::Result;

// maxUnmarshalDepth of read.go
const MAX_UNMARSHAL_DEPTH: usize = 10000;

impl<'a> Decoder<'a> {
    fn check_depth(&self) -> Result<()> {
        if self.stack_depth() > MAX_UNMARSHAL_DEPTH {
            return Err(anyhow::anyhow!("exceeded max depth"));
        }
        Ok(())
    }

    /// The character data directly inside the element whose start was just read, up to its end element. Child
    /// elements are skipped (there is no field to take them), comments and the like are ignored.
    pub(crate) fn decode_text(&mut self) -> Result<Vec<u8>> {
        self.check_depth()?;
        let mut data = Vec::new();
        loop {
            match self.token()? {
                Token::StartElement(_) => self.skip()?,
                Token::EndElement(_) => return Ok(data),
                Token::CharData(bytes) => data.extend_from_slice(&bytes),
                _ => {}
            }
        }
    }

    /// unmarshal into a Go string.
    pub fn decode_string(&mut self) -> Result<String> {
        let data = self.decode_text()?;
        Ok(String::from_utf8_lossy(&data).into_owned())
    }

    /// unmarshal into a bool: empty is false, anything else goes through strconv.ParseBool of the trimmed text.
    pub(crate) fn decode_bool(&mut self) -> Result<bool> {
        let text = self.decode_string()?;
        if text.is_empty() {
            return Ok(false);
        }
        super::numparse::parse_bool(text.trim())
    }

    /// unmarshal into a uint64: empty is 0, anything else goes through strconv.ParseUint(trimmed, 10, 64).
    pub(crate) fn decode_uint64(&mut self) -> Result<u64> {
        let text = self.decode_string()?;
        if text.is_empty() {
            return Ok(0);
        }
        super::numparse::parse_uint64(text.trim())
    }

    /// unmarshal into a struct: `field` is offered every child start element and returns whether it took it (decoded the
    /// element); the others are skipped (unmarshalPath).
    pub(crate) fn decode_struct<F>(&mut self, mut field: F) -> Result<()>
    where
        F: FnMut(&mut Decoder<'a>, &StartElement) -> Result<bool>,
    {
        self.check_depth()?;
        loop {
            match self.token()? {
                Token::StartElement(se) => self.skip_unless_taken(&mut field, &se)?,
                Token::EndElement(_) => return Ok(()),
                _ => {}
            }
        }
    }

    // offers the child element to `field`; an element it did not take is skipped
    fn skip_unless_taken<F>(&mut self, field: &mut F, se: &StartElement) -> Result<()>
    where
        F: FnMut(&mut Decoder<'a>, &StartElement) -> Result<bool>,
    {
        if !field(self, se)? {
            self.skip()?;
        }
        Ok(())
    }

    /// unmarshalInterface: runs an `Unmarshaler.UnmarshalXML` for the element whose start was just read. The decoder
    /// reports io.EOF once the element's end tag is consumed, and the method has to have consumed all of it.
    pub(crate) fn unmarshal_interface<F>(&mut self, f: F) -> Result<()>
    where
        F: FnOnce(&mut Decoder<'a>) -> Result<()>,
    {
        self.push_eof();
        if let Err(error) = f(self) {
            self.pop_eof();
            return Err(error);
        }
        if !self.pop_eof() {
            return Err(anyhow::anyhow!("xml: UnmarshalXML did not consume entire element"));
        }
        Ok(())
    }

    /// Decode: the first start element of the document, as `unmarshal` finds it when no start element is given.
    pub(crate) fn first_start(&mut self) -> Result<StartElement, XmlErr> {
        loop {
            if let Token::StartElement(se) = self.token()? {
                return Ok(se);
            }
        }
    }
}
