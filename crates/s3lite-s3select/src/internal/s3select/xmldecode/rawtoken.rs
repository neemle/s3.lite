//! `Decoder.rawToken` of encoding/xml: one token from the byte stream, without the element stack checks.
use super::decoder::{Attr, Decoder, EndElement, Name, StartElement, Token, XmlErr};

type Raw = Result<Token, XmlErr>;

impl<'a> Decoder<'a> {
    fn fail(&mut self, message: &str) -> XmlErr {
        let error = self.syntax_error(message);
        self.err = Some(error.clone());
        error
    }

    fn pending(&self) -> XmlErr {
        self.err.clone().unwrap_or(XmlErr::Eof)
    }

    pub(super) fn raw_token(&mut self) -> Raw {
        if let Some(error) = &self.err {
            return Err(error.clone());
        }
        if self.need_close {
            // the last element read was self-closing and only its start was returned
            self.need_close = false;
            return Ok(Token::EndElement(EndElement { name: self.to_close.clone() }));
        }
        let byte = self.getc().ok_or_else(|| self.pending())?;
        if byte != b'<' {
            self.ungetc(byte);
            return match self.text(-1, false) {
                Some(data) => Ok(Token::CharData(data)),
                None => Err(self.pending()),
            };
        }
        let byte = self.mustgetc().ok_or_else(|| self.pending())?;
        match byte {
            b'/' => self.end_tag(),
            b'?' => self.proc_inst(),
            b'!' => self.bang(),
            _ => {
                self.ungetc(byte);
                self.start_tag()
            }
        }
    }

    // </name>
    fn end_tag(&mut self) -> Raw {
        let name = match self.nsname() {
            Some(n) => n,
            None if self.err.is_none() => return Err(self.fail("expected element name after </")),
            None => return Err(self.pending()),
        };
        self.space();
        let byte = self.mustgetc().ok_or_else(|| self.pending())?;
        if byte != b'>' {
            return Err(self.fail(&format!("invalid characters between </{} and >", name.local)));
        }
        Ok(Token::EndElement(EndElement { name: name }))
    }

    // <?target data?>
    fn proc_inst(&mut self) -> Raw {
        let target = match self.name() {
            Some(text) => text,
            None if self.err.is_none() => return Err(self.fail("expected target name after <?")),
            None => return Err(self.pending()),
        };
        self.space();
        self.buf.clear();
        let mut b0 = 0u8;
        loop {
            let byte = self.mustgetc().ok_or_else(|| self.pending())?;
            self.buf.push(byte);
            if b0 == b'?' && byte == b'>' {
                break;
            }
            b0 = byte;
        }
        let data = self.buf[..self.buf.len() - 2].to_vec();
        if target == "xml" {
            self.check_xml_decl(&String::from_utf8_lossy(&data))?;
        }
        Ok(Token::ProcInst(target, data))
    }

    // the version must be 1.0 and the encoding utf-8 (no CharsetReader)
    fn check_xml_decl(&mut self, content: &str) -> Result<(), XmlErr> {
        let ver = proc_inst_param("version", content);
        if !ver.is_empty() && ver != "1.0" {
            let error = XmlErr::Other(format!("xml: unsupported version {}; only version 1.0 is supported", super::numparse::quote(&ver)));
            self.err = Some(error.clone());
            return Err(error);
        }
        let enc = proc_inst_param("encoding", content);
        if !enc.is_empty() && !enc.eq_ignore_ascii_case("utf-8") {
            let error = XmlErr::Other(format!("xml: encoding {} declared but Decoder.CharsetReader is nil", super::numparse::quote(&enc)));
            self.err = Some(error.clone());
            return Err(error);
        }
        Ok(())
    }

    // <!-- comment -->, <![CDATA[ ... ]]> or a directive
    fn bang(&mut self) -> Raw {
        let byte = self.mustgetc().ok_or_else(|| self.pending())?;
        match byte {
            b'-' => self.comment(),
            b'[' => self.cdata(),
            _ => self.directive(byte),
        }
    }

    fn comment(&mut self) -> Raw {
        let byte = self.mustgetc().ok_or_else(|| self.pending())?;
        if byte != b'-' {
            return Err(self.fail("invalid sequence <!- not part of <!--"));
        }
        self.buf.clear();
        let (mut b0, mut b1) = (0u8, 0u8);
        loop {
            let byte = self.mustgetc().ok_or_else(|| self.pending())?;
            self.buf.push(byte);
            let dashes = b0 == b'-' && b1 == b'-';
            if dashes && byte != b'>' {
                return Err(self.fail("invalid sequence \"--\" not allowed in comments"));
            }
            if dashes {
                break;
            }
            (b0, b1) = (b1, byte);
        }
        Ok(Token::Comment(self.buf[..self.buf.len() - 3].to_vec()))
    }

    fn cdata(&mut self) -> Raw {
        for want in b"CDATA[" {
            let byte = self.mustgetc().ok_or_else(|| self.pending())?;
            if byte != *want {
                return Err(self.fail("invalid <![ sequence"));
            }
        }
        match self.text(-1, true) {
            Some(data) => Ok(Token::CharData(data)),
            None => Err(self.pending()),
        }
    }

