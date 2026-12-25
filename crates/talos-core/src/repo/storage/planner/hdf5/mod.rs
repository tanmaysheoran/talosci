use std::collections::{BTreeMap, HashSet};

use super::regions::{u16_at, u32_at, u64_at, Regions};

mod legacy;

const SIGNATURE: &[u8] = b"\x89HDF\r\n\x1a\n";
const MAX_EXTENTS: usize = 131_072;
const MAX_LINKS: usize = 65_536;
const MAX_RANK: usize = 32;

pub(super) fn recognizes(bytes: &[u8]) -> bool {
    bytes.starts_with(SIGNATURE)
}

pub(super) fn scan(bytes: &[u8]) -> Option<Regions> {
    let (mut file, root) = File::open(bytes)?;
    let mut objects = Vec::new();
    let mut queued = HashSet::new();
    queued.insert(root);
    objects.push(root);
    let mut links_left = MAX_LINKS;
    while let Some(address) = objects.pop() {
        let object = file.object(address)?;
        if address == root && object.symbols.is_none() && object.link_info != Some(true) {
            return None;
        }
        if let Some((tree, heap)) = object.symbols {
            file.group(tree, heap, &mut links_left, |child| {
                if queued.insert(child) {
                    objects.push(child);
                }
            })?;
        }
        links_left = links_left.checked_sub(object.links.len())?;
        for &child in &object.links {
            if queued.insert(child) {
                objects.push(child);
            }
        }
        if let Some(layout) = object.layout {
            file.dataset(layout, &object)?;
        }
    }
    let payloads = file
        .extents
        .into_iter()
        .filter_map(|(start, (end, payload))| payload.then_some(start..end))
        .collect::<Vec<_>>();
    (!payloads.is_empty()).then_some(Regions {
        payloads,
        ..Regions::default()
    })
}

struct File<'a> {
    bytes: &'a [u8],
    offset: usize,
    length: usize,
    undefined: usize,
    group_k: usize,
    leaf_k: usize,
    raw_k: usize,
    extents: BTreeMap<usize, (usize, bool)>,
}

#[derive(Default)]
struct Object<'a> {
    symbols: Option<(usize, usize)>,
    link_info: Option<bool>,
    links: Vec<usize>,
    shape: Option<Vec<usize>>,
    element: Option<usize>,
    layout: Option<&'a [u8]>,
    filters: Option<u8>,
    external: bool,
}

impl<'a> File<'a> {
    fn open(bytes: &'a [u8]) -> Option<(Self, usize)> {
        let head = bytes.strip_prefix(SIGNATURE)?;
        let version = *head.first()?;
        if !matches!(version, 0 | 1)
            || head.get(1..5)? != [0; 4]
            || *head.get(7)? != 0
            || u32_at(head, 12)? != 0
        {
            return None;
        }
        let offset = usize::from(*head.get(5)?);
        let length = usize::from(*head.get(6)?);
        if !matches!(offset, 4 | 8) || !matches!(length, 4 | 8) {
            return None;
        }
        let (raw_k, at) = if version == 0 {
            (32, 16)
        } else {
            if u16_at(head, 18)? != 0 {
                return None;
            }
            (k(head, 16)?, 20)
        };
        let mut file = Self {
            bytes,
            offset,
            length,
            undefined: if offset == 4 {
                u32::MAX as usize
            } else {
                usize::MAX
            },
            group_k: k(head, 10)?,
            leaf_k: k(head, 8)?,
            raw_k,
            extents: BTreeMap::new(),
        };
        if file.addr(head, at)? != 0
            || file.addr(head, at + offset)? != file.undefined
            || file.addr(head, at + 2 * offset)? != bytes.len()
            || file.addr(head, at + 3 * offset)? != file.undefined
            || file.addr(head, at + 4 * offset)? != 0
        {
            return None;
        }
        let root = file.addr(head, at + 5 * offset)?;
        file.extent(0, 8 + at + 6 * offset + 24, false)?;
        Some((file, root))
    }

    fn addr(&self, bytes: &[u8], at: usize) -> Option<usize> {
        number(bytes, at, self.offset)
    }

