pub fn hex_digest(data: &[u8]) -> String {
    let mut message = data.to_vec();
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    message
        .as_chunks::<64>()
        .0
        .iter()
        .fold(
            [
                0x6745_2301_u32,
                0xEFCD_AB89,
                0x98BA_DCFE,
                0x1032_5476,
                0xC3D2_E1F0,
            ],
            |h, block| {
                let mut w = [0_u32; 80];
                for (i, word) in block.as_chunks().0.iter().enumerate() {
                    w[i] = u32::from_be_bytes(*word);
                }
                for i in 16..80 {
                    w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
                }
                let [a, b, c, d, e] =
                    w.iter().enumerate().fold(h, |[a, b, c, d, e], (i, &word)| {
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
            },
        )
        .iter()
        .map(|word| format!("{word:08x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::hex_digest;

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
}
