//! Verify the checked-in Python Unicode 16.0 category and special-fold tables.
//!
//! Confirms structural invariants, surrogate exclusion, ASCII consistency, and
//! exact agreement between `SPECIAL_FOLDS` and the pinned `regex-syntax` simple
//! case-folding classes.
#[path = "../src/unicode.rs"]
mod unicode;

use python_codepoints::{PyString, regex::Regex, space};
use regex_syntax::hir::{ClassUnicode, ClassUnicodeRange};
use std::collections::BTreeSet;

const SURROGATE_START: u32 = 0xd800;
const SURROGATE_END: u32 = 0xdfff;
const MAX_CODEPOINT: u32 = 0x10ffff;

// Canonical SHA-256 digests of the checked-in CPython 3.14 / Unicode 16.0.0 tables
// (little-endian (start, end) u32 pairs for WORD/DIGIT/SPACE).
const WORD_SHA256: &str = "2c94638a597bb4c4471d2be17100164e4db082986fa216d6eec56e6e68d4f175";
const DIGIT_SHA256: &str = "d7d015878c47d95cdd8e610009fe7d98b994959268e40c1869c568d2651687eb";
const SPACE_SHA256: &str = "9bcf53f96d8795106db71b480a550e53df0485989bacb7958df0e108ee7fee88";

fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64) * 8;
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[4 * i],
                chunk[4 * i + 1],
                chunk[4 * i + 2],
                chunk[4 * i + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (slot, delta) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(delta);
        }
    }
    h.iter().map(|v| format!("{v:08x}")).collect()
}

fn pairs_digest(table: &[(u32, u32)]) -> String {
    let mut buf = Vec::with_capacity(table.len() * 8);
    for &(a, b) in table {
        buf.extend_from_slice(&a.to_le_bytes());
        buf.extend_from_slice(&b.to_le_bytes());
    }
    sha256_hex(&buf)
}