    // <!DOCTYPE ...>, <!ENTITY ...>: accumulated for the caller; quoted angle brackets do not count for nesting
    fn directive(&mut self, first: u8) -> Raw {
        self.buf.clear();
        self.buf.push(first);
        let (mut inquote, mut depth) = (0u8, 0i32);
        loop {
            let mut byte = self.mustgetc().ok_or_else(|| self.pending())?;
            if inquote == 0 && byte == b'>' && depth == 0 {
                break;
            }
            loop {
                self.buf.push(byte);
                match self.directive_byte(byte, &mut inquote, &mut depth)? {
                    Some(next) => byte = next,
                    None => break,
                }
            }
        }
        Ok(Token::Directive(self.buf.clone()))
    }

    // one byte of a directive body; Some(b) asks for `b` to be handled again (the "<!--" lookahead failed)
    fn directive_byte(&mut self, byte: u8, inquote: &mut u8, depth: &mut i32) -> Result<Option<u8>, XmlErr> {
        if byte == *inquote {
            *inquote = 0;
        } else if *inquote != 0 {
        } else if byte == b'\'' || byte == b'"' {
            *inquote = byte;
        } else if byte == b'>' {
            *depth -= 1;
        } else if byte == b'<' {
            return self.directive_lt(depth);
        }
        Ok(None)
    }

    fn directive_lt(&mut self, depth: &mut i32) -> Result<Option<u8>, XmlErr> {
        for (i, want) in b"!--".iter().enumerate() {
            let byte = self.mustgetc().ok_or_else(|| self.pending())?;
            if byte != *want {
                self.buf.extend_from_slice(&b"!--"[..i]);
                *depth += 1;
                return Ok(Some(byte));
            }
        }
        // remove the '<' that was written, skip to the end of the comment and leave a space in its place
        self.buf.pop();
        let (mut b0, mut b1) = (0u8, 0u8);
        loop {
            let byte = self.mustgetc().ok_or_else(|| self.pending())?;
            if b0 == b'-' && b1 == b'-' && byte == b'>' {
                break;
            }
            (b0, b1) = (b1, byte);
        }
        self.buf.push(b' ');
        Ok(None)
    }

    // <name attr="v" ...> or <name/>
    fn start_tag(&mut self) -> Raw {
        let name = match self.nsname() {
            Some(n) => n,
            None if self.err.is_none() => return Err(self.fail("expected element name after <")),
            None => return Err(self.pending()),
        };
        let mut attr = Vec::new();
        loop {
            self.space();
            let byte = self.mustgetc().ok_or_else(|| self.pending())?;
            if byte == b'/' {
                return self.empty_tag_end(name, attr);
            }
            if byte == b'>' {
                break;
            }
            self.ungetc(byte);
            attr.push(self.attribute()?);
        }
        Ok(Token::StartElement(StartElement { name: name, attr: attr }))
    }

    fn empty_tag_end(&mut self, name: Name, attribute: Vec<Attr>) -> Raw {
        let byte = self.mustgetc().ok_or_else(|| self.pending())?;
        if byte != b'>' {
            return Err(self.fail("expected /> in element"));
        }
        self.need_close = true;
        self.to_close = name.clone();
        Ok(Token::StartElement(StartElement { name: name, attr: attribute }))
    }

    fn attribute(&mut self) -> Result<Attr, XmlErr> {
        let name = match self.nsname() {
            Some(n) => n,
            None if self.err.is_none() => return Err(self.fail("expected attribute name in element")),
            None => return Err(self.pending()),
        };
        self.space();
        let byte = self.mustgetc().ok_or_else(|| self.pending())?;
        if byte != b'=' {
            return Err(self.fail("attribute name without = in element"));
        }
        self.space();
        let value = self.attrval()?;
        Ok(Attr { name: name, value: String::from_utf8_lossy(&value).into_owned() })
    }

    fn attrval(&mut self) -> Result<Vec<u8>, XmlErr> {
        let byte = self.mustgetc().ok_or_else(|| self.pending())?;
        if byte == b'"' || byte == b'\'' {
            return self.text(byte as i32, false).ok_or_else(|| self.pending());
        }
        Err(self.fail("unquoted or missing attribute value in element"))
    }
}

/// procInst parses the `param="..."` or `param='...'` value out of s, "" if not found. (the reference slices the
/// bytes of the string where they are, characters cut in two included.)
fn proc_inst_param(parameter: &str, text: &str) -> String {
    let parameter = format!("{parameter}=").into_bytes();
    let bytes = text.as_bytes();
    let lenp = parameter.len();
    let mut i = 0usize;
    let mut sep = 0u8;
    while i < bytes.len() {
        let sub = &bytes[i..];
        let k = match sub.windows(lenp).position(|window| window == parameter.as_slice()) {
            Some(k) if lenp + k < sub.len() => k,
            _ => return String::new(),
        };
        i += lenp + k + 1;
        let byte = sub[lenp + k];
        if byte == b'\'' || byte == b'"' {
            sep = byte;
            break;
        }
    }
    if sep == 0 {
        return String::new();
    }
    match bytes[i..].iter().position(|&byte| byte == sep) {
        Some(j) => String::from_utf8_lossy(&bytes[i..i + j]).into_owned(),
        None => String::new(),
    }
}
