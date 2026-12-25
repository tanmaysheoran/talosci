use crate::formats::input::{Budget, Parse, Stop};

const TIME_CHECK_RECORDS: usize = 4_096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Token<'a> {
    Word(&'a str),
    Id(u64),
    Text(&'a str),
    Resource(&'a str),
    Other(u8),
}

/// Record splitter for ISO 10303-21 clear text. String contents stay opaque.
pub struct Lexer<'a> {
    bytes: &'a [u8],
    pos: usize,
    records: usize,
}

impl<'a> Lexer<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            pos: 0,
            records: 0,
        }
    }

    /// Fill `tokens` with the next record, without its semicolon. False means end of input.
    pub fn record(&mut self, tokens: &mut Vec<Token<'a>>, budget: &Budget) -> Parse<bool> {
        self.records += 1;
        if self.records % TIME_CHECK_RECORDS == 0 {
            budget.check_time()?;
        }
        tokens.clear();
        let start = self.pos;
        while let Some(token) = self.token(budget.limits.record_bytes)? {
            if token == Token::Other(b';') {
                return Ok(true);
            }
            tokens.push(token);
            if self.pos - start > budget.limits.record_bytes.saturating_mul(16) {
                return Err(Stop::limit("a STEP record is too long"));
            }
        }
        if tokens.is_empty() {
            return Ok(false);
        }
        Err(Stop::invalid("the last STEP record is incomplete"))
    }

    fn token(&mut self, limit: usize) -> Parse<Option<Token<'a>>> {
        self.skip_blank()?;
        let Some(&first) = self.bytes.get(self.pos) else {
            return Ok(None);
        };
        let start = self.pos;
        self.pos += 1;
        Ok(Some(match first {
            b'\'' => loop {
                self.pos += self.offset_of(b'\'', limit)? + 1;
                if self.bytes.get(self.pos) != Some(&b'\'') {
                    let text = self.text(start + 1, self.pos - 1);
                    break Token::Text(text.unwrap_or("\u{fffd}"));
                }
                self.pos += 1;
            },
            b'<' => {
                self.pos += self.offset_of(b'>', limit)? + 1;
                Token::Resource(self.text(start + 1, self.pos - 1)?)
            }
            b'#' => {
                self.advance(|byte| byte.is_ascii_digit());
                match self.text(start + 1, self.pos)?.parse() {
                    Ok(id) => Token::Id(id),
                    Err(_) => Token::Other(first),
                }
            }
            b'A'..=b'Z' | b'a'..=b'z' | b'_' | b'!' => {
                self.advance(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'));
                Token::Word(self.text(start, self.pos)?)
            }
            other => Token::Other(other),
        }))
    }

    fn advance(&mut self, keep: impl Fn(u8) -> bool) {
        let rest = &self.bytes[self.pos..];
        let end = rest.iter().position(|byte| !keep(*byte));
        self.pos += end.unwrap_or(rest.len());
    }

    fn skip_blank(&mut self) -> Parse<()> {
        loop {
            self.advance(|byte| byte.is_ascii_whitespace());
            if !self.bytes[self.pos..].starts_with(b"/*") {
                return Ok(());
            }
            let end = crate::formats::input::find(&self.bytes[self.pos..], b"*/");
            self.pos += end.ok_or_else(|| Stop::invalid("a STEP comment is not closed"))? + 2;
        }
    }

    fn offset_of(&self, wanted: u8, limit: usize) -> Parse<usize> {
        let rest = &self.bytes[self.pos..];
        let window = &rest[..rest.len().min(limit)];
        match window.iter().position(|byte| *byte == wanted) {
            Some(at) => Ok(at),
            None if window.len() < rest.len() => Err(Stop::limit("a STEP string is too long")),
            None => Err(Stop::invalid("a STEP string is not closed")),
        }
    }

    fn text(&self, start: usize, end: usize) -> Parse<&'a str> {
        std::str::from_utf8(&self.bytes[start..end])
            .map_err(|_| Stop::invalid("a STEP record has invalid text"))
    }
}

/// Decode the string escapes defined by ISO 10303-21.
pub fn decode_text(raw: &str) -> String {
    let mut output = String::new();
    let mut rest = raw;
    while let Some(first) = rest.chars().next() {
        if let Some(tail) = rest.strip_prefix("''") {
            output.push('\'');
            rest = tail;
        } else if let Some(tail) = rest.strip_prefix("\\\\") {
            output.push('\\');
            rest = tail;
        } else if let Some((text, tail)) = wide(rest, "\\X2\\", 4) {
            output.push_str(&text);
            rest = tail;
        } else if let Some((text, tail)) = wide(rest, "\\X4\\", 8) {
            output.push_str(&text);
            rest = tail;
        } else if let Some((value, tail)) = rest.strip_prefix("\\X\\").and_then(hex_byte) {
            output.push(char::from(value));
            rest = tail;
        } else if let Some(shifted) = rest
            .strip_prefix("\\S\\")
            .and_then(|tail| tail.chars().next().filter(char::is_ascii))
        {
            output.push(char::from(shifted as u8 | 0x80));
            rest = &rest[4..];
        } else {
            output.push(first);
            rest = &rest[first.len_utf8()..];
        }
    }
    output
}

fn hex_byte(text: &str) -> Option<(u8, &str)> {
    let value = u8::from_str_radix(text.get(..2)?, 16).ok()?;
    Some((value, &text[2..]))
}

fn wide<'a>(text: &'a str, marker: &str, digits: usize) -> Option<(String, &'a str)> {
    let (body, tail) = text.strip_prefix(marker)?.split_once("\\X0\\")?;
    if !body.is_ascii() || body.len() % digits != 0 {
        return None;
    }
    let values: Option<Vec<u32>> = body
        .as_bytes()
        .chunks(digits)
        .map(|chunk| u32::from_str_radix(std::str::from_utf8(chunk).ok()?, 16).ok())
        .collect();
    let values = values?;
    let text = if digits == 4 {
        let units: Vec<u16> = values.iter().map(|value| *value as u16).collect();
        String::from_utf16_lossy(&units)
    } else {
        let decode = |value: &u32| char::from_u32(*value).unwrap_or('\u{fffd}');
        values.iter().map(decode).collect()
    };
    Some((text, tail))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats::input::Limits;

    #[test]
    fn strings_hide_identifiers_and_delimiters() {
        let limits = Limits::default();
        let budget = Budget::new(&limits);
        let mut lexer = Lexer::new(b"/* #9; */ #1 = NAME('it''s; #42', #7);\r\n");
        let mut tokens = Vec::new();
        assert!(lexer.record(&mut tokens, &budget).unwrap());
        assert_eq!(tokens[0], Token::Id(1));
        assert_eq!(tokens[2], Token::Word("NAME"));
        assert_eq!(tokens[4], Token::Text("it''s; #42"));
        assert_eq!(tokens[6], Token::Id(7));
        assert!(!lexer.record(&mut tokens, &budget).unwrap());
        assert!(Lexer::new(b"#1=A('x").record(&mut tokens, &budget).is_err());
        assert!(Lexer::new(b"#1=A()").record(&mut tokens, &budget).is_err());
    }

    #[test]
    fn text_escapes_follow_the_exchange_standard() {
        assert_eq!(decode_text("it''s"), "it's");
        assert_eq!(decode_text("\\X2\\00E900DF\\X0\\ \\X\\E9"), "éß é");
        assert_eq!(decode_text("\\X4\\0001F600\\X0\\"), "😀");
        assert_eq!(decode_text("\\S\\i \\\\ \\X2\\zz"), "é \\ \\X2\\zz");
    }
}