    fn read(&self, at: usize, size: usize) -> Option<&'a [u8]> {
        self.bytes.get(at..at.checked_add(size)?)
    }

    fn extent(&mut self, at: usize, size: usize, payload: bool) -> Option<&'a [u8]> {
        let raw = self.read(at, size)?;
        if size != 0 {
            let end = at + size;
            if self.extents.len() == MAX_EXTENTS
                || self
                    .extents
                    .range(..=at)
                    .next_back()
                    .is_some_and(|(_, (stop, _))| *stop > at)
                || self.extents.range(at..end).next().is_some()
            {
                return None;
            }
            self.extents.insert(at, (end, payload));
        }
        Some(raw)
    }

    fn object(&mut self, address: usize) -> Option<Object<'a>> {
        let header = self.extent(address, 16, false)?;
        if header[0..2] != [1, 0] || header[12..16] != [0; 4] {
            return None;
        }
        let mut left = usize::from(u16_at(header, 2)?);
        let mut blocks = vec![self.extent(address + 16, u32_at(header, 8)? as usize, false)?];
        let mut out = Object::default();
        let mut next = 0;
        while let Some(mut block) = blocks.get(next).copied() {
            next += 1;
            while !block.is_empty() {
                left = left.checked_sub(1)?;
                let kind = u16_at(block, 0)?;
                let size = usize::from(u16_at(block, 2)?);
                let flags = *block.get(4)?;
                let body = block.get(8..8 + size)?;
                block = &block[8 + size..];
                if matches!(kind, 1 | 2 | 3 | 6..=8 | 11 | 16 | 17) && flags & 2 != 0 {
                    return None;
                }
                match kind {
                    1 => set(&mut out.shape, self.shape(body)?)?,
                    2 => set(&mut out.link_info, self.compact_links(body)?)?,
                    6 => {
                        if let Some(link) = self.hard_link(body)? {
                            out.links.push(link);
                        }
                    }
                    3 => {
                        let tag = *body.first()?;
                        let width = u32_at(body, 4)? as usize;
                        if !matches!(tag >> 4, 1..=4) || tag & 15 > 10 || width == 0 {
                            return None;
                        }
                        set(&mut out.element, width)?;
                    }
                    7 => out.external = true,
                    8 => set(&mut out.layout, body)?,
                    11 => set(&mut out.filters, legacy::filters(body)?)?,
                    16 => {
                        if blocks.len() >= 1024 {
                            return None;
                        }
                        let at = self.addr(body, 0)?;
                        let len = number(body, self.offset, self.length)?;
                        blocks.push(self.extent(at, len, false)?);
                    }
                    17 => set(
                        &mut out.symbols,
                        (self.addr(body, 0)?, self.addr(body, self.offset)?),
                    )?,
                    _ => {}
                }
            }
        }
        (left == 0
            && (out.symbols.is_none() || out.link_info.is_none())
            && (out.layout.is_none() || (out.symbols.is_none() && out.link_info.is_none()))
            && (out.links.is_empty() || out.link_info == Some(true)))
        .then_some(out)
    }

    fn shape(&self, body: &[u8]) -> Option<Vec<usize>> {
        let rank = usize::from(*body.get(1)?);
        if rank > MAX_RANK {
            return None;
        }
        let at = match body {
            [1, _, 0 | 1, ..] => 8,
            [2, _, 0 | 1, 0 | 1, ..] => 4,
            [2, 0, 0, 2, ..] => return Some(vec![0]),
            _ => return None,
        };
        (0..rank)
            .map(|i| number(body, at + i * self.length, self.length))
            .collect()
    }

    fn dataset(&mut self, layout: &[u8], object: &Object<'_>) -> Option<()> {
        if object.external {
            return Some(());
        }
        let shape = object.shape.as_deref()?;
        let width = object.element?;
        match layout {
            [3, 0, ..] => {
                let size = usize::from(u16_at(layout, 2)?);
                layout.get(4..4 + size)?;
            }
            [3, 1, ..] => {
                let address = self.addr(layout, 2)?;
                let size = number(layout, 2 + self.offset, self.length)?;
                if address != self.undefined {
                    if size != volume(shape, width)? || object.filters.is_some() {
                        return None;
                    }
                    self.extent(address, size, true)?;
                }
            }
            [3, 2, rank, ..] => {
                if usize::from(*rank) != shape.len() + 1 {
                    return None;
                }
                let tree = self.addr(layout, 3)?;
                let dimensions = (0..usize::from(*rank))
                    .map(|i| Some(u32_at(layout, 3 + self.offset + 4 * i)? as usize))
                    .collect::<Option<Vec<_>>>()?;
                let (element, chunk) = dimensions.split_last()?;
                if *element != width || chunk.contains(&0) {
                    return None;
                }
                if tree != self.undefined {
                    self.chunks(tree, shape, chunk, width, object.filters.unwrap_or(0))?;
                }
            }
            _ => return None,
        }
        Some(())
    }
}

fn number(bytes: &[u8], at: usize, width: usize) -> Option<usize> {
    match width {
        4 => Some(u32_at(bytes, at)? as usize),
        8 => usize::try_from(u64_at(bytes, at)?).ok(),
        _ => None,
    }
}

fn k(bytes: &[u8], at: usize) -> Option<usize> {
    let k = usize::from(u16_at(bytes, at)?);
    (1..=1024).contains(&k).then_some(k)
}

fn set<T>(slot: &mut Option<T>, value: T) -> Option<()> {
    if slot.is_some() {
        return None;
    }
    *slot = Some(value);
    Some(())
}

fn volume(shape: &[usize], width: usize) -> Option<usize> {
    shape
        .iter()
        .try_fold(width, |size, dim| size.checked_mul(*dim))
}
