//! A parsed, explicitly bounded Python regex dialect, with reusable engines.
mod cache;
mod names;
mod parser;
use crate::{PyString, unicode};
use cache::Lru;
use parser::{Node, Parsed};
use std::{
    collections::BTreeSet,
    ops::Range,
    sync::{Arc, Mutex, OnceLock},
};
pub type Result<T> = std::result::Result<T, String>;
fn unsupported(s: &str) -> String {
    format!("unsupported code-point regex: {s}")
}
fn invalid(s: &str) -> String {
    format!("invalid code-point regex: {s}")
}
#[derive(Clone, Debug)]
pub struct Regex(Arc<Compiled>);
#[derive(Debug)]
struct Compiled {
    pattern: String,
    parsed: Parsed,
    pattern_has_lone: bool,
    ascii: Option<Arc<Engines>>,
    scalar: OnceLock<Result<Arc<Engines>>>,
    translated: Mutex<Lru<u32, Arc<Engines>, 2>>,
}
#[derive(Debug)]
struct Engines {
    engine: fancy_regex::Regex,
    pattern: String,
    nonempty: OnceLock<Result<fancy_regex::Regex>>,
}
#[derive(Clone, Debug)]
pub struct Captures(pub Vec<Option<Range<usize>>>);
impl Captures {
    pub fn get(&self, n: usize) -> Option<Range<usize>> {
        self.0.get(n).cloned().flatten()
    }
}
#[derive(Debug)]
enum Alphabet {
    Contiguous(u32),
    Sparse(Box<[u32; 2048]>),
}
impl Alphabet {
    fn select(occupied: &BTreeSet<u32>) -> Result<Self> {
        for &(band_start, band_end) in &[(0xf0000u32, 0x10fffdu32), (0x40000u32, 0xdfffdu32)] {
            let mut base = band_start;
            while base + 2047 <= band_end {
                if let Some(p) = occupied.range(base..base + 2048).next() {
                    base = *p + 1;
                } else {
                    return Ok(Self::Contiguous(base));
                }
            }
        }
        // All 384 contiguous 2048-point windows across planes 15-16 and unassigned
        // planes 4-13 are punctured; allocate 2048 free scalars in ascending order.
        let mut table = Box::new([0u32; 2048]);
        let mut filled = 0usize;
        for &(band_start, band_end) in &[(0x40000u32, 0xdfffdu32), (0xf0000u32, 0x10fffdu32)] {
            for p in band_start..=band_end {
                if !occupied.contains(&p) {
                    table[filled] = p;
                    filled += 1;
                    if filled == 2048 {
                        return Ok(Self::Sparse(table));
                    }
                }
            }
        }
        Err(unsupported("no collision-free scalar alphabet"))
    }
    fn map_surrogate(&self, p: u32) -> u32 {
        let idx = (p - 0xd800) as usize;
        match self {
            Self::Contiguous(base) => base + idx as u32,
            Self::Sparse(table) => table[idx],
        }
    }
}
fn format_pattern_spelling(points: &[u32]) -> String {
    let mut out = String::with_capacity(points.len());
    let mut backslashes = 0usize;
    for &p in points {
        if (0xd800..=0xdfff).contains(&p) {
            if backslashes % 2 == 1 {
                // `\` + lone surrogate escapes that surrogate as a literal point in
                // parser::escape(); replace with `\U0000xxxx` so `as_str()` never
                // collides with literal `\\uXXXX` and recompiles identically.
                out.pop();
                out.push_str(&format!(r"\U{p:08x}"));
            } else {
                out.push_str(&format!(r"\u{p:04x}"));
            }
            backslashes = 0;
        } else {
            let c = char::from_u32(p).expect("non-surrogate Unicode code point");
            out.push(c);
            if p == u32::from(b'\\') {
                backslashes += 1;
            } else {
                backslashes = 0;
            }
        }
    }
    out
}
impl Engines {
    fn new(pattern: String) -> Result<Self> {
        Ok(Self {
            engine: fancy_regex::Regex::new(&pattern).map_err(|e| unsupported(&e.to_string()))?,
            pattern,
            nonempty: OnceLock::new(),
        })
    }
    fn retry(&self) -> Result<&fancy_regex::Regex> {
        self.nonempty
            .get_or_init(|| {
                fancy_regex::Regex::new(&format!(r"(?:{})(?!\G)", self.pattern))
                    .map_err(|e| unsupported(&e.to_string()))
            })
            .as_ref()
            .map_err(Clone::clone)
    }
}
impl Regex {
    pub fn new(pattern: &str) -> Result<Self> {
        Self::new_points(&pattern.into())
    }
    pub fn new_points(pattern: &PyString) -> Result<Self> {
        {
            let mut cache = pattern_cache()
                .lock()
                .map_err(|_| unsupported("poisoned regex cache"))?;
            if let Some(compiled) = cache.get(pattern) {
                return Ok(Self(compiled));
            }
        }
        let parsed = Parsed::new(pattern)?;
        if parsed.flags.i
            && parsed
                .literals
                .iter()
                .any(|p| unicode::SPECIAL_FOLDS.binary_search(p).is_ok())
        {
            return Err(unsupported(
                "case-insensitive special-fold character in pattern",
            ));
        }
        {
            let mut cache = pattern_cache()
                .lock()
                .map_err(|_| unsupported("poisoned regex cache"))?;
            if let Some(existing) = cache.get(pattern) {
                return Ok(Self(existing));
            }
            cache.make_room();
        }
        let pattern_has_lone = parsed.node.has_lone();
        let ascii = if pattern_has_lone {
            None
        } else {
            Some(Arc::new(Engines::new(compile(&parsed, None, true))?))
        };
        let spelling = format_pattern_spelling(pattern.points());
        let compiled = Arc::new(Compiled {
            pattern: spelling,
            parsed,
            pattern_has_lone,
            ascii,
            scalar: OnceLock::new(),
            translated: Mutex::default(),
        });
        let mut cache = pattern_cache()
            .lock()
            .map_err(|_| unsupported("poisoned regex cache"))?;
        if let Some(existing) = cache.get(pattern) {
            return Ok(Self(existing));
        }
        cache.insert(pattern.clone(), compiled.clone());
        Ok(Self(compiled))
    }
    pub fn as_str(&self) -> &str {
        &self.0.pattern
    }
    fn check(&self, text: &PyString) -> Result<()> {
        if self.0.parsed.flags.i
            && !text.as_str().is_some_and(str::is_ascii)
            && text
                .points()
                .iter()
                .any(|p| unicode::SPECIAL_FOLDS.binary_search(p).is_ok())
        {
            return Err(unsupported(
                "case-insensitive special-fold character in text",
            ));
        }
        Ok(())
    }
    fn with_text<T>(
        &self,
        text: &PyString,
        f: impl FnOnce(&Engines, &str) -> Result<T>,
    ) -> Result<T> {
        self.check(text)?;
        if !text.has_lone() && !self.0.pattern_has_lone {
            let text = text
                .as_str()
                .ok_or_else(|| invalid("scalar text invariant"))?;
            if text.is_ascii() {
                let engine = self
                    .0
                    .ascii
                    .as_ref()
                    .ok_or_else(|| invalid("ascii engine invariant"))?;
                return f(engine, text);
            }
            let engine = self
                .0
                .scalar
                .get_or_init(|| Engines::new(compile(&self.0.parsed, None, false)).map(Arc::new))
                .as_ref()
                .map_err(Clone::clone)?;
            return f(engine, text);
        }
        let mut occupied: BTreeSet<u32> = text.points().iter().copied().collect();
        let mut points = Vec::new();
        self.0.parsed.node.literals(&mut points);
        occupied.extend(points);
        let alphabet = Alphabet::select(&occupied)?;
        let engine = match &alphabet {
            Alphabet::Contiguous(base) => {
                let cached = {
                    let mut cache = self
                        .0
                        .translated
                        .lock()
                        .map_err(|_| unsupported("poisoned alphabet cache"))?;
                    if let Some(engine) = cache.get(base) {
                        Some(engine)
                    } else {
                        cache.make_room();
                        None
                    }
                };
                if let Some(engine) = cached {
                    engine
                } else {
                    let built = Arc::new(Engines::new(compile(
                        &self.0.parsed,
                        Some(&alphabet),
                        false,
                    ))?);
                    let mut cache = self
                        .0
                        .translated
                        .lock()
                        .map_err(|_| unsupported("poisoned alphabet cache"))?;
                    if let Some(existing) = cache.get(base) {
                        existing
                    } else {
                        cache.insert(*base, built.clone());
                        built
                    }
                }
            }
            Alphabet::Sparse(_) => Arc::new(Engines::new(compile(
                &self.0.parsed,
                Some(&alphabet),
                false,
            ))?),
        };
        let encoded: String = text
            .points()
            .iter()
            .map(|p| mapped(*p, Some(&alphabet)))
            .collect();
        f(&engine, &encoded)
    }
    pub fn captures(&self, text: &PyString) -> Result<Option<Captures>> {
        self.with_text(text, |e, t| {
            e.engine
                .captures(t)
                .map(|c| c.map(|c| capture(&c, &offsets(t), self.0.parsed.groups + 1)))
                .map_err(|e| e.to_string())
        })
    }
    pub fn captures_all(&self, text: &PyString) -> Result<Vec<Captures>> {
        self.with_text(text, |e, t| {
            let mut out = Vec::new();
            let mut pos = 0;
            let mut retry = false;
            let offsets = offsets(t);
            loop {
                let engine = if retry { e.retry()? } else { &e.engine };
                let Some(c) = engine
                    .captures_from_pos(t, pos)
                    .map_err(|e| e.to_string())?
                else {
                    break;
                };
                let m = c
                    .get(0)
                    .ok_or_else(|| invalid("engine omitted whole match"))?;
                pos = m.end();
                retry = m.start() == m.end();
                out.push(capture(&c, &offsets, self.0.parsed.groups + 1));
            }
            Ok(out)
        })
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
        self.with_text(text, |e, t| e.engine.is_match(t).map_err(|e| e.to_string()))
    }
}
type PatternCache = Lru<PyString, Arc<Compiled>, 16>;
fn pattern_cache() -> &'static Mutex<PatternCache> {
    static CACHE: OnceLock<Mutex<PatternCache>> = OnceLock::new();
    CACHE.get_or_init(Mutex::default)
}
fn offsets(text: &str) -> Vec<usize> {
    if text.is_ascii() {
        Vec::new()
    } else {
        text.char_indices()
            .map(|(i, _)| i)
            .chain([text.len()])
            .collect()
    }
}
fn capture(c: &fancy_regex::Captures<'_>, offsets: &[usize], arity: usize) -> Captures {
    let point = |byte| {
        if offsets.is_empty() {
            byte
        } else {
            offsets.binary_search(&byte).unwrap()
        }
    };
    Captures(
        (0..arity)
            .map(|n| {
                if n < c.len() {
                    c.get(n).map(|m| point(m.start())..point(m.end()))
                } else {
                    None
                }
            })
            .collect(),
    )
}
fn mapped(p: u32, alphabet: Option<&Alphabet>) -> char {
    char::from_u32(if (0xd800..=0xdfff).contains(&p) {
        alphabet.map_or(0xf0000 + p - 0xd800, |a| a.map_surrogate(p))
    } else {
        p
    })
    .unwrap()
}
fn point(out: &mut String, p: u32, alphabet: Option<&Alphabet>) {
    out.push_str(&format!(r"\x{{{:x}}}", mapped(p, alphabet) as u32))
}
fn category_ranges(c: char) -> Vec<(u32, u32)> {
    let ranges = match c.to_ascii_lowercase() {
        'w' => unicode::WORD,
        'd' => unicode::DIGIT,
        's' => unicode::SPACE,
        _ => unreachable!(),
    };
    if c.is_ascii_lowercase() {
        ranges.to_vec()
    } else {
        let mut out = Vec::new();
        let mut start = 0;
        for (a, b) in ranges {
            if start < *a {
                out.push((start, *a - 1))
            }
            start = *b + 1
        }
        if start <= 0x10ffff {
            out.push((start, 0x10ffff))
        }
        out
    }
}
fn ranges(out: &mut String, rs: &[(u32, u32)], neg: bool, alphabet: Option<&Alphabet>, ascii: bool) {
    let mut body = String::new();
    for &(low, high) in rs {
        let high = if ascii { high.min(127) } else { high };
        for (a, b) in [(low, high.min(0xd7ff)), (low.max(0xe000), high)] {
            if a > b {
                continue;
            }
            match alphabet {
                None => body.push_str(&format!(r"\x{{{a:x}}}-\x{{{b:x}}}")),
                Some(Alphabet::Contiguous(base)) => {
                    for (lo, hi) in [(a, b.min(*base - 1)), (a.max(*base + 2048), b)] {
                        if lo <= hi {
                            body.push_str(&format!(r"\x{{{lo:x}}}-\x{{{hi:x}}}"));
                        }
                    }
                }
                Some(Alphabet::Sparse(table)) => {
                    let mut cur = a;
                    let start_idx = table.partition_point(|&x| x < a);
                    for &excluded in &table[start_idx..] {
                        if excluded > b {
                            break;
                        }
                        if cur < excluded {
                            body.push_str(&format!(r"\x{{{cur:x}}}-\x{{{:x}}}", excluded - 1));
                        }
                        cur = excluded + 1;
                    }
                    if cur <= b {
                        body.push_str(&format!(r"\x{{{cur:x}}}-\x{{{b:x}}}"));
                    }
                }
            }
        }
        if let Some(alphabet) = alphabet {
            let (a, b) = (low.max(0xd800), high.min(0xdfff));
            if a <= b {
                match alphabet {
                    Alphabet::Contiguous(base) => body.push_str(&format!(
                        r"\x{{{:x}}}-\x{{{:x}}}",
                        base + a - 0xd800,
                        base + b - 0xd800
                    )),
                    Alphabet::Sparse(table) => {
                        let slice = &table[(a - 0xd800) as usize..=(b - 0xd800) as usize];
                        let mut run_lo = slice[0];
                        let mut run_hi = slice[0];
                        for &pt in &slice[1..] {
                            if pt == run_hi + 1 {
                                run_hi = pt;
                            } else {
                                body.push_str(&format!(r"\x{{{run_lo:x}}}-\x{{{run_hi:x}}}"));
                                run_lo = pt;
                                run_hi = pt;
                            }
                        }
                        body.push_str(&format!(r"\x{{{run_lo:x}}}-\x{{{run_hi:x}}}"));
                    }
                }
            }
        }
    }
    if body.is_empty() {
        out.push_str(if neg { r"(?s:.)" } else { r"[^\s\S]" })
    } else {
        out.push('[');
        if neg {
            out.push('^')
        }
        out.push_str(&body);
        out.push(']')
    }
}
fn compile(parsed: &Parsed, alphabet: Option<&Alphabet>, ascii: bool) -> String {
    let mut out = String::new();
    if parsed.flags.i {
        out.push_str("(?i)")
    }
    emit(&mut out, &parsed.node, alphabet, ascii);
    out
}
fn category(out: &mut String, c: char, alphabet: Option<&Alphabet>, ascii: bool) {
    out.push_str("(?-i:");
    ranges(out, &category_ranges(c), false, alphabet, ascii);
    out.push(')');
}
fn class(
    out: &mut String,
    negative: bool,
    literals: &[(u32, u32)],
    categories: &[char],
    alphabet: Option<&Alphabet>,
    ascii: bool,
) {
    if categories.is_empty() {
        ranges(out, literals, negative, alphabet, ascii);
        return;
    }
    // A class unions literal folding with case-invariant category predicates.
    // Negative classes complement that union, rather than folding a complement.
    out.push_str(if negative { "(?!(?:" } else { "(?:" });
    let mut branch = false;
    if !literals.is_empty() {
        ranges(out, literals, false, alphabet, ascii);
        branch = true;
    }
    for c in categories {
        if branch {
            out.push('|')
        }
        category(out, *c, alphabet, ascii);
        branch = true;
    }
    out.push_str(if negative { "))(?s:.)" } else { ")" });
}
fn emit(out: &mut String, n: &Node, alphabet: Option<&Alphabet>, ascii: bool) {
    match n {
        Node::Empty => (),
        Node::Point(p) => point(out, *p, alphabet),
        Node::Category(c) => category(out, *c, alphabet, ascii),
        Node::Class(neg, rs, categories) => class(out, *neg, rs, categories, alphabet, ascii),
        Node::Any(s) => out.push_str(if *s { r"(?s:.)" } else { "." }),
        Node::Start(m) => out.push_str(if *m { r"(?m:^)" } else { r"\A" }),
        Node::End(m) => out.push_str(if *m { r"(?=\n|\z)" } else { r"(?:\z|(?=\n\z))" }),
        Node::AbsoluteStart => out.push_str(r"\A"),
        Node::AbsoluteEnd => out.push_str(r"\z"),
        Node::Boundary(positive) => {
            out.push_str("(?-i:");
            let mut word = String::new();
            ranges(&mut word, unicode::WORD, false, alphabet, ascii);
            out.push_str(&if *positive {
                format!("(?:(?<={word})(?!{word})|(?<!{word})(?={word}))")
            } else {
                format!("(?:(?<={word})(?={word})|(?<!{word})(?!{word}))")
            });
            out.push(')');
        }
        Node::Sequence(ns) => {
            out.push_str("(?:");
            for n in ns {
                emit(out, n, alphabet, ascii)
            }
            out.push(')')
        }
        Node::Alternative(ns) => {
            out.push_str("(?:");
            for (i, n) in ns.iter().enumerate() {
                if i > 0 {
                    out.push('|')
                }
                emit(out, n, alphabet, ascii)
            }
            out.push(')')
        }
        Node::Group(_, n) => {
            out.push('(');
            emit(out, n, alphabet, ascii);
            out.push(')')
        }
        Node::Look(kind, n) => {
            out.push('(');
            out.push_str(kind);
            emit(out, n, alphabet, ascii);
            out.push(')')
        }
        Node::Repeat(n, a, b, lazy) => {
            out.push_str("(?:");
            emit(out, n, alphabet, ascii);
            out.push(')');
            out.push_str(&match b {
                Some(b) if a == b => format!("{{{a}}}"),
                Some(b) => format!("{{{a},{b}}}"),
                None => format!("{{{a},}}"),
            });
            if *lazy {
                out.push('?')
            }
        }
        Node::Backref(n) => out.push_str(&format!(r"\{n}")),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    /// Builds `pattern` outside the process pattern cache, so no other test can
    /// reach the instance or its translated alphabet cache.
    fn unshared(pattern: &str) -> Regex {
        let pattern: PyString = pattern.into();
        let parsed = Parsed::new(&pattern).unwrap();
        let pattern_has_lone = parsed.node.has_lone();
        let ascii = (!pattern_has_lone)
            .then(|| Arc::new(Engines::new(compile(&parsed, None, true)).unwrap()));
        Regex(Arc::new(Compiled {
            pattern: format_pattern_spelling(pattern.points()),
            parsed,
            pattern_has_lone,
            ascii,
            scalar: OnceLock::new(),
            translated: Mutex::default(),
        }))
    }
    #[test]
    fn compiled_scalar_and_alphabet_engines_are_reused() {
        let a = Regex::new("cache.").unwrap();
        let b = a.clone();
        assert!(Arc::ptr_eq(&a.0, &b.0));
        assert!(a.is_match(&"cachex".into()).unwrap());
        assert!(a.0.scalar.get().is_none());
        assert!(a.is_match(&"cacheé".into()).unwrap());
        let scalar = a.0.scalar.get().unwrap().as_ref().unwrap().clone();
        assert!(b.is_match(&"cacheé".into()).unwrap());
        assert!(Arc::ptr_eq(
            &scalar,
            b.0.scalar.get().unwrap().as_ref().unwrap()
        ));
        assert!(a.0.translated.lock().unwrap().is_empty());
        let text = PyString::from_points(vec![99, 97, 99, 104, 101, 0xd800]).unwrap();
        assert!(a.is_match(&text).unwrap());
        let first =
            a.0.translated
                .lock()
                .unwrap()
                .values()
                .next()
                .unwrap()
                .clone();
        assert!(b.is_match(&text).unwrap());
        let cache = b.0.translated.lock().unwrap();
        assert_eq!(cache.len(), 1);
        assert!(Arc::ptr_eq(&first, cache.values().next().unwrap()));
    }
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
        assert_eq!(
            Regex::new(r"([\ud800-\ue000])")
                .unwrap()
                .captures(&text)
                .unwrap()
                .unwrap()
                .get(1),
            Some(1..2)
        );
        assert!(Regex::new(r"\U000f0000").unwrap().is_match(&text).unwrap());
    }
    #[test]
    fn unsupported_features_are_errors() {
        for p in [
            r"\N{REPLACEMENT CHARACTER}",
            r"(?a)\w",
            r"(?i:a)",
            r"a++",
            r"(?>a)",
            r"(?P<name>a)",
            r"(a)(?<=\1)b",
        ] {
            assert!(Regex::new(p).is_err(), "{p}")
        }
    }
    #[test]
    fn translated_cache_is_bounded_and_promotes_hits() {
        // Other tests compile "." too and would share a cached instance, whose
        // translated cache they could reorder between these accesses.
        let regex = unshared(".");
        let texts: Vec<_> = (0..3)
            .map(|n| PyString::from_points(vec![0xd800, 0xf0000 + n]).unwrap())
            .collect();
        for i in [0, 1, 0, 2] {
            assert!(regex.is_match(&texts[i]).unwrap())
        }
        let mut cache = regex.0.translated.lock().unwrap();
        assert_eq!(cache.len(), 2);
        assert!(cache.get(&0xf0002).is_none());
        assert!(cache.get(&0xf0001).is_some());
        assert!(cache.get(&0xf0003).is_some());
    }
    #[test]
    fn process_pattern_cache_has_an_entry_bound() {
        for i in 0..48 {
            Regex::new(&format!("bounded-cache-{i}")).unwrap();
            assert!(pattern_cache().lock().unwrap().len() <= 16)
        }
    }
    #[test]
    fn miss_evicts_lru_before_compile_releases_ref() {
        let mut cache = Lru::<u32, Arc<u32>, 2>::default();
        let a = Arc::new(10);
        let b = Arc::new(20);
        cache.insert(1, a.clone());
        cache.insert(2, b.clone());
        assert_eq!(Arc::strong_count(&a), 2);
        // Simulate a miss path: make_room() releases the cached Arc before compiling.
        assert!(cache.get(&3).is_none());
        cache.make_room();
        assert_eq!(cache.len(), 1);
        assert_eq!(Arc::strong_count(&a), 1);
        // Also verify Alphabet::select picks plane 4 when planes 15-16 are punctured.
        let mut occ = BTreeSet::new();
        for k in 0..64 {
            occ.insert(0xf0000 + 2048 * k);
        }
        match Alphabet::select(&occ).unwrap() {
            Alphabet::Contiguous(base) => assert_eq!(base, 0x40000),
            other => panic!("expected plane-4 contiguous window, got {other:?}"),
        }
    }
}
