use std::path::Path;

#[cfg(unix)]
use std::fs::File;
#[cfg(unix)]
use std::io::{self, Seek, SeekFrom, Write};

use crate::cas::polymesh_delta::PolyMeshDecoder;
#[cfg(unix)]
use crate::cas::polymesh_delta::{decode_raw_to, write_atomic};
#[cfg(unix)]
use crate::cas::LayoutBody;
use crate::cas::{FsChunkStore, Layout};
use crate::mesh::decode_layout_to_file_with_cache;
use crate::Result;

pub(super) fn decode_prepared_file(
    layout: &Layout,
    source: &FsChunkStore,
    dest: &Path,
    decoder: &mut PolyMeshDecoder,
) -> Result<()> {
    #[cfg(unix)]
    if let LayoutBody::RawCdc { chunks } = &layout.body {
        return write_atomic(dest, |tmp| {
            let mut out = SparseFile {
                file: tmp.as_file_mut(),
                end: 0,
                written_end: 0,
            };
            decode_raw_to(layout, chunks, source, &mut out)?;
            out.flush()?;
            Ok(())
        });
    }
    decode_layout_to_file_with_cache(layout, source, dest, decoder)
}

#[cfg(unix)]
const BLOCK: usize = 16 * 1024;
#[cfg(unix)]
static ZERO_BLOCK: [u8; BLOCK] = [0; BLOCK];

#[cfg(unix)]
struct SparseFile<'a> {
    file: &'a mut File,
    end: u64,
    written_end: u64,
}

#[cfg(unix)]
fn is_zero(block: &[u8]) -> bool {
    block.first_chunk::<8>().is_none_or(|head| *head == [0; 8])
        && block == &ZERO_BLOCK[..block.len()]
}

#[cfg(unix)]
impl Write for SparseFile<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let misalignment = (self.end % BLOCK as u64) as usize;
        let prefix_len = ((BLOCK - misalignment) % BLOCK).min(bytes.len());
        let (prefix, aligned) = bytes.split_at(prefix_len);
        let mut blocks = (prefix_len != 0)
            .then_some(prefix)
            .into_iter()
            .chain(aligned.chunks(BLOCK));
        let Some(first) = blocks.next() else {
            return Ok(0);
        };
        let hole = is_zero(first);
        let length = first.len()
            + blocks
                .take_while(|block| is_zero(block) == hole)
                .map(<[u8]>::len)
                .sum::<usize>();

        if hole {
            self.end += length as u64;
            return Ok(length);
        }
        if self.end != self.written_end {
            self.file.seek(SeekFrom::Start(self.end))?;
        }
        let written = self.file.write(&bytes[..length])?;
        if written != 0 {
            self.end += written as u64;
            self.written_end = self.end;
        }
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.end > self.written_end {
            self.file.set_len(self.end)?;
        }
        self.file.flush()
    }
}
