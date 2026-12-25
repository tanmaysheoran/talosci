use super::{File, Object};
use crate::formats::container::compression::unzlib;
use crate::formats::input::{padded_text, Budget, Bytes, Parse, Stop};

const DEFLATE: u16 = 1;
const SHUFFLE: u16 = 2;
const FLETCHER32: u16 = 3;
const NULL_SPACE: u64 = 2;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Integers(Vec<i64>),
    Text(Vec<String>),
}

impl Value {
    pub fn first_text(&self) -> Option<&str> {
        match self {
            Self::Text(values) => values.first().map(String::as_str),
            _ => None,
        }
    }

    pub fn integers(&self) -> Option<&[i64]> {
        match self {
            Self::Integers(values) => Some(values),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct Space {
    pub dims: Vec<u64>,
}

impl Space {
    fn count(&self) -> Option<u64> {
        let mut dims = self.dims.iter();
        dims.try_fold(1u64, |total, dim| total.checked_mul(*dim))
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Type {
    kind: Kind,
    size: usize,
    big: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Integer { signed: bool },
    Text,
    HeapText,
    Other,
}

impl Type {
    pub fn parse(body: &mut Bytes) -> Parse<Self> {
        let class = body.u8()? & 15;
        let bits = body.uint(3)?;
        let size = body.size(4)?;
        let kind = match class {
            0 => Kind::Integer {
                signed: bits & 8 != 0,
            },
            3 => Kind::Text,
            9 if bits & 15 == 1 => Kind::HeapText,
            _ => Kind::Other,
        };
        Ok(Self {
            kind,
            size,
            big: bits & 1 != 0,
        })
    }
}

#[derive(Debug, Clone)]
pub(super) enum Layout<'a> {
    Compact(&'a [u8]),
    Contiguous { address: u64 },
    Chunked { tree: u64, chunk: Vec<u64> },
    Unsupported,
}

impl<'a> File<'a> {
    pub(super) fn dataspace(&self, body: &mut Bytes) -> Parse<Space> {
        let version = body.u8()?;
        let rank = usize::from(body.u8()?);
        body.skip(if version == 1 { 5 } else { 0 })?;
        let class = body.uint(if version == 1 { 1 } else { 2 })? >> 8;
        if class == NULL_SPACE {
            return Ok(Space { dims: vec![0] });
        }
        let dims = (0..rank).map(|_| body.uint(self.length_size));
        Ok(Space {
            dims: dims.collect::<Parse<_>>()?,
        })
    }

    pub(super) fn layout(&self, body: &mut Bytes<'a>) -> Parse<Layout<'a>> {
        let version = body.u8()?;
        if !matches!(version, 3 | 4) {
            return Ok(Layout::Unsupported);
        }
        Ok(match body.u8()? {
            0 => {
                let size = body.size(2)?;
                Layout::Compact(body.take(size)?)
            }
            1 => Layout::Contiguous {
                address: body.uint(self.offset_size)?,
            },
            2 if version == 3 => {
                let rank = body.u8()?;
                let tree = body.uint(self.offset_size)?;
                let dims = (0..rank).map(|_| body.uint(4));
                Layout::Chunked {
                    tree,
                    chunk: dims.collect::<Parse<_>>()?,
                }
            }
            _ => Layout::Unsupported,
        })
    }

    pub(super) fn attribute(
        &mut self,
        body: &mut Bytes<'a>,
        budget: &mut Budget,
    ) -> Parse<Option<(String, Value)>> {
        let version = body.u8()?;
        let flags = body.u8()?;
        if !(1..=3).contains(&version) || (version > 1 && flags != 0) {
            return Ok(None);
        }
        let sizes = [body.u16()?, body.u16()?, body.u16()?].map(usize::from);
        body.skip(if version == 3 { 1 } else { 0 })?;
        let padded = |size: usize| match version {
            1 => size.next_multiple_of(8),
            _ => size,
        };
        let name = padded_text(body.take(padded(sizes[0]))?);
        let datatype = Type::parse(&mut Bytes::little(body.take(padded(sizes[1]))?))?;
        let space = self.dataspace(&mut Bytes::little(body.take(padded(sizes[2]))?))?;
        let raw = body.take(body.remaining())?;
        let value = self.values(raw, datatype, &space, budget)?;
        Ok(value.map(|value| (name, value)))
    }

    /// Read a complete small dataset, or `None` when its type or storage is unsupported.
    pub fn read(&mut self, object: &Object<'a>, budget: &mut Budget) -> Parse<Option<Value>> {
        let (Some(space), Some(datatype), Some(layout)) =
            (&object.space, object.datatype, &object.layout)
        else {
            return Ok(None);
        };
        let size = space
            .count()
            .and_then(|count| count.checked_mul(datatype.size as u64))
            .filter(|size| *size <= budget.limits.record_bytes as u64)
            .ok_or_else(|| Stop::limit("an HDF5 dataset exceeds the record limit"))?
            as usize;
        let chunked;
        let raw: &[u8] = match layout {
            Layout::Compact(raw) => raw,
            Layout::Contiguous { address } if self.undefined(*address) => return Ok(None),
            Layout::Contiguous { address } => self.at(*address)?.take(size)?,
            Layout::Chunked { tree, chunk } => {
                let whole = (*tree, chunk.as_slice(), size);
                match self.read_chunks(whole, space, datatype.size, &object.filters, budget)? {
                    Some(data) => {
                        chunked = data;
                        &chunked
                    }
                    None => return Ok(None),
                }
            }
            Layout::Unsupported => return Ok(None),
        };
        self.values(raw, datatype, space, budget)
    }

    fn read_chunks(
        &mut self,
        (tree, chunk, size): (u64, &[u64], usize),
        space: &Space,
        width: usize,
        filters: &[u16],
        budget: &mut Budget,
    ) -> Parse<Option<Vec<u8>>> {
        let known = |id: &u16| [DEFLATE, SHUFFLE, FLETCHER32].contains(id);
        if space.dims.len() != 1
            || chunk.len() != 2
            || filters.len() > 32
            || !filters.iter().all(known)
        {
            return Ok(None);
        }
        let mut output = vec![0u8; size];
        if self.undefined(tree) {
            return Ok(Some(output));
        }
        let length = (chunk[0] as usize)
            .checked_mul(width)
            .filter(|length| *length <= budget.limits.record_bytes)
            .ok_or_else(|| Stop::limit("an HDF5 chunk exceeds the record limit"))?;
        for leaf in self.tree_leaves(tree, 1, 8 + 8 * chunk.len(), budget)? {
            let mut key = Bytes::little(leaf.key);
            let stored = key.size(4)?;
            if stored > budget.limits.record_bytes {
                return Err(Stop::limit("stored HDF5 chunk exceeds the record limit"));
            }
            let skipped = key.u32()?;
            let start = key.size(8)?.checked_mul(width);
            let start = start.filter(|start| *start < size);
            let start = start.ok_or_else(|| Stop::invalid("an HDF5 chunk is out of range"))?;
            let mut data = self.at(leaf.child)?.take(stored)?.to_vec();
            for (at, filter) in filters.iter().enumerate().rev() {
                if skipped >> at & 1 == 1 {
                    continue;
                }
                match *filter {
                    DEFLATE => data = unzlib(&data, length, budget)?,
                    SHUFFLE => data = unshuffle(&data, width),
                    _ => data.truncate(data.len().saturating_sub(4)),
                }
            }
            if data.len() != length {
                return Err(Stop::invalid("an HDF5 chunk has the wrong size"));
            }
            let end = size.min(start + length);
            output[start..end].copy_from_slice(&data[..end - start]);
        }
        Ok(Some(output))
    }

    fn values(
        &mut self,
        raw: &[u8],
        datatype: Type,
        space: &Space,
        budget: &mut Budget,
    ) -> Parse<Option<Value>> {
        let width = datatype.size;
        let count = space.count().and_then(|count| usize::try_from(count).ok());
        let raw = count
            .and_then(|count| count.checked_mul(width))
            .and_then(|size| raw.get(..size))
            .ok_or_else(|| Stop::invalid("an HDF5 value is shorter than its shape"))?;
        if width == 0 || (width > 8 && matches!(datatype.kind, Kind::Integer { .. })) {
            return Ok(None);
        }
        let items = raw.chunks_exact(width);
        let number = |item| Bytes::with_order(item, datatype.big).uint(width);
        Ok(Some(match datatype.kind {
            Kind::Integer { signed } => {
                let shift = 64 - 8 * width as u32;
                let extend = |value: u64| {
                    if signed {
                        (value << shift) as i64 >> shift
                    } else {
                        value as i64
                    }
                };
                Value::Integers(items.map(|i| number(i).map(extend)).collect::<Parse<_>>()?)
            }
            Kind::Text => Value::Text(items.map(text).collect()),
            Kind::HeapText => {
                let mut texts = Vec::new();
                for item in items {
                    texts.push(self.heap_text(item, budget)?);
                }
                Value::Text(texts)
            }
            _ => return Ok(None),
        }))
    }

    fn heap_text(&mut self, item: &[u8], budget: &mut Budget) -> Parse<String> {
        self.count_node(budget)?;
        let mut pointer = Bytes::little(item);
        let length = pointer.size(4)?;
        let address = pointer.uint(self.offset_size)?;
        let wanted = pointer.u32()?;
        if length == 0 {
            return Ok(String::new());
        }
        if length > budget.limits.record_bytes {
            return Err(Stop::limit("an HDF5 string exceeds the record limit"));
        }
        let missing = || Stop::invalid("an HDF5 string is missing from its heap");
        let mut heap = self.at(address)?;
        if heap.take(4)? != b"GCOL" {
            return Err(missing());
        }
        heap.skip(4)?;
        let size = heap.size(self.length_size)?;
        let header = 8 + self.length_size;
        let mut heap = Bytes::little(heap.take(size.checked_sub(header).ok_or_else(missing)?)?);
        while heap.remaining() >= header {
            let index = u32::from(heap.u16()?);
            heap.skip(6)?;
            let size = heap.size(self.length_size)?;
            if index == 0 {
                break;
            }
            let body = heap.take(size)?;
            if index == wanted {
                return Ok(text(body.get(..length).ok_or_else(missing)?));
            }
            heap.skip((size.next_multiple_of(8) - size).min(heap.remaining()))?;
        }
        Err(missing())
    }
}

fn text(raw: &[u8]) -> String {
    let end = raw.iter().position(|byte| *byte == 0).unwrap_or(raw.len());
    String::from_utf8_lossy(&raw[..end]).trim_end().to_string()
}

fn unshuffle(data: &[u8], width: usize) -> Vec<u8> {
    let count = data.len() / width.max(1);
    let whole = count * width;
    let mut output = data.to_vec();
    for (at, byte) in data[..whole].iter().enumerate() {
        output[at % count * width + at / count] = *byte;
    }
    output
}
