use super::File;
use crate::formats::input::{Budget, Bytes, Parse, Stop};

const SOFT_LINK_CACHE: u32 = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Hard(u64),
    Soft,
    External,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub name: String,
    pub target: Target,
}

impl<'a> File<'a> {
    pub(super) fn has_dense_index(&self, body: &mut Bytes, order_width: usize) -> Parse<bool> {
        body.skip(1)?;
        let flags = body.u8()?;
        body.skip(if flags & 1 != 0 { order_width } else { 0 })?;
        let heap = body.uint(self.offset_size)?;
        Ok(!self.undefined(heap))
    }

    pub(super) fn link_message(&self, body: &mut Bytes) -> Parse<Link> {
        if body.u8()? != 1 {
            return Err(Stop::unsupported("unsupported HDF5 link message"));
        }
        let flags = body.u8()?;
        let kind = if flags & 8 != 0 { body.u8()? } else { 0 };
        body.skip(if flags & 4 != 0 { 8 } else { 0 })?;
        body.skip(if flags & 0x10 != 0 { 1 } else { 0 })?;
        let length = body.size(1 << (flags & 3))?;
        let name = String::from_utf8_lossy(body.take(length)?).into_owned();
        let target = match kind {
            0 => Target::Hard(body.uint(self.offset_size)?),
            1 => Target::Soft,
            _ => Target::External,
        };
        Ok(Link { name, target })
    }

    pub(super) fn symbol_table(
        &mut self,
        tree: u64,
        heap: u64,
        budget: &mut Budget,
    ) -> Parse<Vec<Link>> {
        let mut input = self.at(heap)?;
        if input.take(4)? != b"HEAP" {
            return Err(Stop::invalid("an HDF5 name heap is damaged"));
        }
        input.skip(4)?;
        let size = input.size(self.length_size)?;
        input.skip(self.length_size)?;
        let address = input.uint(self.offset_size)?;
        let names = self.at(address)?.take(size)?;
        let mut links = Vec::new();
        for leaf in self.tree_leaves(tree, 0, self.length_size, budget)? {
            self.count_node(budget)?;
            let mut node = self.at(leaf.child)?;
            if node.take(4)? != b"SNOD" {
                return Err(Stop::invalid("an HDF5 symbol node is damaged"));
            }
            node.skip(2)?;
            for _ in 0..node.u16()? {
                let name = node.size(self.offset_size)?;
                let address = node.uint(self.offset_size)?;
                let cache = node.u32()?;
                node.skip(20)?;
                let name = Bytes::little(names).at(name).c_string()?;
                links.push(Link {
                    name: String::from_utf8_lossy(name).into_owned(),
                    target: if cache == SOFT_LINK_CACHE {
                        Target::Soft
                    } else {
                        Target::Hard(address)
                    },
                });
            }
        }
        Ok(links)
    }

    /// Collect the leaf children of a version 1 B-tree with fixed-size keys.
    pub(super) fn tree_leaves(
        &mut self,
        root: u64,
        kind: u8,
        key_size: usize,
        budget: &mut Budget,
    ) -> Parse<Vec<Leaf<'a>>> {
        let mut leaves = Vec::new();
        let mut pending = vec![(root, None)];
        while let Some((address, expected)) = pending.pop() {
            self.count_node(budget)?;
            let mut node = self.at(address)?;
            if node.take(4)? != b"TREE" || node.u8()? != kind {
                return Err(Stop::invalid("an HDF5 index node is damaged"));
            }
            let level = node.u8()?;
            if expected.is_some_and(|expected: u8| expected != level) {
                return Err(Stop::invalid("an HDF5 index node is damaged"));
            }
            let used = node.u16()?;
            node.skip(2 * self.offset_size)?;
            for _ in 0..used {
                let key = node.take(key_size)?;
                let child = node.uint(self.offset_size)?;
                if level == 0 {
                    leaves.push(Leaf { key, child });
                } else {
                    pending.push((child, Some(level - 1)));
                }
            }
            if leaves.len() + pending.len() > budget.limits.nodes {
                return Err(Stop::limit("an HDF5 index has too many entries"));
            }
        }
        Ok(leaves)
    }
}

pub(super) struct Leaf<'a> {
    pub key: &'a [u8],
    pub child: u64,
}
