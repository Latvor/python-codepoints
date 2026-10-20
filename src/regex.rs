//! Checked projection of code-point regexes into a scalar-only regex engine.
//! Surrogates occupy collision-free private-use slots for one match operation.
//! Literal/range classes are translated in the original code-point domain; no
//! replacement character or original scalar is ever aliased to a surrogate.
use crate::PyString;
use std::{collections::BTreeSet, ops::Range};
pub type Result<T> = std::result::Result<T, String>;
#[derive(Clone, Debug)]
pub struct Regex {
    pattern: String,
}
#[derive(Clone, Debug)]
pub struct Captures(pub Vec<Option<Range<usize>>>);
impl Captures {
    pub fn get(&self, n: usize) -> Option<Range<usize>> {
        self.0.get(n).cloned().flatten()
    }
}
const WORD: &str = r"[\p{L}\p{N}_]";
const SPACE: &str = r"[\p{White_Space}\x1c-\x1f]";
fn unsupported(s: &str) -> String {
    format!("unsupported code-point regex: {s}")
}
fn flag_specs(pattern: &str) -> Vec<(String, bool)> {
    let p: Vec<char> = pattern.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    let mut class = false;
    while i < p.len() {
        if p[i] == '\\' {
            i += 2;
            continue;
        }
        if p[i] == '[' {
            class = true
        } else if p[i] == ']' {
            class = false
        }
        if !class && p[i] == '(' && p.get(i + 1) == Some(&'?') {
            let start = i + 2;
            let mut end = start;
            while p.get(end).is_some_and(|c| "imsxauL-".contains(*c)) {
                end += 1
            }
            if end > start && p.get(end).is_some_and(|c| *c == ')' || *c == ':') {
                out.push((p[start..end].iter().collect(), p[end] == ':'))
            }
        }
        i += 1;
    }
    out
}
fn global_flags(pattern: &str) -> String {
    flag_specs(pattern).into_iter().map(|(s, _)| s).collect()
}
impl Regex {
    pub fn new(pattern: &str) -> Result<Self> {
        let this = Self {
            pattern: pattern.into(),
        };
        this.engine(&PyString::default())?;
        Ok(this)
    }
    pub fn as_str(&self) -> &str {
        &self.pattern
    }
    fn engine(&self, text: &PyString) -> Result<(fancy_regex::Regex, String)> {
        // Extended/scoped/ASCII/locale flags and named Unicode escapes are
        // deliberately refused rather than assigned a different character model.
        let specs = flag_specs(&self.pattern);
        if specs
            .iter()
            .any(|(s, _)| s.chars().any(|c| !"ims".contains(c)))
        {
            return Err(unsupported(
                "extended, ASCII, locale, Unicode or disabled flags",
            ));
        }
        if specs.iter().any(|(_, scoped)| *scoped) {
            return Err(unsupported("scoped flags"));
        }
        let flags = global_flags(&self.pattern);
        if text.has_lone()
            && flags.contains('i')
            && text
                .points()
                .iter()
                .any(|p| [0x130, 0x131, 0x17f, 0x212a].contains(p))
        {
            return Err(unsupported(
                "case-insensitive special-fold scalars together with isolated surrogates",
            ));
        }
        let mut occupied: BTreeSet<u32> = text.points().iter().copied().collect();
        occupied.extend(self.pattern.chars().map(u32::from));
        let p: Vec<char> = self.pattern.chars().collect();
        let mut i = 0;
        while i < p.len() {
            if p[i] == '\\' && i + 1 < p.len() && matches!(p[i + 1], 'u' | 'U' | 'x') {
                let mut j = i + 1;
                if let Ok(point) = escaped_point(&p, &mut j) {
                    occupied.insert(point);
                    i = j;
                    continue;
                }
            }
            i += 1
        }
        let mut base = 0xf0000;
        loop {
            if base + 2047 > 0x10fffd {
                return Err(unsupported("no collision-free scalar alphabet"));
            }
            if let Some(p) = occupied.range(base..base + 2048).next().copied() {
                base = p + 1
            } else {
                break;
            }
        }
        let mut pattern = String::new();
        let mut i = 0;
        let multiline = flags.contains('m');
        while i < p.len() {
            let c = p[i];
            i += 1;
            match c {
                '[' => pattern.push_str(&class(&p, &mut i, base)?),
                '\\' => {
                    let c = *p.get(i).ok_or_else(|| unsupported("trailing escape"))?;
                    match c {
                        'u' | 'U' | 'x' => {
                            let point = escaped_point(&p, &mut i)?;
                            literal(&mut pattern, point, base)
                        }
                        'w' | 'W' | 'd' | 'D' | 's' | 'S' => {
                            i += 1;
                            pattern.push_str(&category(c));
                        }
                        'b' => {
                            i += 1;
                            pattern.push_str(&format!(
                                "(?:(?<={WORD})(?!{WORD})|(?<!{WORD})(?={WORD}))"
                            ))
                        }
                        'B' => {
                            i += 1;
                            pattern.push_str(&format!(
                                "(?:(?<={WORD})(?={WORD})|(?<!{WORD})(?!{WORD}))"
                            ))
                        }
                        'Z' => {
                            i += 1;
                            pattern.push_str(r"\z")
                        }
                        'a' => {
                            i += 1;
                            pattern.push_str(r"\x07")
                        }
                        'v' => {
                            i += 1;
                            pattern.push_str(r"\x0b")
                        }
                        'N' | 'p' | 'P' | 'k' | 'g' => {
                            return Err(unsupported(
                                "named Unicode, Unicode property or alternate backreference escape",
                            ));
                        }
                        '0'..='7'
                            if c == '0'
                                || (i + 2 < p.len()
                                    && p[i..i + 3].iter().all(|c| ('0'..='7').contains(c))) =>
                        {
                            let mut point = 0;
                            for _ in 0..3 {
                                if let Some(c) = p.get(i).and_then(|c| c.to_digit(8)) {
                                    point = point * 8 + c;
                                    i += 1
                                } else {
                                    break;
                                }
                            }
                            if point > 255 {
                                return Err(unsupported("octal escape outside byte range"));
                            }
                            literal(&mut pattern, point, base)
                        }
                        _ => {
                            i += 1;
                            pattern.push('\\');
                            pattern.push(c)
                        }
                    }
                }
                '$' => pattern.push_str(if multiline {
                    r"(?=\n|\z)"
                } else {
                    r"(?:\z|(?=\n\z))"
                }),
                _ => pattern.push(c),
            }
        }
        let engine = fancy_regex::Regex::new(&pattern)
            .map_err(|e| format!("invalid code-point regex: {e}"))?;
        let encoded = text.points().iter().map(|p| map(*p, base)).collect();
        Ok((engine, encoded))
    }
    pub fn captures(&self, text: &PyString) -> Result<Option<Captures>> {
        let (regex, encoded) = self.engine(text)?;
        regex
            .captures(&encoded)
            .map(|c| c.map(|c| capture(&c, &encoded)))
            .map_err(|e| e.to_string())
    }
    pub fn captures_all(&self, text: &PyString) -> Result<Vec<Captures>> {
        let (regex, encoded) = self.engine(text)?;
        regex
            .captures_iter(&encoded)
            .map(|c| c.map(|c| capture(&c, &encoded)).map_err(|e| e.to_string()))
            .collect()
    }
    pub fn find(&self, text: &PyString) -> Result<Option<Range<usize>>> {
        Ok(self.captures(text)?.and_then(|c| c.get(0)))
    }
    pub fn find_all(&self, text: &PyString) -> Result<Vec<Range<usize>>> {
        Ok(self
            .captures_all(text)?
            .into_iter()
            .filter_map(|c| c.get(0))
            .collect())
    }
    pub fn is_match(&self, text: &PyString) -> Result<bool> {
        Ok(self.find(text)?.is_some())
    }
}
fn capture(c: &fancy_regex::Captures<'_>, text: &str) -> Captures {
    Captures(
        (0..c.len())
            .map(|n| {
                c.get(n)
                    .map(|m| text[..m.start()].chars().count()..text[..m.end()].chars().count())
            })
            .collect(),
    )
}
fn map(p: u32, base: u32) -> char {
    char::from_u32(if (0xd800..=0xdfff).contains(&p) {
        base + p - 0xd800
    } else {
        p
    })
    .unwrap()
}
fn literal(out: &mut String, p: u32, base: u32) {
    out.push_str(&format!(r"\x{{{:x}}}", map(p, base) as u32))
}
fn escaped_point(p: &[char], i: &mut usize) -> Result<u32> {
    let count = match p[*i] {
        'u' => 4,
        'U' => 8,
        'x' => 2,
        _ => unreachable!(),
    };
    *i += 1;
    let mut point = 0u32;
    for _ in 0..count {
        point = point
            .checked_mul(16)
            .and_then(|n| p.get(*i).and_then(|c| c.to_digit(16)).map(|d| n + d))
            .ok_or_else(|| unsupported("hexadecimal escape"))?;
        *i += 1
    }
    if point > 0x10ffff {
        return Err(unsupported("code point out of range"));
    }
    Ok(point)
}
fn category(c: char) -> String {
    match c {
        'w' => WORD.into(),
        'W' => format!("[^{body}]", body = &WORD[1..WORD.len() - 1]),
        'd' => r"\p{Nd}".into(),
        'D' => r"\P{Nd}".into(),
        's' => SPACE.into(),
        'S' => format!("[^{body}]", body = &SPACE[1..SPACE.len() - 1]),
        _ => unreachable!(),
    }
}
#[derive(Clone, Copy)]
enum Atom {
    Point(u32),
    Set(char),
    Dash,
}
fn class(p: &[char], i: &mut usize, base: u32) -> Result<String> {
    let negative = p.get(*i) == Some(&'^');
    if negative {
        *i += 1
    }
    let mut atoms = Vec::new();
    let mut closed = false;
    while let Some(c) = p.get(*i).copied() {
        *i += 1;
        if c == ']' && !atoms.is_empty() {
            closed = true;
            break;
        }
        let atom = if c == '\\' {
            let c = *p.get(*i).ok_or_else(|| unsupported("class escape"))?;
            match c {
                'u' | 'U' | 'x' => Atom::Point(escaped_point(p, i)?),
                'w' | 'W' | 'd' | 'D' | 's' | 'S' => {
                    *i += 1;
                    Atom::Set(c)
                }
                'a' | 'b' | 'f' | 'n' | 'r' | 't' | 'v' => {
                    *i += 1;
                    Atom::Point(match c {
                        'a' => 7,
                        'b' => 8,
                        'f' => 12,
                        'n' => 10,
                        'r' => 13,
                        't' => 9,
                        'v' => 11,
                        _ => unreachable!(),
                    })
                }
                'N' | 'p' | 'P' => {
                    return Err(unsupported(
                        "named Unicode or Unicode property class escape",
                    ));
                }
                c if c.is_ascii_alphabetic() || c.is_ascii_digit() => {
                    return Err(unsupported("class escape"));
                }
                _ => {
                    *i += 1;
                    Atom::Point(c as u32)
                }
            }
        } else if c == '-' {
            Atom::Dash
        } else {
            Atom::Point(c as u32)
        };
        atoms.push(atom);
    }
    if !closed {
        return Err(unsupported("unterminated class"));
    }
    let mut body = String::new();
    let mut i = 0;
    while i < atoms.len() {
        if i + 2 < atoms.len()
            && matches!(atoms[i + 1], Atom::Dash)
            && let (Atom::Point(a), Atom::Point(b)) = (atoms[i], atoms[i + 2])
        {
            if a > b {
                return Err(unsupported("reversed class range"));
            }
            range(&mut body, a, b, base);
            i += 3;
            continue;
        }
        match atoms[i] {
            Atom::Point(p) => range(&mut body, p, p, base),
            Atom::Dash => range(&mut body, 45, 45, base),
            Atom::Set(c) => body.push_str(&category(c)),
        }
        i += 1;
    }
    Ok(format!("[{}{body}]", if negative { "^" } else { "" }))
}
fn range(out: &mut String, low: u32, high: u32, base: u32) {
    // Split before mapping so a surrogate range never turns into the range
    // between its temporary scalar alphabet and an unrelated real scalar.
    let spans = [(low, high.min(0xd7ff)), (low.max(0xe000), high)];
    for (a, b) in spans {
        if a > b {
            continue;
        }
        for (a, b) in [(a, b.min(base.saturating_sub(1))), (a.max(base + 2048), b)] {
            if a <= b {
                out.push_str(&format!(r"\x{{{a:x}}}-\x{{{b:x}}}"))
            }
        }
    }
    let (a, b) = (low.max(0xd800), high.min(0xdfff));
    if a <= b {
        let (a, b) = (base + a - 0xd800, base + b - 0xd800);
        out.push_str(&format!(r"\x{{{a:x}}}-\x{{{b:x}}}"))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lone_units_are_not_replacement_characters() {
        for p in [0xd800, 0xdfff] {
            let text = PyString::from_points(vec![p]).unwrap();
            for pattern in ["�", r"\w", r"\d", r"\s", r"[\ue000-\uffff]"] {
                assert!(
                    !Regex::new(pattern).unwrap().is_match(&text).unwrap(),
                    "{pattern}"
                )
            }
            for pattern in [
                ".",
                r"\W",
                r"\D",
                r"\S",
                r"[\ud800-\udfff]",
                r"[^�]",
                r"(?<=^).(?=$)",
                r"(.)\1?",
            ] {
                assert!(
                    Regex::new(pattern).unwrap().is_match(&text).unwrap(),
                    "{pattern}"
                )
            }
        }
    }
    #[test]
    fn encoding_is_injective_and_matches_original_ranges() {
        let text = PyString::from_points(vec![0xf0000, 0xd800, 0xfffd]).unwrap();
        let captures = Regex::new(r"([\ud800-\ue000])")
            .unwrap()
            .captures(&text)
            .unwrap()
            .unwrap();
        assert_eq!(captures.get(1), Some(1..2));
        assert!(Regex::new(r"\U000f0000").unwrap().is_match(&text).unwrap());
    }
    #[test]
    fn unsupported_features_are_errors() {
        assert!(Regex::new(r"\N{REPLACEMENT CHARACTER}").is_err());
        assert!(Regex::new("(?a)\\w").is_err());
    }
}
