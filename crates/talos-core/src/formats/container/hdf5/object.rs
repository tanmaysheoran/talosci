use super::links::Link;
use super::values::{Layout, Space, Type, Value};
use super::File;
use crate::formats::input::{Budget, Bytes, Parse, Stop};

const SHARED: u8 = 2;
const MAX_BLOCKS: usize = 1_024;

/// Object header contents needed for navigation and small reads.
#[derive(Debug, Clone, Default)]
pub struct Object<'a> {
    pub links: Vec<Link>,
    pub attributes: Vec<(String, Value)>,
    /// Filter identifiers in pipeline order.
    pub filters: Vec<u16>,
    /// True when links, attributes or shared records sit where this reader does not look.
    pub incomplete: bool,
    pub(super) space: Option<Space>,
    pub(super) datatype: Option<Type>,
    pub(super) layout: Option<Layout<'a>>,
}

impl Object<'_> {
    pub fn attribute(&self, name: &str) -> Option<&Value> {
        let found = self.attributes.iter().find(|(key, _)| key == name);
        found.map(|(_, value)| value)
    }

    pub fn has_link(&self, name: &str) -> bool {
        self.links.iter().any(|link| link.name == name)
    }
}

struct Message<'a> {
    kind: u16,
    shared: bool,
    body: Bytes<'a>,
}

impl<'a> File<'a> {
    pub(super) fn object(&mut self, address: u64, budget: &mut Budget) -> Parse<Object<'a>> {
        self.count_node(budget)?;
        let mut object = Object::default();
        for message in self.messages(address)? {
            if message.shared {
                object.incomplete = true;
                continue;
            }
            self.apply(message, &mut object, budget)?;
        }
        Ok(object)
    }

    fn apply(
        &mut self,
        message: Message<'a>,
        object: &mut Object<'a>,
        budget: &mut Budget,
    ) -> Parse<()> {
        let mut body = message.body;
        match message.kind {
            0x01 => object.space = Some(self.dataspace(&mut body)?),
            0x02 => match self.dense_links(&mut body, budget) {
                Ok(links) => object.links.extend(links),
                Err(Stop::Unsupported(_)) => object.incomplete = true,
                Err(error) => return Err(error),
            },
            0x03 => object.datatype = Some(Type::parse(&mut body)?),
            0x06 => object.links.push(self.link_message(&mut body)?),
            0x07 => object.incomplete = true,
            0x08 => object.layout = Some(self.layout(&mut body)?),
            0x0b => object.filters = filters(&mut body)?,
            0x0c => match self.attribute(&mut body, budget) {
                Ok(Some(attribute)) => object.attributes.push(attribute),
                Err(Stop::Limit(message)) => return Err(Stop::Limit(message)),
                _ => {}
            },
            0x11 => {
                let tree = body.uint(self.offset_size)?;
                let heap = body.uint(self.offset_size)?;
                object.links.extend(self.symbol_table(tree, heap, budget)?);
            }
            0x15 => object.incomplete |= self.has_dense_index(&mut body, 2)?,
            _ => {}
        }
        if object.links.len() > budget.limits.nodes {
            return Err(Stop::limit("an HDF5 group has too many links"));
        }
        Ok(())
    }

    fn messages(&self, address: u64) -> Parse<Vec<Message<'a>>> {
        let mut header = self.at(address)?;
        if header.clone().take(4)? == b"OHDR" {
            return self.messages_v2(header);
        }
        if header.u8()? != 1 {
            return Err(Stop::unsupported("unsupported HDF5 object header"));
        }
        header.skip(1)?;
        let mut left = usize::from(header.u16()?);
        header.skip(4)?;
        let size = header.size(4)?;
        header.skip(4)?;
        let mut blocks = vec![header.take(size)?];
        let mut messages = Vec::new();
        let mut next = 0;
        while let Some(block) = blocks.get(next).copied() {
            next += 1;
            let mut input = Bytes::little(block);
            while left > 0 && input.remaining() >= 8 {
                left -= 1;
                let kind = input.u16()?;
                let size = usize::from(input.u16()?);
                let flags = input.u8()?;
                input.skip(3)?;
                let mut body = Bytes::little(input.take(size)?);
                if kind == 0x10 {
                    blocks.push(self.continuation(&mut body, blocks.len())?);
                    continue;
                }
                let shared = flags & SHARED != 0;
                messages.push(Message { kind, shared, body });
            }
        }
        Ok(messages)
    }

    fn messages_v2(&self, mut header: Bytes<'a>) -> Parse<Vec<Message<'a>>> {
        header.skip(4)?;
        if header.u8()? != 2 {
            return Err(Stop::unsupported("unsupported HDF5 object header"));
        }
        let flags = header.u8()?;
        header.skip(if flags & 0x20 != 0 { 16 } else { 0 })?;
        header.skip(if flags & 0x10 != 0 { 4 } else { 0 })?;
        let size = header.size(1 << (flags & 3))?;
        let mut blocks = vec![header.take(size)?];
        let ordered = if flags & 4 != 0 { 2 } else { 0 };
        let mut messages = Vec::new();
        let mut next = 0;
        while let Some(block) = blocks.get(next).copied() {
            next += 1;
            let mut input = Bytes::little(block);
            while input.remaining() >= 4 + ordered {
                let kind = u16::from(input.u8()?);
                let size = usize::from(input.u16()?);
                let shared = input.u8()? & SHARED != 0;
                input.skip(ordered)?;
                let mut body = Bytes::little(input.take(size)?);
                if kind == 0x10 {
                    let raw = self.continuation(&mut body, blocks.len())?;
                    let inner = raw
                        .strip_prefix(b"OCHK")
                        .and_then(|raw| raw.get(..raw.len().checked_sub(4)?));
                    let damaged = || Stop::invalid("an HDF5 object header is damaged");
                    blocks.push(inner.ok_or_else(damaged)?);
                    continue;
                }
                messages.push(Message { kind, shared, body });
            }
        }
        Ok(messages)
    }

    fn continuation(&self, body: &mut Bytes<'a>, blocks: usize) -> Parse<&'a [u8]> {
        if blocks >= MAX_BLOCKS {
            return Err(Stop::limit("an HDF5 object header has too many blocks"));
        }
        let address = body.uint(self.offset_size)?;
        let size = body.size(self.length_size)?;
        self.at(address)?.take(size)
    }
}

fn filters(body: &mut Bytes) -> Parse<Vec<u16>> {
    let version = body.u8()?;
    let count = body.u8()?;
    if version == 1 {
        body.skip(6)?;
    }
    let mut ids = Vec::new();
    for _ in 0..count {
        let id = body.u16()?;
        let named = version == 1 || id >= 256;
        let name = if named { usize::from(body.u16()?) } else { 0 };
        body.skip(2)?;
        let values = usize::from(body.u16()?);
        let name = if version == 1 {
            name.next_multiple_of(8)
        } else {
            name
        };
        let padding = if version == 1 { values % 2 } else { 0 };
        body.skip(name + 4 * (values + padding))?;
        ids.push(id);
    }
    Ok(ids)
}
