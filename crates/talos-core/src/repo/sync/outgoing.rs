use super::*;

impl TalosRepo {
    /// Validate layout bytes for a content key and return the logical size and referenced chunks.
    ///
    /// Each chunk appears once, in first-reference order. The bytes need not be stored locally.
    /// Success does not prove that any referenced chunk exists.
    pub fn inspect_outgoing_layout(
        content: &Hash,
        raw: &[u8],
        size: Option<u64>,
    ) -> Result<(u64, Vec<Hash>)> {
        let layout: Layout = serde_json::from_slice(raw)?;
        if layout.content_hash != *content {
            return Err(TalosError::ContentHashMismatch {
                expected: content.to_hex(),
                actual: layout.content_hash.to_hex(),
            });
        }
        if size.is_some_and(|size| size != layout.size_bytes) {
            return Err(TalosError::InvalidOperation(format!(
                "layout for {content} has an unexpected logical size"
            )));
        }
        layout.validate()?;
        let mut seen = HashSet::new();
        let mut chunks = layout.referenced_chunks();
        chunks.retain(|chunk| seen.insert(*chunk));
        Ok((layout.size_bytes, chunks))
    }
}
