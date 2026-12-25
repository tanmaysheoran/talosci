pub(super) struct Lexer<'a> {
    pub(super) rest: &'a str,
}

impl<'a> Lexer<'a> {
    pub(super) fn word(&mut self) -> Result<Option<&'a str>, String> {
        self.skip()?;
        let raw = self.rest.as_bytes();
        let Some(&first) = raw.first() else {
            return Ok(None);
        };
        let end = match first {
            b';' => 1,
            b'"' => {
                let mut escaped = false;
                raw.iter()
                    .enumerate()
                    .skip(1)
                    .find_map(|(i, &byte)| {
                        if byte == b'"' && !escaped {
                            return Some(i + 1);
                        }
                        escaped = byte == b'\\' && !escaped;
                        None
                    })
                    .ok_or("unterminated Maya string")?
            }
            _ => raw
                .iter()
                .position(|b| b.is_ascii_whitespace() || matches!(b, b';' | b'"'))
                .unwrap_or(raw.len()),
        };
        let (word, rest) = self.rest.split_at(end);
        self.rest = rest;
        Ok(Some(word))
    }

    fn skip(&mut self) -> Result<(), String> {
        loop {
            self.rest = self
                .rest
                .trim_start_matches(|c: char| c.is_ascii_whitespace());
            if self.rest.starts_with("//") {
                self.rest = self.rest.find('\n').map_or("", |index| &self.rest[index..]);
            } else if let Some(comment) = self.rest.strip_prefix("/*") {
                self.rest = comment
                    .split_once("*/")
                    .ok_or("unterminated Maya comment")?
                    .1;
            } else {
                return Ok(());
            }
        }
    }
}

pub(super) fn value(word: &str) -> &str {
    word.strip_prefix('"')
        .and_then(|inner| inner.strip_suffix('"'))
        .unwrap_or(word)
}

pub(super) fn flag<'a>(words: &[&'a str], short: &str, long: &str) -> Option<&'a str> {
    let index = words
        .iter()
        .position(|word| *word == short || *word == long)?;
    words.get(index + 1).copied().map(value)
}

pub(super) fn connection<'a>(mut args: &[&'a str]) -> Result<(&'a str, &'a str), String> {
    let mut endpoints = [""; 2];
    let mut count = 0;
    while let [word, rest @ ..] = args {
        args = match *word {
            "-na" | "-nextAvailable" | "-f" | "-force" => rest,
            "-l" | "-lock" | "-rd" | "-referenceDest" => {
                rest.get(1..).ok_or("missing Maya connection flag value")?
            }
            _ if count < 2 && value(word).contains('.') => {
                endpoints[count] = value(word);
                count += 1;
                rest
            }
            _ => return Err("malformed Maya connection".into()),
        };
    }
    if count != 2 {
        return Err("incomplete Maya connection".into());
    }
    Ok((endpoints[0], endpoints[1]))
}
