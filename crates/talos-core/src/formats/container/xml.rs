use crate::formats::input::{Budget, Parse, Stop};

const MAX_ATTRIBUTES: usize = 256;
const TIME_CHECK_EVENTS: usize = 4_096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Start {
        name: String,
        attributes: Vec<(String, String)>,
    },
    End {
        name: String,
    },
    Text(String),
}

impl Event {
    pub fn attribute(&self, wanted: &str) -> Option<&str> {
        match self {
            Self::Start { attributes, .. } => attributes
                .iter()
                .find(|(name, _)| name == wanted)
                .map(|(_, value)| value.as_str()),
            _ => None,
        }
    }
}

/// Decode UTF-8 or byte-order-marked UTF-16 text.
pub fn decode(bytes: &[u8]) -> Parse<String> {
    let wide = |unit: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|p| unit([p[0], p[1]]))
            .collect();
        String::from_utf16(&units).map_err(|_| Stop::invalid("the XML text is not valid UTF-16"))
    };
    match bytes {
        [0xff, 0xfe, ..] => wide(u16::from_le_bytes),
        [0xfe, 0xff, ..] => wide(u16::from_be_bytes),
        _ => std::str::from_utf8(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))
            .map(str::to_string)
            .map_err(|_| Stop::invalid("the XML text is not valid UTF-8")),
    }
}

/// Pull parser for plain XML. It refuses document types, so entities never expand.
pub struct Reader<'a> {
    text: &'a str,
    pos: usize,
    open: Vec<String>,
    pending_end: bool,
    events: usize,
    seen_root: bool,
}

impl<'a> Reader<'a> {
    pub fn new(text: &'a str) -> Self {
        Self {
            text,
            pos: 0,
            open: Vec::new(),
            pending_end: false,
            events: 0,
            seen_root: false,
        }
    }

    pub fn depth(&self) -> usize {
        self.open.len()
    }

    /// Return the next event, or `None` after the root element closes.
    pub fn next(&mut self, budget: &Budget) -> Parse<Option<Event>> {
        self.events += 1;
        if self.events % TIME_CHECK_EVENTS == 0 {
            budget.check_time()?;
        }
        if self.pending_end {
            self.pending_end = false;
            let name = self.open.pop().unwrap_or_default();
            return Ok(Some(Event::End { name }));
        }
        loop {
            let rest = &self.text[self.pos..];
            if rest.is_empty() {
                if !self.open.is_empty() || !self.seen_root {
                    return Err(Stop::invalid("the XML document is incomplete"));
                }
                return Ok(None);
            }
            if !rest.starts_with('<') {
                let end = rest.find('<').unwrap_or(rest.len());
                self.pos += end;
                let text = rest[..end].trim();
                if text.is_empty() {
                    continue;
                }
                if self.open.is_empty() {
                    return Err(Stop::invalid("text appears outside the XML root"));
                }
                if text.len() > budget.limits.record_bytes {
                    return Err(Stop::limit("an XML text record is too long"));
                }
                return Ok(Some(Event::Text(unescape(text)?)));
            }
            if rest.starts_with("<!--") {
                self.skip_past("-->")?;
            } else if rest.starts_with("<?") {
                self.skip_past("?>")?;
            } else if rest.starts_with("<![CDATA[") {
                let start = self.pos + 9;
                self.skip_past("]]>")?;
                return Ok(Some(Event::Text(
                    self.text[start..self.pos - 3].to_string(),
                )));
            } else if rest.starts_with("<!") {
                return Err(Stop::unsupported("XML document types are not supported"));
            } else if rest.starts_with("</") {
                let start = self.pos + 2;
                self.skip_past(">")?;
                let name = self.text[start..self.pos - 1].trim_end();
                return match self.open.pop() {
                    Some(open) if open == name => Ok(Some(Event::End { name: open })),
                    _ => Err(Stop::invalid("XML elements are not nested correctly")),
                };
            } else {
                return self.start_tag(budget).map(Some);
            }
        }
    }

    fn skip_past(&mut self, marker: &str) -> Parse<()> {
        let end = self.text[self.pos..].find(marker);
        let end = end.ok_or_else(|| Stop::invalid("the XML document is incomplete"))?;
        self.pos += end + marker.len();
        Ok(())
    }

