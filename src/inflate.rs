use std::sync::LazyLock;

const FAST_BITS: usize = 9;
const MAX_BITS: usize = 15;
const CODE_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];
const LENGTHS: [(u16, u32); 29] = [
    (3, 0),
    (4, 0),
    (5, 0),
    (6, 0),
    (7, 0),
    (8, 0),
    (9, 0),
    (10, 0),
    (11, 1),
    (13, 1),
    (15, 1),
    (17, 1),
    (19, 2),
    (23, 2),
    (27, 2),
    (31, 2),
    (35, 3),
    (43, 3),
    (51, 3),
    (59, 3),
    (67, 4),
    (83, 4),
    (99, 4),
    (115, 4),
    (131, 5),
    (163, 5),
    (195, 5),
    (227, 5),
    (258, 0),
];
const DISTANCES: [(u16, u32); 30] = [
    (1, 0),
    (2, 0),
    (3, 0),
    (4, 0),
    (5, 1),
    (7, 1),
    (9, 2),
    (13, 2),
    (17, 3),
    (25, 3),
    (33, 4),
    (49, 4),
    (65, 5),
    (97, 5),
    (129, 6),
    (193, 6),
    (257, 7),
    (385, 7),
    (513, 8),
    (769, 8),
    (1025, 9),
    (1537, 9),
    (2049, 10),
    (3073, 10),
    (4097, 11),
    (6145, 11),
    (8193, 12),
    (12289, 12),
    (16385, 13),
    (24577, 13),
];

static FIXED: LazyLock<Option<(Codes, Codes)>> = LazyLock::new(|| {
    let mut lengths = [8; 288];
    lengths[144..256].fill(9);
    lengths[256..280].fill(7);
    Some((Codes::new(&lengths)?, Codes::new(&[5; 30])?))
});

struct Bits<'a> {
    input: &'a [u8],
    position: usize,
    buffer: u64,
    count: u32,
}

struct Codes {
    fast: [u16; 1 << FAST_BITS],
    counts: [u16; MAX_BITS + 1],
    symbols: [u16; 288],
}

impl Bits<'_> {
    fn refill(&mut self) {
        if let Some(bytes) = self
            .input
            .get(self.position..)
            .and_then(<[u8]>::first_chunk)
        {
            self.buffer |= u64::from_le_bytes(*bytes) << self.count;
            self.position += ((63 - self.count) / 8) as usize;
            self.count |= 56;
            return;
        }
        while self.count < 56
            && let Some(&byte) = self.input.get(self.position)
        {
            self.buffer |= u64::from(byte) << self.count;
            self.position += 1;
            self.count += 8;
        }
    }

    fn skip(&mut self, length: u32) -> Option<()> {
        self.count = self.count.checked_sub(length)?;
        self.buffer >>= length;
        Some(())
    }

    fn take(&mut self, length: u32) -> Option<usize> {
        if self.count < length {
            self.refill();
        }
        let value = self.buffer & ((1 << length) - 1);
        self.skip(length)?;
        Some(value as usize)
    }

    fn bytes(&mut self, length: usize) -> Option<&[u8]> {
        let start = self.position - (self.count / 8) as usize;
        let bytes = self.input.get(start..start.checked_add(length)?)?;
        self.position = start + length;
        self.buffer = 0;
        self.count = 0;
        Some(bytes)
    }
}

impl Codes {
    fn new(lengths: &[u8]) -> Option<Self> {
        let mut counts = [0; MAX_BITS + 1];
        for &length in lengths {
            counts[usize::from(length)] += 1;
        }
        counts[0] = 0;
        let mut offsets = [0; MAX_BITS + 2];
        let mut unused = 1;
        for (length, &count) in counts.iter().enumerate().skip(1) {
            unused = unused * 2 - i32::from(count);
            if unused < 0 {
                return None;
            }
            offsets[length + 1] = offsets[length] + usize::from(count);
        }
        let mut symbols = [0; 288];
        for (symbol, &length) in (0..).zip(lengths).filter(|(_, length)| **length != 0) {
            let offset = &mut offsets[usize::from(length)];
            symbols[*offset] = symbol;
            *offset += 1;
        }
        let mut fast = [0; 1 << FAST_BITS];
        let mut ordered = symbols.iter();
        let mut code = 0_u16;
        for (length, &count) in (0..).zip(&counts).take(FAST_BITS + 1).skip(1) {
            for &symbol in ordered.by_ref().take(usize::from(count)) {
                let first = code.reverse_bits() >> (16 - length);
                for entry in fast
                    .iter_mut()
                    .skip(usize::from(first))
                    .step_by(1 << length)
                {
                    *entry = symbol << 4 | length;
                }
                code += 1;
            }
            code <<= 1;
        }
        Some(Self {
            fast,
            counts,
            symbols,
        })
    }

