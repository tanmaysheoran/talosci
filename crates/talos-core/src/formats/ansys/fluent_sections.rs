use crate::formats::input::{find, Budget, Parse, Stop};

const BINARY_END: &[u8] = b"End of Binary Section";
const TIME_CHECK_SECTIONS: usize = 1_024;

/// One parenthesized Fluent record with its header and undecoded body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Section<'a> {
    pub index: u64,
    /// Contents of the first list or string after the index, or the bare value.
    pub header: &'a [u8],
    /// Everything after the header, still in source form.
    pub body: &'a [u8],
}

impl<'a> Section<'a> {
    /// Hexadecimal header fields, as used by mesh sections.
    pub fn hex_fields(&self) -> Option<Vec<u64>> {
        self.fields(16)
    }

    /// Decimal header fields, as used by data sections.
    pub fn decimal_fields(&self) -> Option<Vec<u64>> {
        self.fields(10)
    }

    fn fields(&self, radix: u32) -> Option<Vec<u64>> {
        let words = std::str::from_utf8(self.header)
            .ok()?
            .split_ascii_whitespace();
        words
            .map(|word| u64::from_str_radix(word, radix).ok())
            .collect()
    }

    pub fn is_binary(&self) -> bool {
        is_binary(self.index)
    }
}

fn is_binary(index: u64) -> bool {
    (2_000..4_000).contains(&index)
}

pub struct Sections<'a> {
    bytes: &'a [u8],
    pos: usize,
    count: usize,
}

impl<'a> Sections<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            pos: 0,
            count: 0,
        }
    }

    pub fn next(&mut self, budget: &Budget) -> Parse<Option<Section<'a>>> {
        self.count += 1;
        if self.count % TIME_CHECK_SECTIONS == 0 {
            budget.check_time()?;
        }
        self.skip_blank();
        let malformed = || Stop::invalid("a Fluent section is malformed");
        match self.bytes.get(self.pos) {
            None => return Ok(None),
            Some(b'(') => self.pos += 1,
            Some(_) => return Err(malformed()),
        }
        self.skip_blank();
        let digits = self.bytes[self.pos..].iter();
        let digits = digits.take_while(|byte| byte.is_ascii_digit()).count();
        let index = std::str::from_utf8(&self.bytes[self.pos..self.pos + digits]);
        let index = index
            .ok()
            .and_then(|text| text.parse().ok())
            .ok_or_else(malformed)?;
        self.pos += digits;
        self.skip_blank();
        let start = self.pos;
        let header = match self.bytes.get(start) {
            Some(b'(' | b'"') => {
                self.pos = value_end(self.bytes, start, budget.limits.nesting)?;
                &self.bytes[start + 1..self.pos - 1]
            }
            Some(_) => {
                let rest = &self.bytes[start..];
                let end = rest
                    .iter()
                    .position(|byte| *byte == b')')
                    .ok_or_else(malformed)?;
                self.pos += end;
                rest[..end].trim_ascii()
            }
            None => return Err(malformed()),
        };
        let start = self.pos;
        let body = if is_binary(index) {
            self.binary_body(index)?
        } else {
            loop {
                self.skip_blank();
                match self.bytes.get(self.pos) {
                    Some(b')') => break,
                    Some(b'(' | b'"') => {
                        self.pos = value_end(self.bytes, self.pos, budget.limits.nesting)?;
                    }
                    Some(_) => self.pos += 1,
                    None => return Err(Stop::invalid("the last Fluent section is incomplete")),
                }
            }
            self.pos += 1;
            &self.bytes[start..self.pos - 1]
        };
        Ok(Some(Section {
            index,
            header,
            body,
        }))
    }

    fn skip_blank(&mut self) {
        let rest = &self.bytes[self.pos..];
        let blank = rest.iter().position(|byte| !byte.is_ascii_whitespace());
        self.pos += blank.unwrap_or(rest.len());
    }

    fn binary_body(&mut self, index: u64) -> Parse<&'a [u8]> {
        let start = self.pos;
        loop {
            let rest = &self.bytes[self.pos..];
            let end = find(rest, BINARY_END);
            let end = end.ok_or_else(|| Stop::invalid("a binary Fluent section has no end"))?;
            let stop = self.pos + end;
            self.pos = stop + BINARY_END.len();
            let tail = self.bytes[self.pos..].trim_ascii_start();
            let tail = tail.strip_prefix(index.to_string().as_bytes());
            if let Some(tail) = tail.and_then(|tail| tail.strip_prefix(b")")) {
                self.pos = self.bytes.len() - tail.len();
                return Ok(&self.bytes[start..stop]);
            }
        }
    }
}

fn value_end(bytes: &[u8], start: usize, nesting: usize) -> Parse<usize> {
    let mut depth = 0;
    let mut quoted = false;
    let mut at = start;
    while let Some(byte) = bytes.get(at) {
        at += 1;
        match byte {
            b'\\' if quoted => at += 1,
            b'"' => {
                quoted = !quoted;
                if !quoted && depth == 0 {
                    return Ok(at);
                }
            }
            _ if quoted => {}
            b'(' => {
                depth += 1;
                if depth > nesting {
                    return Err(Stop::limit("a Fluent section is nested too deeply"));
                }
            }
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Ok(at);
                }
            }
            _ => {}
        }
    }
    Err(Stop::invalid("the last Fluent section is incomplete"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats::input::Limits;

    #[test]
    fn sections_split_text_lists_and_binary_payloads() {
        let limits = Limits::default();
        let budget = Budget::new(&limits);
        let text = b"(0 \"note (\")\r\n(2 3)\n(10 (1 1 a 1 3)(\n1. 2. 3.\n))\n\
            (3010 (1 1 a 1 3)(\0)\"(End of Binary Section   9)\nEnd of Binary Section   3010)\n";
        let mut sections = Sections::new(text);
        let mut next = || sections.next(&budget).unwrap();
        assert_eq!(next().unwrap().header, b"note (");
        assert_eq!(next().unwrap().header, b"3");
        let nodes = next().unwrap();
        assert_eq!(nodes.hex_fields(), Some(vec![1, 1, 10, 1, 3]));
        assert!(nodes.body.starts_with(b"("));
        let binary = next().unwrap();
        assert!(binary.is_binary() && binary.index == 3010);
        assert!(next().is_none());
        for text in ["(10 (1", "(x)", "(2010 (1)(abc", "junk", "(39 (1 a b)("] {
            assert!(Sections::new(text.as_bytes()).next(&budget).is_err());
        }
        let deep = format!("(37 {}", "(".repeat(80));
        let deep = Sections::new(deep.as_bytes()).next(&budget);
        assert!(matches!(deep, Err(Stop::Limit(_))));
    }
}