    fn start_tag(&mut self, budget: &Budget) -> Parse<Event> {
        let malformed = || Stop::invalid("an XML tag is malformed");
        if self.open.is_empty() && self.seen_root {
            return Err(Stop::invalid("the XML document has several roots"));
        }
        if self.open.len() >= budget.limits.nesting {
            return Err(Stop::limit("the XML document is nested too deeply"));
        }
        let start = self.pos + 1;
        let end = tag_end(&self.text.as_bytes()[start..], budget.limits.record_bytes)?;
        let body = &self.text[start..start + end];
        self.pos = start + end + 1;
        let (body, closed) = match body.strip_suffix('/') {
            Some(body) => (body, true),
            None => (body, false),
        };
        let split = body.find(char::is_whitespace).unwrap_or(body.len());
        let (name, mut rest) = body.split_at(split);
        if name.is_empty() || name.contains(['<', '=', '"', '\'']) {
            return Err(malformed());
        }
        let mut attributes = Vec::new();
        loop {
            rest = rest.trim_start();
            if rest.is_empty() {
                break;
            }
            if attributes.len() == MAX_ATTRIBUTES {
                return Err(Stop::limit("an XML tag has too many attributes"));
            }
            let (key, value) = rest.split_once('=').ok_or_else(malformed)?;
            let value = value.trim_start();
            let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''));
            let quote = quote.ok_or_else(malformed)?;
            let (value, tail) = value[1..].split_once(quote).ok_or_else(malformed)?;
            attributes.push((key.trim().to_string(), unescape(value)?));
            rest = tail;
        }
        self.seen_root = true;
        self.pending_end = closed;
        self.open.push(name.to_string());
        Ok(Event::Start {
            name: name.to_string(),
            attributes,
        })
    }
}

fn tag_end(bytes: &[u8], limit: usize) -> Parse<usize> {
    let mut quote = None;
    for (at, byte) in bytes.iter().enumerate().take(limit) {
        match (quote, byte) {
            (Some(open), _) if open == *byte => quote = None,
            (Some(_), _) => {}
            (None, b'"' | b'\'') => quote = Some(*byte),
            (None, b'>') => return Ok(at),
            _ => {}
        }
    }
    if bytes.len() >= limit {
        return Err(Stop::limit("an XML tag is too long"));
    }
    Err(Stop::invalid("the XML document is incomplete"))
}

fn unescape(text: &str) -> Parse<String> {
    if !text.contains('&') {
        return Ok(text.to_string());
    }
    let mut output = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        output.push_str(&rest[..at]);
        let (entity, tail) = rest[at + 1..]
            .split_once(';')
            .ok_or_else(|| Stop::invalid("an XML entity is malformed"))?;
        let number = |digits, radix| u32::from_str_radix(digits, radix).ok();
        let character = match entity {
            "lt" => Some('<'),
            "gt" => Some('>'),
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => entity
                .strip_prefix("#x")
                .and_then(|digits| number(digits, 16))
                .or_else(|| {
                    entity
                        .strip_prefix('#')
                        .and_then(|digits| number(digits, 10))
                })
                .and_then(char::from_u32),
        };
        output.push(character.ok_or_else(|| Stop::invalid("an XML entity is not defined"))?);
        rest = tail;
    }
    output.push_str(rest);
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats::input::Limits;

    fn events(text: &str) -> Parse<Vec<Event>> {
        let limits = Limits::default();
        let budget = Budget::new(&limits);
        let mut reader = Reader::new(text);
        let mut events = Vec::new();
        while let Some(event) = reader.next(&budget)? {
            events.push(event);
        }
        Ok(events)
    }

    #[test]
    fn reads_attributes_text_and_empty_elements() {
        let found = events("<?xml version='1.0'?><!-- <x> --><a n=\"1 &gt; 0\"><b/>t&#65;</a>\n");
        let found = found.unwrap();
        assert_eq!(found.len(), 5);
        assert_eq!(found[0].attribute("n"), Some("1 > 0"));
        assert_eq!(found[2], Event::End { name: "b".into() });
        assert_eq!(found[3], Event::Text("tA".into()));
    }

    #[test]
    fn refuses_document_types_depth_and_damage() {
        let entity = "<!DOCTYPE a [<!ENTITY x SYSTEM 'file:///etc/passwd'>]><a>&x;</a>";
        assert!(matches!(events(entity), Err(Stop::Unsupported(_))));
        assert!(matches!(events(&"<a>".repeat(65)), Err(Stop::Limit(_))));
        for text in [
            "",
            "<a>",
            "<a></b>",
            "<a b></a>",
            "<a>&x;</a>",
            "<a/><b/>",
            "<a",
        ] {
            assert!(matches!(events(text), Err(Stop::Invalid(_))), "{text}");
        }
    }
}
