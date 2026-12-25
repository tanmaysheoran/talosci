mod dense;
mod links;
mod object;
mod values;

pub use links::Target;
pub use object::Object;

use crate::formats::input::{Budget, Bytes, Parse, Stop};

const SIGNATURE: &[u8] = b"\x89HDF\r\n\x1a\n";
const FIRST_USER_BLOCK: usize = 512;

/// Bounded reader for HDF5 groups, attributes and small datasets.
///
/// External links, external storage and plugin filters are never followed.
pub struct File<'a> {
    bytes: &'a [u8],
    base: u64,
    offset_size: usize,
    length_size: usize,
    root: u64,
    opened: usize,
    pub superblock: u8,
}

/// Find the signature at offset 0 or after a power-of-two user block.
pub fn signature_offset(bytes: &[u8]) -> Option<usize> {
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at..].starts_with(SIGNATURE) {
            return Some(at);
        }
        at = (at * 2).max(FIRST_USER_BLOCK);
    }
    None
}

impl<'a> File<'a> {
    pub fn open(bytes: &'a [u8]) -> Parse<Self> {
        let start = signature_offset(bytes);
        let start = start.ok_or_else(|| Stop::invalid("the HDF5 signature is missing"))?;
        let mut input = Bytes::little(bytes).at(start + SIGNATURE.len());
        let superblock = input.u8()?;
        if superblock > 3 {
            return Err(Stop::unsupported("unsupported HDF5 superblock version"));
        }
        if superblock < 2 {
            input.skip(4)?;
        }
        let offset_size = usize::from(input.u8()?);
        let length_size = usize::from(input.u8()?);
        if ![4, 8].contains(&offset_size) || ![4, 8].contains(&length_size) {
            return Err(Stop::unsupported("unsupported HDF5 address size"));
        }
        input.skip(match superblock {
            0 => 9,
            1 => 13,
            _ => 1,
        })?;
        let base = input.uint(offset_size)?;
        input.skip(offset_size * if superblock < 2 { 4 } else { 2 })?;
        let root = input.uint(offset_size)?;
        Ok(Self {
            bytes,
            base,
            offset_size,
            length_size,
            root,
            opened: 0,
            superblock,
        })
    }

    fn at(&self, address: u64) -> Parse<Bytes<'a>> {
        let position = address
            .checked_add(self.base)
            .and_then(|at| usize::try_from(at).ok())
            .filter(|at| *at < self.bytes.len())
            .ok_or_else(|| Stop::invalid("an HDF5 address is outside the file"))?;
        Ok(Bytes::little(self.bytes).at(position))
    }

    fn undefined(&self, address: u64) -> bool {
        address == u64::MAX >> (64 - 8 * self.offset_size)
    }

    fn count_node(&mut self, budget: &Budget) -> Parse<()> {
        self.opened += 1;
        if self.opened > budget.limits.nodes {
            return Err(Stop::limit("the HDF5 file has too many nodes"));
        }
        budget.check_time()
    }

    pub fn root(&mut self, budget: &mut Budget) -> Parse<Object<'a>> {
        self.object(self.root, budget)
    }

    /// Follow hard links by name. Soft and external links count as absent.
    pub fn child(
        &mut self,
        parent: &Object<'a>,
        name: &str,
        budget: &mut Budget,
    ) -> Parse<Option<Object<'a>>> {
        let link = parent.links.iter().find(|link| link.name == name);
        match link.map(|link| &link.target) {
            Some(Target::Hard(address)) => self.object(*address, budget).map(Some),
            _ => Ok(None),
        }
    }

    pub fn lookup(
        &mut self,
        parent: &Object<'a>,
        path: &[&str],
        budget: &mut Budget,
    ) -> Parse<Option<Object<'a>>> {
        let mut current = parent.clone();
        for name in path {
            match self.child(&current, name, budget)? {
                Some(next) => current = next,
                None => return Ok(None),
            }
        }
        Ok(Some(current))
    }
}
