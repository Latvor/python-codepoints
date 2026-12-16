// Unicode 16.0.0 character names, resolved for `\N{...}` as CPython 3.14.4's
// unicodedata.lookup resolves them. tools/unicode_names.py extracts both tables
// from that release's Modules/unicodename_db.h: the packed name graph byte for
// byte, and one little-endian 24-bit code point per graph position, with aliases
// resolved and named sequences stored as FFFFFF. The tables and this lookup are
// derived from CPython and the Unicode Character Database; NAMES_NOTICE.txt,
// LICENSE-CPYTHON.txt and LICENSE-UNICODE.txt in this directory accompany them.
static DAWG: &[u8] = include_bytes!("names_dawg.bin");
static POINTS: &[u8] = include_bytes!("names_points.bin");
const SEQUENCE: u32 = 0xff_ffff;
// Names derived from code points instead of stored: prefixes, then ranges with
// their prefix, ordered by code point.
const PREFIXES: [&[u8]; 3] = [
    b"HANGUL SYLLABLE ",
    b"CJK UNIFIED IDEOGRAPH-",
    b"TANGUT IDEOGRAPH-",
];
const DERIVED: [(u32, u32, usize); 13] = [
    (0x3400, 0x4dbf, 1),
    (0x4e00, 0x9fff, 1),
    (0xac00, 0xd7a3, 0),
    (0x17000, 0x187f7, 2),
    (0x18d00, 0x18d08, 2),
    (0x20000, 0x2a6df, 1),
    (0x2a700, 0x2b739, 1),
    (0x2b740, 0x2b81d, 1),
    (0x2b820, 0x2cea1, 1),
    (0x2ceb0, 0x2ebe0, 1),
    (0x2ebf0, 0x2ee5d, 1),
    (0x30000, 0x3134a, 1),
    (0x31350, 0x323af, 1),
];
// Hangul jamo short names: leading consonant, vowel and trailing consonant.
const LEADING: [&[u8]; 19] = [
    b"G", b"GG", b"N", b"D", b"DD", b"R", b"M", b"B", b"BB", b"S", b"SS", b"", b"J", b"JJ", b"C",
    b"K", b"T", b"P", b"H",
];
const VOWEL: [&[u8]; 21] = [
    b"A", b"AE", b"YA", b"YAE", b"EO", b"E", b"YEO", b"YE", b"O", b"WA", b"WAE", b"OE", b"YO",
    b"U", b"WEO", b"WE", b"WI", b"YU", b"EU", b"YI", b"I",
];
const TRAILING: [&[u8]; 28] = [
    b"", b"G", b"GG", b"GS", b"N", b"NJ", b"NH", b"D", b"L", b"LG", b"LM", b"LB", b"LS", b"LT",
    b"LP", b"LH", b"M", b"B", b"BS", b"S", b"SS", b"NG", b"J", b"C", b"K", b"T", b"P", b"H",
];
// The single code point a name denotes; None for an undefined name or a named
// sequence. Names compare ignoring ASCII case, with exact separators.
pub(super) fn lookup(name: &[u32]) -> Option<u32> {
    // Every name is ASCII, and CPython refuses names over 256 bytes.
    if name.len() > 256 || name.iter().any(|&c| c >= 128) {
        return None;
    }
    let name: Vec<u8> = name
        .iter()
        .map(|&c| (c as u8).to_ascii_uppercase())
        .collect();
    match PREFIXES.iter().position(|p| name.starts_with(p)) {
        Some(0) => hangul(&name[PREFIXES[0].len()..]),
        Some(prefix) => {
            let digits = &name[PREFIXES[prefix].len()..];
            // Four to six hex digits, without a leading zero.
            if !(4..=6).contains(&digits.len())
                || digits[0] == b'0'
                || !digits.iter().all(u8::is_ascii_hexdigit)
            {
                return None;
            }
            let point = digits
                .iter()
                .fold(0, |v, &d| v * 16 + (d as char).to_digit(16).unwrap());
            DERIVED
                .iter()
                .any(|&(first, last, p)| p == prefix && first <= point && point <= last)
                .then_some(point)
        }
        None => {
            let at = 3 * position(&name)?;
            let point = u32::from_le_bytes([POINTS[at], POINTS[at + 1], POINTS[at + 2], 0]);
            (point != SEQUENCE).then_some(point)
        }
    }
}
// Each part takes the longest matching short name, first in table order, and
// the parts must consume the whole name.
fn hangul(rest: &[u8]) -> Option<u32> {
    let mut at = 0;
    let mut part = |table: &[&[u8]]| {
        let (index, len) = table
            .iter()
            .enumerate()
            .filter(|(_, s)| rest[at..].starts_with(s))
            .fold(None, |best: Option<(usize, usize)>, (i, s)| match best {
                Some((_, len)) if s.len() <= len => best,
                _ => Some((i, s.len())),
            })?;
        at += len;
        Some(index as u32)
    };
    let (l, v, t) = (part(&LEADING)?, part(&VOWEL)?, part(&TRAILING)?);
    (at == rest.len()).then_some(0xac00 + (l * 21 + v) * 28 + t)
}
fn varint(at: &mut usize) -> usize {
    let (mut value, mut shift) = (0, 0);
    loop {
        let byte = DAWG[*at];
        *at += 1;
        value |= usize::from(byte & 0x7f) << shift;
        shift += 7;
        if byte & 0x80 == 0 {
            return value;
        }
    }
}
// The rank of a stored name in the packed graph, walked as CPython's
// _lookup_dawg_packed walks it: a node is a varint of its descendant count and
// final bit; each edge is a varint of the target's offset from the previous
// target, a one-point label bit and a last-edge bit, then the label.
fn position(name: &[u8]) -> Option<usize> {
    let (mut matched, mut node, mut rank) = (0, 0, 0);
    while matched < name.len() {
        let mut edge = node;
        let is_final = varint(&mut edge) & 1 == 1;
        let (mut target, mut first) = (edge, true);
        loop {
            let code = varint(&mut edge);
            if code == 0 && first {
                return None;
            }
            first = false;
            target += code >> 2;
            let size = if code & 2 != 0 {
                1
            } else {
                edge += 1;
                usize::from(DAWG[edge - 1])
            };
            let label = &DAWG[edge..edge + size];
            edge += size;
            if size == 1 || matched + size <= name.len() {
                if *label == name[matched..matched + size] {
                    rank += usize::from(is_final);
                    matched += size;
                    node = target;
                    break;
                }
                if label[0] == name[matched] {
                    return None;
                }
            }
            if code & 1 == 1 {
                return None;
            }
            let mut count = target;
            rank += varint(&mut count) >> 1;
        }
    }
    let mut at = node;
    (varint(&mut at) & 1 == 1).then_some(rank)
}
#[cfg(test)]
mod tests {
    use super::lookup;
    fn name(s: &str) -> Option<u32> {
        lookup(&s.chars().map(u32::from).collect::<Vec<_>>())
    }
    #[test]
    fn names_resolve_as_cpython_3_14_4_resolves_them() {
        for (s, point) in [
            ("DIGIT ONE", Some(0x31)),
            ("digit one", Some(0x31)),
            ("LINE FEED", Some(10)),
            ("lf", Some(10)),
            ("NULL", Some(0)),
            ("NUL", Some(0)),
            ("BYTE ORDER MARK", Some(0xfeff)),
            ("LATIN CAPITAL LETTER GHA", Some(0x1a2)),
            ("HANGUL SYLLABLE GA", Some(0xac00)),
            ("hangul syllable ga", Some(0xac00)),
            ("HANGUL SYLLABLE HIH", Some(0xd7a3)),
            ("HANGUL SYLLABLE GGAG", Some(0xae4d)),
            ("CJK UNIFIED IDEOGRAPH-4E00", Some(0x4e00)),
            ("cjk unified ideograph-4e00", Some(0x4e00)),
            ("CJK UNIFIED IDEOGRAPH-323AF", Some(0x323af)),
            ("TANGUT IDEOGRAPH-18D08", Some(0x18d08)),
            ("tangut ideograph-17000", Some(0x17000)),
            ("CJK COMPATIBILITY IDEOGRAPH-F900", Some(0xf900)),
            ("KEYCAP DIGIT ONE", None),
            ("BERIA ERFE CAPITAL LETTER ARKAB", None),
            ("CJK UNIFIED IDEOGRAPH-04E00", None),
            ("CJK UNIFIED IDEOGRAPH-+4E00", None),
            ("CJK UNIFIED IDEOGRAPH-323B0", None),
            ("CJK UNIFIED IDEOGRAPH-17000", None),
            ("TANGUT IDEOGRAPH-187F8", None),
            ("TANGUT IDEOGRAPH-4E00", None),
            ("HANGUL SYLLABLE GAX", None),
            ("DIGIT  ONE", None),
            (" DIGIT ONE", None),
            ("DIGIT ON", None),
            ("DIGIT ONES", None),
            ("NOT A UNICODE NAME", None),
            ("X_Y", None),
        ] {
            assert_eq!(name(s), point, "{s}");
        }
    }
}
