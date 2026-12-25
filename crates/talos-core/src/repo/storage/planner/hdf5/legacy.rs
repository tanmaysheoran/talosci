use std::collections::HashSet;

use super::{number, u16_at, u32_at, volume, File};

struct Tree<'a> {
    body: &'a [u8],
    level: u8,
    used: usize,
    left: usize,
    right: usize,
}

impl<'a> File<'a> {
    pub(super) fn compact_links(&mut self, body: &[u8]) -> Option<bool> {
        let &[0, flags @ (0 | 1 | 3), ..] = body else {
            return None;
        };
        let at = if flags & 1 != 0 { 10 } else { 2 };
        let count = if flags & 2 != 0 { 3 } else { 2 };
        let heap = self.addr(body, at)?;
        for i in 1..count {
            let index = self.addr(body, at + self.offset * i)?;
            if (heap == self.undefined) != (index == self.undefined)
                || (index != self.undefined && self.extent(index, 4, false)? != b"BTHD")
            {
                return None;
            }
        }
        if heap != self.undefined && self.extent(heap, 4, false)? != b"FRHP" {
            return None;
        }
        Some(heap == self.undefined)
    }

    pub(super) fn hard_link(&self, body: &[u8]) -> Option<Option<usize>> {
        let &[1, flags @ 0..=31, ..] = body else {
            return None;
        };
        let mut at = 2;
        let kind = if flags & 8 == 0 {
            0
        } else {
            at += 1;
            *body.get(2)?
        };
        at += if flags & 4 == 0 { 0 } else { 8 };
        at += if flags & 16 == 0 { 0 } else { 1 };
        let width = 1 << (flags & 3);
        let len = small_number(body, at, width)?;
        let start = at + width;
        let end = start.checked_add(len)?;
        let name = body.get(start..end)?;
        if name.is_empty() || name.contains(&0) {
            return None;
        }
        if kind != 0 {
            return Some(None);
        }
        Some(Some(self.addr(body, end)?))
    }

