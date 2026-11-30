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
