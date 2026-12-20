//! PICO-8 cartridge code bytes, before character conversion.
//! Behavior ported from jtothebell/FAKE-08 `source/cart.cpp` (814991a, MIT),
//! which credits Sam Hocevar's Zepto-8 `src/pico8/code.cpp` (b1a1351, WTFPL 2)
//! for PXA compression.

pub(super) fn decode(block: &[u8]) -> Result<Vec<u8>, &'static str> {
    if block.len() > 0x8000 - 0x4300 {
        return Err("oversized cartridge code block");
    }
    let is_pxa = block.starts_with(b"\0pxa");
    if !is_pxa && !block.starts_with(b":c:\0") {
        let end = block.iter().position(|&b| b == 0).unwrap_or(block.len());
        return Ok(block[..end].to_vec());
    }

    let (header, data) = block.split_at_checked(8).ok_or("short code header")?;
    let size = usize::from(u16::from_be_bytes([header[4], header[5]]));
    if is_pxa {
        // PXA counts the header in its compressed byte length.
        let end = usize::from(u16::from_be_bytes([header[6], header[7]]));
        pxa(block.get(8..end).ok_or("invalid PXA length")?, size)
    } else {
        legacy(data, size)
    }
}

fn copy_match(
    out: &mut Vec<u8>,
    size: usize,
    distance: usize,
    count: usize,
) -> Result<(), &'static str> {
    if distance == 0 || distance > out.len() {
        return Err("invalid code backreference");
    }
    if count > size - out.len() {
        return Err("code backreference exceeds declared length");
    }
    // Overlapping matches can read bytes emitted by this same match.
    for _ in 0..count {
        out.push(out[out.len() - distance]);
    }
    Ok(())
}

fn legacy(data: &[u8], size: usize) -> Result<Vec<u8>, &'static str> {
    const SYMBOLS: &[u8; 59] = b"\n 0123456789abcdefghijklmnopqrstuvwxyz!#%(){}[]<>+=/*:;.,~_";
    let mut bytes = data.iter().copied();
    let mut next = || bytes.next().ok_or("truncated legacy code");
    let mut out = Vec::with_capacity(size);
    while out.len() < size {
        match next()? {
            0 => out.push(next()?),
            n @ 1..=59 => out.push(SYMBOLS[usize::from(n - 1)]),
            tag => {
                let extra = next()?;
                let distance = usize::from(tag - 60) * 16 + usize::from(extra & 15);
                copy_match(&mut out, size, distance, usize::from(extra >> 4) + 2)?;
            }
        }
    }
    Ok(out)
}

struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
}

impl Bits<'_> {
    fn read(&mut self, width: usize) -> Result<usize, &'static str> {
        let mut value = 0;
        for shift in 0..width {
            let byte = self.data.get(self.pos / 8).ok_or("truncated PXA code")?;
            let bit = (byte >> (self.pos % 8)) & 1;
            value |= usize::from(bit) << shift;
            self.pos += 1;
        }
        Ok(value)
    }

    fn literal(&mut self, alphabet: &mut [u8; 256]) -> Result<u8, &'static str> {
        // Each extra prefix bit skips a whole group of 16, 32, 64, ... ranks.
        let mut width = 4;
        while self.read(1)? != 0 {
            width += 1;
            if width > 8 {
                return Err("invalid PXA literal width");
            }
        }
        let rank = (1 << width) - 16 + self.read(width)?;
        let prefix = alphabet
            .get_mut(..=rank)
            .ok_or("invalid PXA literal rank")?;
        prefix.rotate_right(1);
        Ok(prefix[0])
    }
}

