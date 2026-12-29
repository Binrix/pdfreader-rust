//! Damages files in ways that are random, but the same in every run.

/// A source of random damage, which only depends on its seed.
#[derive(Debug, Clone)]
pub struct Damage(u64);

/// Words that matter in a PDF file, to put them where they do not belong.
const WORDS: [&[u8]; 14] = [
    b"obj",
    b"endobj",
    b"stream\n",
    b"endstream",
    b"xref\n",
    b"trailer",
    b"startxref\n",
    b"<<",
    b">>",
    b"[",
    b"]",
    b" 0 R",
    b"/Kids",
    b"-1",
];

impl Damage {
    /// Creates a source of damage.
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// Returns a number below `limit`, which must not be 0.
    fn below(&mut self, limit: usize) -> usize {
        // SplitMix64, which is short and mixes well enough for this.
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut mixed = self.0;
        mixed = (mixed ^ mixed >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        mixed = (mixed ^ mixed >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((mixed ^ mixed >> 31) % limit as u64) as usize
    }

    /// Returns `data` with one to eight damaged places: other bytes, other numbers, parts that
    /// are missing, there twice or in the wrong place, and words of PDF at random.
    pub fn apply(&mut self, data: &[u8]) -> Vec<u8> {
        let mut data = data.to_vec();
        for _ in 0..=self.below(8) {
            if data.is_empty() {
                break;
            }
            let at = self.below(data.len());
            let len = self.below(64).min(data.len() - at);
            match self.below(8) {
                0 => data[at] = self.below(256) as u8,
                1 => data[at] ^= 1 << self.below(8),
                2 | 3 => {
                    // The numbers are what leads from one object to the next.
                    let digit = data[at..].iter().position(u8::is_ascii_digit);
                    if let Some(digit) = digit {
                        data[at + digit] = b'0' + self.below(10) as u8;
                    }
                }
                4 => {
                    data.drain(at..at + len);
                }
                5 => {
                    let copy = data[at..at + len].to_vec();
                    let to = self.below(data.len());
                    data.splice(to..to, copy);
                }
                6 => {
                    let word = WORDS[self.below(WORDS.len())];
                    let end = (at + word.len()).min(data.len());
                    data.splice(at..end, word.iter().copied());
                }
                // As after a download that was interrupted; rarely, since little is left then.
                _ if self.below(4) == 0 => data.truncate(at),
                _ => {}
            }
        }
        data
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn damage_only_depends_on_the_seed() {
        let data = b"1 0 obj << /Length 12 >> endobj".repeat(10);
        let damaged: Vec<_> = (0..50).map(|seed| Damage::new(seed).apply(&data)).collect();
        assert_eq!(Damage::new(7).apply(&data), damaged[7]);
        assert!(damaged.iter().filter(|damaged| **damaged != data).count() > 40);
        assert!(Damage::new(1).apply(b"").is_empty());
    }
}