    fn tree(&mut self, at: usize, class: u8, key: usize, k: usize) -> Option<Tree<'a>> {
        let prefix = 8 + 2 * self.offset;
        let size = prefix + 2 * k * (key + self.offset) + key;
        let raw = self.extent(at, size, false)?;
        if !raw.starts_with(b"TREE") || raw[4] != class || raw[5] > 16 {
            return None;
        }
        let used = usize::from(u16_at(raw, 6)?);
        let left = self.addr(raw, 8)?;
        let right = self.addr(raw, 8 + self.offset)?;
        if used > 2 * k {
            return None;
        }
        for sibling in [left, right] {
            if sibling != self.undefined
                && (sibling == at
                    || self.read(sibling, 6)? != [b'T', b'R', b'E', b'E', class, raw[5]])
            {
                return None;
            }
        }
        Some(Tree {
            body: &raw[prefix..],
            level: raw[5],
            used,
            left,
            right,
        })
    }

    pub(super) fn group(
        &mut self,
        root: usize,
        heap: usize,
        links_left: &mut usize,
        mut child: impl FnMut(usize),
    ) -> Option<()> {
        let raw = self.extent(heap, 8 + 2 * self.length + self.offset, false)?;
        if !raw.starts_with(b"HEAP\0\0\0\0") {
            return None;
        }
        let size = number(raw, 8, self.length)?;
        let at = self.addr(raw, 8 + 2 * self.length)?;
        let names = self.extent(at, size, false)?;
        if names.first()? != &0 {
            return None;
        }
        let mut pending = vec![(root, None)];
        let mut seen = HashSet::new();
        let stride = self.length + self.offset;
        while let Some((at, parent_level)) = pending.pop() {
            if !seen.insert(at) {
                return None;
            }
            let node = self.tree(at, 0, self.length, self.group_k)?;
            if parent_level.is_some_and(|level| node.level + 1 != level)
                || (parent_level.is_none()
                    && (node.left != self.undefined || node.right != self.undefined))
            {
                return None;
            }
            if number(node.body, stride * node.used, self.length)? >= names.len() {
                return None;
            }
            for i in 0..node.used {
                let key = number(node.body, stride * i, self.length)?;
                if key >= names.len() {
                    return None;
                }
                let addr = self.addr(node.body, stride * i + self.length)?;
                if node.level == 0 {
                    self.symbols(addr, names, links_left, &mut child)?;
                } else {
                    pending.push((addr, Some(node.level)));
                }
            }
        }
        Some(())
    }

    fn symbols(
        &mut self,
        at: usize,
        names: &[u8],
        links_left: &mut usize,
        child: &mut impl FnMut(usize),
    ) -> Option<()> {
        let entry_size = 2 * self.offset + 24;
        let raw = self.extent(at, 8 + 2 * self.leaf_k * entry_size, false)?;
        if !raw.starts_with(b"SNOD\x01\0") {
            return None;
        }
        let count = usize::from(u16_at(raw, 6)?);
        if count > 2 * self.leaf_k {
            return None;
        }
        *links_left = links_left.checked_sub(count)?;
        for entry in raw[8..].chunks_exact(entry_size).take(count) {
            let name = self.addr(entry, 0)?;
            if name == 0
                || names.get(name)? == &0
                || !names.get(name..)?.iter().take(4096).any(|byte| *byte == 0)
            {
                return None;
            }
            match u32_at(entry, 2 * self.offset)? {
                0 | 1 => child(self.addr(entry, self.offset)?),
                2 => {}
                _ => return None,
            }
        }
        Some(())
    }

    pub(super) fn chunks(
        &mut self,
        tree: usize,
        shape: &[usize],
        dims: &[usize],
        width: usize,
        filters: u8,
    ) -> Option<()> {
        let key = 8 + 8 * (dims.len() + 1);
        let node = self.tree(tree, 1, key, self.raw_k)?;
        if node.level != 0 || node.left != self.undefined || node.right != self.undefined {
            return None;
        }
        let mask = (1u64 << filters) - 1;
        let unfiltered = volume(dims, width)?;
        let stride = key + self.offset;
        let mut previous = None;
        for i in 0..node.used {
            let record = node.body.get(i * stride..)?;
            let size = u32_at(record, 0)? as usize;
            let skipped = u64::from(u32_at(record, 4)?);
            let coords = coordinates(record, shape.len() + 1)?;
            if size == 0
                || skipped & !mask != 0
                || (skipped == mask && size != unfiltered)
                || coords[shape.len()] != 0
                || coords
                    .iter()
                    .zip(dims)
                    .zip(shape)
                    .any(|((&coord, &chunk), &size)| coord >= size || coord % chunk != 0)
                || previous.as_ref().is_some_and(|prev| prev >= &coords)
            {
                return None;
            }
            previous = Some(coords);
            let address = self.addr(record, key)?;
            self.extent(address, size, true)?;
        }
        let end = node.body.get(node.used * stride..)?;
        if u32_at(end, 0)? != 0 || u32_at(end, 4)? != 0 {
            return None;
        }
        if let Some(previous) = previous {
            let upper = coordinates(end, shape.len() + 1)?;
            if upper.last() != Some(&width) {
                return None;
            }
            for ((&lower, &upper), &dimension) in previous.iter().zip(&upper).zip(dims) {
                if lower != upper && lower.checked_add(dimension)? != upper {
                    return None;
                }
            }
        }
        Some(())
    }
}

fn coordinates(record: &[u8], count: usize) -> Option<Vec<usize>> {
    (0..count).map(|i| number(record, 8 + 8 * i, 8)).collect()
}

fn small_number(bytes: &[u8], at: usize, width: usize) -> Option<usize> {
    match width {
        1 => Some(usize::from(*bytes.get(at)?)),
        2 => Some(usize::from(u16_at(bytes, at)?)),
        _ => number(bytes, at, width),
    }
}

pub(super) fn filters(bytes: &[u8]) -> Option<u8> {
    let &[version @ (1 | 2), count @ 1..=32, ..] = bytes else {
        return None;
    };
    let mut at = if version == 1 { 8 } else { 2 };
    for _ in 0..count {
        let tag = u16_at(bytes, at)?;
        at += 2;
        let named = version == 1 || tag >= 256;
        let name = if named {
            let len = usize::from(u16_at(bytes, at)?);
            at += 2;
            len
        } else {
            0
        };
        if tag == 0 || u16_at(bytes, at)? & !1 != 0 || (version == 1 && name % 8 != 0) {
            return None;
        }
        let values = usize::from(u16_at(bytes, at + 2)?);
        let padded = if version == 1 {
            values.next_multiple_of(2)
        } else {
            values
        };
        at += 4 + name + 4 * padded;
    }
    bytes
        .get(at..)?
        .iter()
        .all(|&byte| byte == 0)
        .then_some(count)
}
