use super::*;

pub(super) fn note_cells(note: Option<&str>) -> Result<Option<usize>> {
    let mut pairs = note.unwrap_or("").split_ascii_whitespace();
    while let Some(word) = pairs.next() {
        if let Some(after) = word.strip_prefix("nCells:") {
            let value = if after.is_empty() {
                pairs.next().unwrap_or("")
            } else {
                after
            };
            return Ok(Some(value.trim_end_matches([',', ';']).parse().map_err(
                |_| bad(format!("invalid nCells note value {value:?}")),
            )?));
        }
    }
    Ok(None)
}

pub(super) fn labels(path: &Path, object: &str) -> Result<(Words, Option<usize>)> {
    let map = mmap(path)?;
    let parse = || {
        let mut tokens = Tokens::new(&map);
        let header = binary_header(&mut tokens, object, &["labelList", "labelIOList"])?;
        let n_cells = note_cells(header.note)?;
        let count = tokens.open_list()?;
        let data = take_binary(&mut tokens, count, 4)?;
        tokens.binary_end()?;
        Ok((byte_range(&map, data), n_cells))
    };
    let (range, n_cells) = parse().map_err(|error| path_error(path, error))?;
    Ok((Words { map, range }, n_cells))
}
