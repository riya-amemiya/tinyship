fn compress(state: [u32; 5], blocks: &[u8]) -> [u32; 5] {
    blocks.as_chunks::<64>().0.iter().fold(state, |h, block| {
        let mut w = [0_u32; 80];
        for (i, word) in block.as_chunks().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*word);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [a, b, c, d, e] = w.iter().enumerate().fold(h, |[a, b, c, d, e], (i, &word)| {
            let (f, k) = match i / 20 {
                0 => ((b & c) | (!b & d), 0x5A82_7999_u32),
                1 => (b ^ c ^ d, 0x6ED9_EBA1),
                2 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            [
                a.rotate_left(5)
                    .wrapping_add(f)
                    .wrapping_add(e)
                    .wrapping_add(k)
                    .wrapping_add(word),
                a,
                b.rotate_left(30),
                c,
                d,
            ]
        });
        [
            h[0].wrapping_add(a),
            h[1].wrapping_add(b),
            h[2].wrapping_add(c),
            h[3].wrapping_add(d),
            h[4].wrapping_add(e),
        ]
    })
}

pub fn digest(parts: &[&[u8]]) -> [u8; 20] {
    let mut state = [
        0x6745_2301,
        0xEFCD_AB89,
        0x98BA_DCFE,
        0x1032_5476,
        0xC3D2_E1F0,
    ];
    let mut pending = Vec::with_capacity(128);
    let mut length = 0;
    for part in parts {
        let (head, rest) = part.split_at(part.len().min((64 - pending.len()) % 64));
        pending.extend_from_slice(head);
        if pending.len() == 64 {
            state = compress(state, &pending);
            pending.clear();
        }
        let (blocks, tail) = rest.split_at(rest.len() / 64 * 64);
        state = compress(state, blocks);
        pending.extend_from_slice(tail);
        length += part.len() as u64 * 8;
    }
    pending.push(0x80);
    pending.resize((pending.len() + 8).next_multiple_of(64) - 8, 0);
    pending.extend_from_slice(&length.to_be_bytes());
    let mut digest = [0; 20];
    for (bytes, word) in digest
        .as_chunks_mut()
        .0
        .iter_mut()
        .zip(compress(state, &pending))
    {
        *bytes = word.to_be_bytes();
    }
    digest
}

pub fn hex_digest(data: &[u8]) -> String {
    digest(&[data])
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{digest, hex_digest};

    #[test]
    fn empty_input() {
        assert_eq!(hex_digest(b""), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
    }

    #[test]
    fn single_block() {
        assert_eq!(
            hex_digest(b"abc"),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
    }

    #[test]
    fn padding_spills_into_second_block() {
        assert_eq!(
            hex_digest(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "84983e441c3bd26ebaae4aa1f95129e5e54670f1"
        );
    }

    #[test]
    fn parts_are_joined() {
        let data: Vec<u8> = (0..=255).collect();
        for (first, second) in [(0, 0), (1, 2), (10, 64), (63, 65), (64, 128), (70, 250)] {
            assert_eq!(
                digest(&[&data[..first], &data[first..second], &data[second..]]),
                digest(&[&data]),
                "{first} {second}"
            );
        }
    }
}