    fn decode(&self, bits: &mut Bits) -> Option<usize> {
        if bits.count < MAX_BITS as u32 {
            bits.refill();
        }
        let entry = self.fast[(bits.buffer & ((1 << FAST_BITS) - 1)) as usize];
        if entry != 0 {
            bits.skip(u32::from(entry & 15))?;
            return Some(usize::from(entry >> 4));
        }
        let mut code = 0;
        let mut first = 0;
        let mut index = 0;
        for (length, &count) in (0..).zip(&self.counts).skip(1) {
            code |= (bits.buffer >> (length - 1) & 1) as usize;
            let count = usize::from(count);
            if code < first + count {
                bits.skip(length)?;
                return self
                    .symbols
                    .get(index + code - first)
                    .map(|symbol| usize::from(*symbol));
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        None
    }
}

fn read_codes(bits: &mut Bits) -> Option<(Codes, Codes)> {
    let literals = bits.take(5)? + 257;
    let distances = bits.take(5)? + 1;
    let ordered = bits.take(4)? + 4;
    if literals > 286 || distances > DISTANCES.len() {
        return None;
    }
    let mut lengths = [0; CODE_ORDER.len()];
    for &position in &CODE_ORDER[..ordered] {
        lengths[position] = bits.take(3)? as u8;
    }
    let codes = Codes::new(&lengths)?;
    let mut lengths = [0; 286 + DISTANCES.len()];
    let lengths = &mut lengths[..literals + distances];
    let mut filled = 0;
    while filled < lengths.len() {
        let (length, repeats) = match codes.decode(bits)? {
            16 => (lengths[filled.checked_sub(1)?], 3 + bits.take(2)?),
            17 => (0, 3 + bits.take(3)?),
            18 => (0, 11 + bits.take(7)?),
            length => (length as u8, 1),
        };
        lengths.get_mut(filled..filled + repeats)?.fill(length);
        filled += repeats;
    }
    let (literals, distances) = lengths.split_at(literals);
    Some((Codes::new(literals)?, Codes::new(distances)?))
}

fn read_block(
    bits: &mut Bits,
    (literals, distances): &(Codes, Codes),
    output: &mut Vec<u8>,
    limit: usize,
) -> Option<()> {
    loop {
        let symbol = literals.decode(bits)?;
        if let Ok(byte) = u8::try_from(symbol) {
            if output.len() == limit {
                return None;
            }
            output.push(byte);
            continue;
        }
        if symbol == 256 {
            return Some(());
        }
        let (base, extra) = *LENGTHS.get(symbol - 257)?;
        let mut length = usize::from(base) + bits.take(extra)?;
        let (base, extra) = *DISTANCES.get(distances.decode(bits)?)?;
        let start = output
            .len()
            .checked_sub(usize::from(base) + bits.take(extra)?)?;
        if length > limit - output.len() {
            return None;
        }
        while length > 0 {
            let copied = length.min(output.len() - start);
            output.extend_from_within(start..start + copied);
            length -= copied;
        }
    }
}

fn checksum(data: &[u8]) -> u32 {
    let (low, high) = data.chunks(5552).fold((1, 0), |sums, chunk| {
        let (low, high) = chunk.iter().fold(sums, |(low, high), &byte| {
            let low = low + u32::from(byte);
            (low, high + low)
        });
        (low % 65521, high % 65521)
    });
    high << 16 | low
}

pub fn inflate(input: &[u8], limit: usize) -> Option<Vec<u8>> {
    let header = u16::from_be_bytes(*input.first_chunk()?);
    if header & 0x8f20 != 0x0800 || !header.is_multiple_of(31) {
        return None;
    }
    let mut bits = Bits {
        input,
        position: 2,
        buffer: 0,
        count: 0,
    };
    let mut output = Vec::with_capacity(input.len().saturating_mul(4).min(limit));
    loop {
        let is_last = bits.take(1)? == 1;
        match bits.take(2)? {
            0 => {
                bits.skip(bits.count % 8)?;
                let length = bits.take(16)?;
                if length != !bits.take(16)? & 0xffff || length > limit - output.len() {
                    return None;
                }
                output.extend_from_slice(bits.bytes(length)?);
            }
            1 => read_block(&mut bits, FIXED.as_ref()?, &mut output, limit)?,
            2 => {
                let codes = read_codes(&mut bits)?;
                read_block(&mut bits, &codes, &mut output, limit)?;
            }
            _ => return None,
        }
        if is_last {
            break;
        }
    }
    bits.skip(bits.count % 8)?;
    (bits.bytes(4)? == checksum(&output).to_be_bytes()).then_some(output)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io;

    use super::inflate;
    use crate::testing::{TempDir, git};

    const FIXED: [u8; 13] = [
        0x78, 0x9c, 0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0x07, 0x00, 0x06, 0x2c, 0x02, 0x15,
    ];
    const STORED: [u8; 16] = [
        0x78, 0x01, 0x01, 0x05, 0x00, 0xfa, 0xff, b'h', b'e', b'l', b'l', b'o', 0x06, 0x2c, 0x02,
        0x15,
    ];

    fn changed(input: &[u8], position: usize, byte: u8) -> Vec<u8> {
        let mut input = input.to_vec();
        input[position] = byte;
        input
    }

    fn round_trip(content: &[u8]) -> io::Result<()> {
        let dir = TempDir::new()?;
        git(dir.path(), &["init"]);
        fs::write(dir.path().join("content"), content)?;
        let id = git(dir.path(), &["hash-object", "-w", "content"]).stdout;
        let object = fs::read(
            dir.path()
                .join(".git/objects")
                .join(&id[..2])
                .join(id[2..].trim()),
        )?;
        let expected = [format!("blob {}\0", content.len()).as_bytes(), content].concat();
        assert!(inflate(&object, expected.len()).as_ref() == Some(&expected));
        assert_eq!(inflate(&object, expected.len() - 1), None);
        assert_eq!(inflate(&object[..object.len() / 2], expected.len()), None);
        Ok(())
    }

    #[test]
    fn fixed_and_stored_blocks_are_read() {
        assert_eq!(inflate(&FIXED, 5).as_deref(), Some(&b"hello"[..]));
        assert_eq!(inflate(&STORED, 5).as_deref(), Some(&b"hello"[..]));
    }

    #[test]
    fn output_of_git_is_read() -> io::Result<()> {
        let text: String = (0..20_000)
            .map(|line| format!("line {} of {line}\n", line * line % 977))
            .collect();
        round_trip(text.as_bytes())?;
        round_trip(&[b'a'; 70_000])?;
        let noise: Vec<u8> = (0..70_000_u32)
            .scan(1_u32, |state, _| {
                *state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                Some((*state >> 16) as u8)
            })
            .collect();
        round_trip(&noise)
    }

    #[test]
    fn output_over_the_limit_is_rejected() {
        assert_eq!(inflate(&FIXED, 4), None);
        assert_eq!(inflate(&STORED, 4), None);
    }

    #[test]
    fn truncated_input_is_rejected() {
        for input in [&FIXED[..], &STORED[..]] {
            for length in 0..input.len() {
                assert_eq!(inflate(&input[..length], 5), None, "{length}");
            }
        }
    }

    #[test]
    fn malformed_input_is_rejected() {
        for (name, input) in [
            ("method", [&[0x77, 0x09], &FIXED[2..]].concat()),
            ("header check", changed(&FIXED, 1, 0x9d)),
            ("dictionary", changed(&FIXED, 1, 0xbb)),
            ("checksum", changed(&FIXED, 12, 0x16)),
            ("block type", changed(&FIXED, 2, 0x07)),
            ("stored length", changed(&STORED, 5, 0xfb)),
            ("distance", vec![0x78, 0x9c, 0x03, 0x02, 0x00]),
            ("length symbol", vec![0x78, 0x9c, 0x1b, 0x03, 0x00]),
            ("distance symbol", vec![0x78, 0x9c, 0x03, 0x3e, 0x00]),
            (
                "too many codes",
                vec![0x78, 0x9c, 0xfd, 0x00, 0x00, 0x00, 0x00, 0x00],
            ),
            (
                "oversubscribed codes",
                vec![
                    0x78, 0x9c, 0x05, 0xe0, 0x93, 0x24, 0x49, 0x92, 0x24, 0x49, 0x92,
                ],
            ),
            (
                "repeat of nothing",
                vec![0x78, 0x9c, 0x05, 0x00, 0x02, 0x00, 0x00],
            ),
            (
                "too many lengths",
                vec![0x78, 0x9c, 0x05, 0x00, 0x80, 0xc0, 0xdf, 0x1f, 0x00],
            ),
        ] {
            assert_eq!(inflate(&input, 100), None, "{name}");
        }
    }
}