fn pxa(data: &[u8], size: usize) -> Result<Vec<u8>, &'static str> {
    let mut bits = Bits { data, pos: 0 };
    let mut alphabet = std::array::from_fn(|i| i as u8);
    let mut out = Vec::with_capacity(size);
    while out.len() < size {
        if bits.read(1)? == 1 {
            let byte = bits.literal(&mut alphabet)?;
            if byte == 0 {
                // The declared length may count the terminating NUL.
                if out.len() + 1 != size {
                    return Err("premature PXA terminator");
                }
                break;
            }
            out.push(byte);
            continue;
        }

        let width = if bits.read(1)? == 0 {
            15
        } else if bits.read(1)? == 0 {
            10
        } else {
            5
        };
        let distance = bits.read(width)? + 1;
        if width == 10 && distance == 1 {
            // Unaligned verbatim strings don't affect the move-to-front table.
            loop {
                let byte = bits.read(8)? as u8;
                if byte == 0 {
                    break;
                }
                if out.len() == size {
                    return Err("PXA string exceeds declared length");
                }
                out.push(byte);
            }
        } else {
            let mut count = 3;
            loop {
                let part = bits.read(3)?;
                count += part;
                if part != 7 {
                    break;
                }
            }
            copy_match(&mut out, size, distance, count)?;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_preserves_non_utf8_and_stops_at_padding() {
        assert_eq!(decode(b"?\xff\0ignored").unwrap(), b"?\xff");
        assert_eq!(decode(b":c:").unwrap(), b":c:");
        assert_eq!(decode(&[42; 0x3d00]).unwrap().len(), 0x3d00);
        assert!(decode(&[42; 0x3d01]).is_err());
    }

    #[test]
    fn legacy_combines_table_escapes_and_overlap() {
        let block = b":c:\0\0\x09\0\0\x01\x3b\0\xfe\x0d\x3c\x32";
        assert_eq!(decode(block).unwrap(), b"\n_\xfea\xfea\xfea\xfe");
    }

    #[test]
    fn rejects_incomplete_headers_and_legacy_tokens() {
        for block in [
            b":c:\0".as_slice(),
            b"\0pxa\0\0\0",
            b":c:\0\0\x01\0\0\0",
            b":c:\0\0\x02\0\0<",
        ] {
            assert!(decode(block).is_err());
        }
    }

    #[test]
    fn rejects_zero_distant_and_overlong_legacy_matches() {
        for extra in [0, 2, 0x11] {
            let mut block = b":c:\0\0\x03\0\0\x01<".to_vec();
            block.push(extra);
            assert!(decode(&block).is_err());
        }
    }

    #[test]
    fn pxa_moves_literals_to_front_and_recognizes_nul() {
        // Ranks 65, 0, 1 select A, A, NUL.
        assert_eq!(decode(b"\0pxa\0\x03\0\x0b\x17\x05\x05").unwrap(), b"AA");
        assert_eq!(decode(b"\0pxa\0\x01\0\x0a\xdf\x03").unwrap(), [255]);
    }

    #[test]
    fn pxa_combines_verbatim_extended_length_and_all_distance_widths() {
        // "ab", then distance 2 matches of lengths 11, 3 and 3.
        let block = b"\0pxa\0\x13\0\x13\x02\x20\x4c\x0c\xc0\xe1\x51\0\x20\0\0";
        assert_eq!(decode(block).unwrap(), b"abababababababababa");
    }

    #[test]
    fn pxa_never_reads_padding_or_accepts_invalid_lengths() {
        let mut block = *b"\0pxa\0\x02\0\x0d\x02\x20\x4c\x0c\0";
        assert_eq!(decode(&block).unwrap(), b"ab");
        block[5] = 1;
        assert!(decode(&block).is_err());
        block[5] = 2;
        for end in [7, 8, 12, 14] {
            block[7] = end;
            assert!(decode(&block).is_err());
        }
    }

    #[test]
    fn rejects_invalid_pxa_ranks_and_matches() {
        for block in [
            b"\0pxa\0\x01\0\x09\xff".as_slice(),
            b"\0pxa\0\x01\0\x0a\x1f\x04",
            b"\0pxa\0\x03\0\x0a\x06\0",
            b"\0pxa\0\x03\0\x0b\x17\x19\0",
        ] {
            assert!(decode(block).is_err());
        }
    }
}