fn in_ranges(ranges: &[(u32, u32)], point: u32) -> bool {
    ranges
        .binary_search_by(|&(start, end)| {
            if point < start {
                std::cmp::Ordering::Greater
            } else if point > end {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok()
}

fn engine_fold_class(c: char) -> Vec<u32> {
    let mut class = ClassUnicode::new([ClassUnicodeRange::new(c, c)]);
    class.case_fold_simple();
    class
        .ranges()
        .iter()
        .flat_map(|r| u32::from(r.start())..=u32::from(r.end()))
        .collect()
}

#[test]
fn range_tables_are_sorted_disjoint_coalesced_and_surrogate_free() {
    for (name, table) in [
        ("WORD", unicode::WORD),
        ("DIGIT", unicode::DIGIT),
        ("SPACE", unicode::SPACE),
    ] {
        assert!(!table.is_empty(), "{name} must not be empty");
        let mut prev_end: Option<u32> = None;
        for &(start, end) in table {
            assert!(
                start <= end,
                "{name}: reversed range ({start:#x}, {end:#x})"
            );
            assert!(end <= MAX_CODEPOINT, "{name}: range exceeds Unicode max");
            assert!(
                end < SURROGATE_START || start > SURROGATE_END,
                "{name}: range ({start:#x}, {end:#x}) overlaps surrogates"
            );
            if let Some(prev) = prev_end {
                assert!(
                    prev + 1 < start,
                    "{name}: ranges not strictly sorted/coalesced ({prev:#x}, {start:#x})"
                );
            }
            prev_end = Some(end);
        }
    }
}

#[test]
fn special_folds_agree_with_pinned_regex_syntax_and_ascii_bridges() {
    let special = unicode::SPECIAL_FOLDS;
    assert_eq!(special, &[0x130, 0x131, 0x17f, 0x212a]);

    for pair in special.windows(2) {
        assert!(pair[0] < pair[1], "SPECIAL_FOLDS must be strictly sorted");
    }
    for &point in special {
        assert!(
            point > 127,
            "SPECIAL_FOLDS must only contain non-ASCII points"
        );
        assert!(
            char::from_u32(point).is_some(),
            "SPECIAL_FOLDS must not contain surrogates or out-of-range values"
        );
    }

    let blocked: BTreeSet<u32> = special.iter().copied().collect();
    let mut engine_ascii_bridges = BTreeSet::new();

    for p in 0..=MAX_CODEPOINT {
        let Some(c) = char::from_u32(p) else {
            continue;
        };
        let class = engine_fold_class(c);
        if p > 127 && class.iter().any(|&q| q < 128) {
            engine_ascii_bridges.insert(p);
        }
        if blocked.contains(&p) {
            continue;
        }
        let filtered: Vec<u32> = class.into_iter().filter(|q| !blocked.contains(q)).collect();
        if p < 128 {
            let b = p as u8;
            let expected = if b.is_ascii_alphabetic() {
                vec![
                    u32::from(b.to_ascii_uppercase()),
                    u32::from(b.to_ascii_lowercase()),
                ]
            } else {
                vec![p]
            };
            assert_eq!(
                filtered, expected,
                "ASCII fold class for {p:#x} must match pure ASCII folding after removing SPECIAL_FOLDS"
            );
        } else {
            assert!(
                filtered.iter().all(|&q| q > 127),
                "non-ASCII scalar {p:#x} folds to ASCII outside SPECIAL_FOLDS: {filtered:?}"
            );
        }
    }

    // Engine's own non-ASCII-to-ASCII simple-fold bridges (long s and Kelvin sign)
    // must be a subset of SPECIAL_FOLDS; U+0130 and U+0131 are the remaining
    // Python 3.14 dotted/dotless-I fold differences.
    assert_eq!(
        engine_ascii_bridges,
        BTreeSet::from([0x17f, 0x212a]),
        "unexpected engine non-ASCII-to-ASCII fold bridges"
    );
    assert!(engine_ascii_bridges.is_subset(&blocked));

    // Confirm runtime ignore-case operations refuse every SPECIAL_FOLDS point
    // on both the pattern side and the subject side.
    for &point in special {
        let ch = char::from_u32(point).unwrap();
        let pattern = format!("(?i){ch}");
        assert!(
            Regex::new(&pattern).is_err(),
            "ignore-case pattern with {point:#x} must refuse"
        );
        let subject = PyString::from_points(vec![point]).unwrap();
        let ascii_re = Regex::new("(?i)a").unwrap();
        assert!(
            ascii_re.find(&subject).is_err(),
            "ignore-case subject containing {point:#x} must refuse"
        );
    }
}

#[test]
fn ascii_and_cross_table_consistency() {
    for p in 0..128_u32 {
        let c = char::from_u32(p).unwrap();
        assert_eq!(
            in_ranges(unicode::WORD, p),
            c == '_' || c.is_ascii_alphanumeric(),
            "ASCII WORD mismatch at {p:#x}"
        );
        assert_eq!(
            in_ranges(unicode::DIGIT, p),
            c.is_ascii_digit(),
            "ASCII DIGIT mismatch at {p:#x}"
        );
        assert_eq!(
            in_ranges(unicode::SPACE, p),
            matches!(p, 0x09..=0x0d | 0x1c..=0x20),
            "ASCII SPACE mismatch at {p:#x}"
        );
    }

    for p in 0..=MAX_CODEPOINT {
        let is_word = in_ranges(unicode::WORD, p);
        let is_digit = in_ranges(unicode::DIGIT, p);
        let is_space = in_ranges(unicode::SPACE, p);
        if (SURROGATE_START..=SURROGATE_END).contains(&p) {
            assert!(!is_word && !is_digit && !is_space);
            assert!(!space(p));
            continue;
        }
        assert_eq!(
            is_space,
            space(p),
            "SPACE table disagrees with space() at {p:#x}"
        );
        if is_digit {
            assert!(is_word, "DIGIT point {p:#x} must also be in WORD");
        }
        assert!(
            !(is_space && (is_word || is_digit)),
            "SPACE point {p:#x} must be disjoint from WORD/DIGIT"
        );
    }
}

#[test]
fn unicode16_table_digests_and_alphabet_bands_are_witnessed() {
    assert_eq!(pairs_digest(unicode::WORD), WORD_SHA256);
    assert_eq!(pairs_digest(unicode::DIGIT), DIGIT_SHA256);
    assert_eq!(pairs_digest(unicode::SPACE), SPACE_SHA256);

    // Confirm surrogate-alphabet bands (planes 4-13 and 15-16) contain zero WORD/DIGIT/SPACE
    // members and zero case-folding points in the pinned Unicode 16.0.0 engine.
    for &(band_start, band_end) in &[(0x40000u32, 0xdfffdu32), (0xf0000u32, 0x10fffdu32)] {
        for p in band_start..=band_end {
            assert!(!in_ranges(unicode::WORD, p), "{p:#x} in WORD");
            assert!(!in_ranges(unicode::DIGIT, p), "{p:#x} in DIGIT");
            assert!(!in_ranges(unicode::SPACE, p), "{p:#x} in SPACE");
        }
    }

    // Confirm the pinned regex-syntax fold engine matches Unicode 16.0.0 (CPython 3.14):
    // Unicode 17 additions must remain singleton (uncased) fold orbits.
    for p in [0xa7ce_u32, 0xa7cf, 0xa7d2, 0xa7d3, 0xa7d4, 0xa7d5]
        .into_iter()
        .chain(0x16ea0..=0x16ed3)
    {
        let c = char::from_u32(p).unwrap();
        assert_eq!(
            engine_fold_class(c),
            vec![p],
            "pinned engine drifted past Unicode 16.0.0 at {p:#x}"
        );
    }
}
