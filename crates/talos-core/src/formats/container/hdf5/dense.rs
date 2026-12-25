use super::links::Link;
use super::File;
use crate::formats::input::{Budget, Bytes, Parse, Stop};

struct DirectBlocks {
    addresses: Vec<u64>,
    size: usize,
    prefix: usize,
}

impl File<'_> {
    pub(super) fn dense_links(&mut self, input: &mut Bytes, budget: &Budget) -> Parse<Vec<Link>> {
        if input.u8()? != 0 {
            return Err(Stop::unsupported("unsupported HDF5 link index version"));
        }
        let flags = input.u8()?;
        if flags & 1 != 0 {
            input.skip(8)?;
        }
        let heap = input.uint(self.offset_size)?;
        if self.undefined(heap) {
            return Ok(Vec::new());
        }
        if self.offset_size != 8 || self.length_size != 8 {
            return Err(Stop::unsupported("unsupported dense group address width"));
        }
        let tree = input.uint(8)?;
        let mut head = self.at(tree)?;
        if head.take(6)? != b"BTHD\x00\x05" {
            return Err(Stop::invalid("invalid HDF5 group name index"));
        }
        let node_size = head.size(4)?;
        if head.u16()? != 11 || head.u16()? != 0 {
            return Err(Stop::unsupported(
                "unsupported dense group index depth or record size",
            ));
        }
        head.skip(2)?;
        let leaf = head.uint(8)?;
        let count = usize::from(head.u16()?);
        if count != head.size(8)?
            || count * 11 + 10 > node_size
            || node_size > budget.limits.record_bytes
        {
            return Err(Stop::invalid("inconsistent HDF5 group index size"));
        }
        let blocks = self.direct_blocks(heap, budget)?;
        let mut records = Bytes::little(self.at(leaf)?.take(node_size)?);
        if records.take(6)? != b"BTLF\x00\x05" {
            return Err(Stop::invalid("invalid HDF5 group index leaf"));
        }
        let mut links = Vec::new();
        for _ in 0..count {
            self.count_node(budget)?;
            records.skip(4)?;
            if records.u8()? != 0 {
                return Err(Stop::unsupported("unhandled HDF5 heap identifier"));
            }
            let offset = records.size(4)?;
            let length = records.size(2)?;
            let index = offset / blocks.size;
            let start = offset % blocks.size;
            let Some(&address) = blocks.addresses.get(index) else {
                return Err(Stop::invalid("dense link outside the heap"));
            };
            if start < blocks.prefix || length > blocks.size - start {
                return Err(Stop::invalid("invalid dense link extent"));
            }
            let raw = self.at(address)?.take(blocks.size)?;
            let mut block = Bytes::little(raw);
            if block.take(5)? != b"FHDB\x00"
                || block.uint(8)? != heap
                || block.size(4)? != offset - start
            {
                return Err(Stop::invalid("dense link block does not match its heap"));
            }
            links.push(self.link_message(&mut Bytes::little(&raw[start..start + length]))?);
        }
        Ok(links)
    }

    fn direct_blocks(&self, heap: u64, budget: &Budget) -> Parse<DirectBlocks> {
        let mut header = self.at(heap)?;
        if header.take(5)? != b"FRHP\x00" || header.u16()? != 7 || header.u16()? != 0 {
            return Err(Stop::unsupported("unhandled HDF5 group heap"));
        }
        let flags = header.u8()?;
        header.skip(100)?;
        let width = header.size(2)?;
        let size = header.size(8)?;
        let max_size = header.size(8)?;
        if !(1..=256).contains(&width)
            || !size.is_power_of_two()
            || size > max_size
            || size > budget.limits.record_bytes
            || header.u16()? != 32
        {
            return Err(Stop::unsupported("unsupported HDF5 heap block geometry"));
        }
        header.skip(2)?;
        let root = header.uint(8)?;
        let addresses = match header.u16()? {
            0 => vec![root],
            1 => {
                let mut block = self.at(root)?;
                if block.take(5)? != b"FHIB\x00" || block.uint(8)? != heap || block.uint(4)? != 0 {
                    return Err(Stop::invalid("invalid HDF5 heap index block"));
                }
                (0..width).map(|_| block.uint(8)).collect::<Parse<_>>()?
            }
            _ => return Err(Stop::unsupported("multi-row HDF5 group heap")),
        };
        Ok(DirectBlocks {
            size,
            addresses,
            prefix: if flags & 2 != 0 { 21 } else { 17 },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats::container::hdf5::Target;
    use crate::formats::Limits;

    fn group() -> Vec<u8> {
        let mut data = vec![0; 1024];
        data[..5].copy_from_slice(b"FRHP\x00");
        data[5] = 7;
        data[110] = 4;
        data[112..120].copy_from_slice(&512u64.to_le_bytes());
        data[120..128].copy_from_slice(&65536u64.to_le_bytes());
        data[128] = 32;
        data[132..140].copy_from_slice(&512u64.to_le_bytes());

        data[160..166].copy_from_slice(b"BTHD\x00\x05");
        data[166] = 64;
        data[170] = 11;
        data[176] = 224;
        data[184] = 1;
        data[186] = 1;
        data[224..230].copy_from_slice(b"BTLF\x00\x05");
        data[235] = 17;
        data[239] = 12;
        data[512..517].copy_from_slice(b"FHDB\x00");
        data[529..533].copy_from_slice(b"\x01\x00\x01a");
        data[533] = 42;
        data
    }

    fn links(bytes: &[u8]) -> Parse<Vec<Link>> {
        let mut file = File {
            bytes,
            base: 0,
            offset_size: 8,
            length_size: 8,
            root: 0,
            opened: 0,
            superblock: 2,
        };
        let mut message = [0; 18];
        message[10] = 160;
        file.dense_links(
            &mut Bytes::little(&message),
            &Budget::new(&Limits::default()),
        )
    }

    #[test]
    fn dense_links_require_a_live_bounded_index_entry() {
        let values = links(&group()).unwrap();
        assert_eq!(values.len(), 1);
        assert_eq!(values[0].name, "a");
        assert_eq!(values[0].target, Target::Hard(42));
        for (at, value) in [(186, 2), (235, 16), (236, 3), (239, 0), (517, 1), (525, 1)] {
            let mut bytes = group();
            bytes[at] = value;
            assert!(links(&bytes).is_err(), "accepted damage at {at}");
        }
    }
}
