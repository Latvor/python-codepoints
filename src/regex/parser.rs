//! The sole grammar: code generation never rescans pattern text.
use super::{Result, invalid, unsupported};
use crate::PyString;
#[derive(Clone, Debug)]
pub(super) enum Node {
    Empty,
    Point(u32),
    Category(char),
    Class(bool, Vec<(u32, u32)>, Vec<char>),
    Any(bool),
    Start(bool),
    End(bool),
    AbsoluteStart,
    AbsoluteEnd,
    Boundary(bool),
    Sequence(Vec<Node>),
    Alternative(Vec<Node>),
    Group(usize, Box<Node>),
    Look(&'static str, Box<Node>),
    Repeat(Box<Node>, usize, Option<usize>, bool),
    Backref(usize),
}
// Python reserves u32::MAX as the unbounded-repeat sentinel.
const MAX_REPEAT: usize = (u32::MAX - 1) as usize;

#[derive(Clone, Copy, Default)]
struct Analysis {
    nullable: bool,
    captures: bool,
    nullable_capture: bool,
    max_min_bytes: usize,
}
impl Node {
    // Fixed width in code points. A capture group or backreference takes the
    // width recorded in `refs` when its group closed, indexed by group number,
    // so each query visits a node at most once and stops at closed groups.
    pub fn width(&self, refs: &[Option<usize>]) -> Option<usize> {
        match self {
            Self::Empty
            | Self::Start(_)
            | Self::End(_)
            | Self::AbsoluteStart
            | Self::AbsoluteEnd
            | Self::Boundary(_)
            | Self::Look(..) => Some(0),
            Self::Point(_) | Self::Category(_) | Self::Class(..) | Self::Any(_) => Some(1),
            Self::Sequence(ns) => ns
                .iter()
                .try_fold(0usize, |sum, n| sum.checked_add(n.width(refs)?)),
            Self::Alternative(ns) => {
                // The first branch sets the width the others must match.
                let (first, rest) = ns.split_first()?;
                let w = first.width(refs)?;
                rest.iter().all(|n| n.width(refs) == Some(w)).then_some(w)
            }
            // Exactly zero repetitions consume nothing, whatever the child.
            Self::Repeat(_, _, Some(0), _) => Some(0),
            Self::Repeat(n, a, b, _) => match (n.width(refs), b) {
                (Some(0), _) => Some(0),
                (Some(w), Some(b)) if a == b => w.checked_mul(*a),
                _ => None,
            },
            Self::Group(g, _) | Self::Backref(g) => refs.get(*g).copied().flatten(),
        }
    }
    pub fn literals(&self, out: &mut Vec<u32>) {
        match self {
            Self::Point(p) => out.push(*p),
            Self::Class(_, rs, _) => {
                for (a, b) in rs {
                    out.push(*a);
                    out.push(*b)
                }
            }
            Self::Sequence(ns) | Self::Alternative(ns) => {
                for n in ns {
                    n.literals(out)
                }
            }
            Self::Group(_, n) | Self::Look(_, n) | Self::Repeat(n, ..) => n.literals(out),
            _ => (),
        }
    }
    pub fn has_lone(&self) -> bool {
        let mut points = Vec::new();
        self.literals(&mut points);
        points.iter().any(|p| (0xd800..=0xdfff).contains(p))
    }
    // One postorder admission/nullability walk. Closed groups contribute their
    // facts before any reference; parsing itself performs no nullability walk.
    fn analyze(&self, ignore_case: bool, groups: &mut [Option<(bool, usize)>]) -> Result<Analysis> {
        match self {
            Self::Empty
            | Self::Start(_)
            | Self::End(_)
            | Self::AbsoluteStart
            | Self::AbsoluteEnd
            | Self::Boundary(_) => Ok(Analysis {
                nullable: true,
                ..Analysis::default()
            }),
            Self::Point(_) | Self::Category(_) | Self::Class(..) | Self::Any(_) => Ok(Analysis {
                max_min_bytes: 4,
                ..Analysis::default()
            }),
            Self::Sequence(ns) | Self::Alternative(ns) => {
                let sequence = matches!(self, Self::Sequence(_));
                let mut facts = Analysis {
                    nullable: sequence,
                    ..Analysis::default()
                };
                for n in ns {
                    let child = n.analyze(ignore_case, groups)?;
                    facts.nullable = if sequence {
                        facts.nullable && child.nullable
                    } else {
                        facts.nullable || child.nullable
                    };
                    facts.captures |= child.captures;
                    facts.nullable_capture |= child.nullable_capture;
                    facts.max_min_bytes = if sequence {
                        facts
                            .max_min_bytes
                            .checked_add(child.max_min_bytes)
                            .ok_or_else(|| unsupported("repeat count too large"))?
                    } else {
                        facts.max_min_bytes.max(child.max_min_bytes)
                    };
                }
                Ok(facts)
            }
            Self::Group(number, n) => {
                let mut facts = n.analyze(ignore_case, groups)?;
                *groups
                    .get_mut(*number)
                    .ok_or_else(|| invalid("group number outside syntax tree"))? =
                    Some((facts.nullable, facts.max_min_bytes));
                facts.captures = true;
                facts.nullable_capture |= facts.nullable;
                Ok(facts)
            }
            Self::Look(_, n) => {
                let facts = n.analyze(ignore_case, groups)?;
                Ok(Analysis {
                    nullable: true,
                    max_min_bytes: 0,
                    ..facts
                })
            }
            Self::Backref(number) => {
                if ignore_case {
                    return Err(unsupported("case-insensitive backreference"));
                }
                let (nullable, max_min_bytes) = groups
                    .get(*number)
                    .copied()
                    .flatten()
                    .ok_or_else(|| invalid("reference precedes group analysis"))?;
                Ok(Analysis {
                    nullable,
                    max_min_bytes,
                    ..Analysis::default()
                })
            }
            Self::Repeat(n, min, max, _) => {
                let facts = n.analyze(ignore_case, groups)?;
                if *max == Some(0) && facts.captures {
                    return Err(unsupported("capturing group under zero repeat"));
                }
                if facts.nullable_capture {
                    return Err(unsupported("nullable capturing group inside repetition"));
                }
                if facts.nullable {
                    return Err(unsupported("nullable repetition body"));
                }
                // Legal counts whose product overflows the byte estimate are a
                // resource refusal; the parser rejects reserved and reversed counts.
                let min_bytes = facts
                    .max_min_bytes
                    .checked_mul(*min)
                    .ok_or_else(|| unsupported("repeat count too large"))?;
                if let Some(m) = max {
                    let _ = facts
                        .max_min_bytes
                        .checked_mul(*m)
                        .ok_or_else(|| unsupported("repeat count too large"))?;
                }
                Ok(Analysis {
                    nullable: *min == 0 || facts.nullable,
                    max_min_bytes: min_bytes,
                    ..facts
                })
            }
        }
    }
}
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Flags {
    pub i: bool,
    pub m: bool,
    pub s: bool,
}
#[derive(Debug)]
pub(super) struct Parsed {
    pub node: Node,
    pub flags: Flags,
    pub literals: Vec<u32>,
    pub groups: usize,
}
struct Parser<'a> {
    p: &'a [u32],
    i: usize,
    flags: Flags,
    groups: usize,
    closed: Vec<usize>,
    literals: Vec<u32>,
    depth: usize,
    // The first unsupported construct whose syntax is still checked, and the
    // refusal that stands if a later construct cannot be checked.
    pending: Option<(String, String)>,
    verbose: bool,
    // Fixed widths of closed groups, by group number.
    widths: Vec<Option<usize>>,
    names: Vec<(&'a [u32], usize)>,
    // Groups opened before the outermost enclosing lookbehind.
    lookbehind: Option<usize>,
    // Backreferences parsed so far.
    backrefs: usize,
    // The refusal fixed at the first named escape whose name cannot be judged;
    // later syntax is still checked.
    verdict: Option<String>,
}
impl Parsed {
    pub fn new(pattern: &PyString) -> Result<Self> {
        if pattern.len() > 16384 {
            return Err(unsupported("pattern length exceeds 16384 code points"));
        }
        let mut p = Parser {
            p: pattern.points(),
            i: 0,
            flags: Flags::default(),
            groups: 0,
            closed: Vec::new(),
            literals: Vec::new(),
            depth: 0,
            pending: None,
            verbose: false,
            widths: vec![None],
            names: Vec::new(),
            lookbehind: None,
            backrefs: 0,
            verdict: None,
        };
        loop {
            let (Some(40), Some(63), Some(first)) =
                (p.skip()?, p.at(1), p.at(2).filter(|c| is_flag(*c)))
            else {
                break;
            };
            let start = p.i;
            p.i += 3;
            match p.flag_header(first)? {
                FlagHeader::Global(on) if on & !(FLAG_I | FLAG_M | FLAG_S) != 0 => {
                    return Err(p.undecided(unsupported("extended, ASCII or Unicode flags")));
                }
                FlagHeader::Global(on) => {
                    p.flags.i |= on & FLAG_I != 0;
                    p.flags.m |= on & FLAG_M != 0;
                    p.flags.s |= on & FLAG_S != 0;
                }
                // Parsed as an ordinary group; its refusal stands if a later
                // construct cannot be checked.
                FlagHeader::Scoped(..) => {
                    p.defer(scoped_flags(), scoped_flags());
                    p.i = start;
                    break;
                }
            }
        }
        let node = p.alternative()?;
        if p.i != p.p.len() {
            return Err(invalid("unbalanced parenthesis"));
        }
        // The whole pattern parsed with CPython's checks, so a refusal fixed by a
        // named escape, or else the first deferred refusal, is the result.
        if let Some(verdict) = p.verdict {
            return Err(verdict);
        }
        if let Some((refusal, _)) = p.pending {
            return Err(refusal);
        }
        node.analyze(p.flags.i, &mut vec![None; p.groups + 1])?;
        Ok(Self {
            node,
            flags: p.flags,
            literals: p.literals,
            groups: p.groups,
        })
    }
}
fn misplaced_flags() -> String {
    invalid("global flags not at the start of the expression (scoped flags unsupported)")
}
fn scoped_flags() -> String {
    unsupported("scoped or disabled flags")
}
fn extension() -> String {
    unsupported("group extension (named/atomic/conditional/comment groups)")
}
// CPython's inline flag letters; `a`, `u` and `L` select the pattern type.
const FLAG_I: u8 = 1;
const FLAG_M: u8 = 2;
const FLAG_S: u8 = 4;
const FLAG_X: u8 = 8;
const FLAG_L: u8 = 64;
const TYPE_FLAGS: u8 = 16 | 32 | FLAG_L;
fn flag_bit(c: u32) -> Option<u8> {
    Some(match c {
        105 => FLAG_I,
        109 => FLAG_M,
        115 => FLAG_S,
        120 => FLAG_X,
        97 => 16,
        117 => 32,
        76 => FLAG_L,
        _ => return None,
    })
}
fn is_flag(c: u32) -> bool {
    c == 45 || flag_bit(c).is_some()
}
// An inline flag header, validated as CPython validates a str pattern.
enum FlagHeader {
    // `(?flags)`, with the enabled flags.
    Global(u8),
    // `(?flags:` or `(?flags-flags:`, with the enabled and disabled flags.
    Scoped(u8, u8),
}
impl<'a> Parser<'a> {
    fn peek(&self) -> Option<u32> {
        self.p.get(self.i).copied()
    }
    fn at(&self, n: usize) -> Option<u32> {
        self.p.get(self.i + n).copied()
    }
    fn take(&mut self) -> Option<u32> {
        let p = self.peek();
        if p.is_some() {
            self.i += 1
        }
        p
    }
    // Reads the header after `(?` and its first flag or `-` through the closing
    // `)` or `:`. Validity does not depend on position; the caller decides
    // whether a global header is admitted where it stands.
    fn flag_header(&mut self, first: u32) -> Result<FlagHeader> {
        let mut on = 0;
        let mut next = Some(first);
        while let Some(bit) = next.and_then(flag_bit) {
            if bit == FLAG_L {
                return Err(invalid("locale flag invalid for string pattern"));
            }
            on |= bit;
            if bit & TYPE_FLAGS != 0 && on & TYPE_FLAGS != bit {
                return Err(invalid("flags 'a', 'u' and 'L' are incompatible"));
            }
            next = self.take();
        }
        match next {
            Some(41) => return Ok(FlagHeader::Global(on)),
            Some(58) => return Ok(FlagHeader::Scoped(on, 0)),
            Some(45) => (),
            None => return Err(invalid("missing )")),
            Some(_) => return Err(invalid("unknown flag or missing )")),
        }
        let mut off = 0;
        next = self.take();
        if next.and_then(flag_bit).is_none() {
            return Err(invalid("missing flag"));
        }
        while let Some(bit) = next.and_then(flag_bit) {
            if bit & TYPE_FLAGS != 0 {
                return Err(invalid("cannot turn off flags 'a', 'u' and 'L'"));
            }
            off |= bit;
            next = self.take();
        }
        if next != Some(58) {
            return Err(invalid("missing : for disabled flags"));
        }
        if on & off != 0 {
            return Err(invalid("flag turned on and off"));
        }
        Ok(FlagHeader::Scoped(on, off))
    }
    // Notes an unsupported construct whose syntax is still checked to the end of
    // the pattern. The first one is the result; its fallback is the refusal
    // reported if a later construct cannot be checked.
    fn defer(&mut self, refusal: String, fallback: String) {
        if self.pending.is_none() {
            self.pending = Some((refusal, fallback));
        }
    }
    // Refuses a construct this parser cannot check past, keeping a refusal fixed
    // by an earlier named escape or else any earlier construct's fallback.
    fn undecided(&mut self, refusal: String) -> String {
        if let Some(verdict) = self.verdict.take() {
            return verdict;
        }
        self.pending
            .take()
            .map_or(refusal, |(_, fallback)| fallback)
    }
    // `\N{name}`, after the `N`. The braces are checked as CPython checks them.
    // CPython then looks the name up in its Unicode database, which this parser
    // does not carry: a name outside the Unicode name alphabet cannot be found,
    // and any other name fixes the refusal while later syntax is still checked.
    fn named_escape(&mut self) -> Result<Node> {
        if self.take() != Some(123) {
            return Err(invalid("missing {"));
        }
        let start = self.i;
        let end = loop {
            match self.token()? {
                Some(125) if self.i - 1 > start => break self.i - 1,
                Some(125) => return Err(invalid("missing character name")),
                Some(_) => (),
                None if self.i > start => return Err(invalid("missing }, unterminated name")),
                None => return Err(invalid("missing character name")),
            }
        };
        let name = &self.p[start..end];
        let letter =
            |c: &u32| *c < 128 && ((*c as u8).is_ascii_alphanumeric() || matches!(*c, 32 | 45));
        if !name.iter().all(letter)
            || name.first() == Some(&32)
            || name.last() == Some(&32)
            || name.windows(2).any(|w| w == [32, 32])
        {
            return Err(invalid("undefined character name"));
        }
        if self.verdict.is_none() {
            let verdict = self.undecided(unsupported("named Unicode escape"));
            self.verdict = Some(verdict);
        }
        // Stands for the unknown point: one code point wide and never compiled.
        Ok(Node::Any(true))
    }
    // Takes one CPython token: a backslash pairs with the point after it.
    fn token(&mut self) -> Result<Option<u32>> {
        let c = self.take();
        if c == Some(92) && self.take().is_none() {
            return Err(invalid("bad escape (end of pattern)"));
        }
        Ok(c)
    }
    // Consumes what CPython's item loop passes over without producing an item:
    // verbose whitespace and comments, and comment groups. Returns the next point.
    fn skip(&mut self) -> Result<Option<u32>> {
        loop {
            match self.peek() {
                Some(9..=13 | 32) if self.verbose => self.i += 1,
                Some(35) if self.verbose => while self.token()?.is_some_and(|c| c != 10) {},
                Some(40) if self.at(1) == Some(63) && self.at(2) == Some(35) => {
                    self.i += 3;
                    while self.token()? != Some(41) {
                        if self.peek().is_none() {
                            return Err(invalid("missing ), unterminated comment"));
                        }
                    }
                    self.defer(extension(), extension());
                }
                next => return Ok(next),
            }
        }
    }
    // Reads a group name through `end` as CPython's tokenizer does and judges it
    // as str.isidentifier() would. None is a non-ASCII name it cannot judge.
    fn group_name(&mut self, end: u32) -> Result<Option<&'a [u32]>> {
        let p = self.p;
        let start = self.i;
        let mut escaped = false;
        loop {
            match self.token()? {
                None => return Err(invalid("missing group name or terminator")),
                Some(c) if c == end => break,
                Some(92) => escaped = true,
                Some(_) => (),
            }
        }
        let name = &p[start..self.i - 1];
        let bad = |(k, &c): (usize, &u32)| {
            c < 128
                && !(c == 95
                    || (c as u8).is_ascii_alphabetic()
                    || (k > 0 && (c as u8).is_ascii_digit()))
        };
        if name.is_empty() || escaped || name.iter().enumerate().any(bad) {
            return Err(invalid("bad character in group name"));
        }
        Ok(name.iter().all(|&c| c < 128).then_some(name))
    }
    // `(?P=name)`, checked as CPython checks it.
    fn named_reference(&mut self) -> Result<Node> {
        let number = self
            .group_name(41)?
            .and_then(|name| self.names.iter().find(|(n, _)| *n == name))
            .map(|&(_, g)| g)
            .ok_or_else(|| invalid("unknown group name"))?;
        if !self.closed.contains(&number) {
            return Err(invalid("cannot refer to an open group"));
        }
        self.check_lookbehind_reference(number)?;
        self.defer(extension(), extension());
        self.depth -= 1;
        self.backrefs += 1;
        Ok(Node::Backref(number))
    }
    fn check_lookbehind_reference(&self, number: usize) -> Result<()> {
        if self.lookbehind.is_some_and(|before| number > before) {
            return Err(invalid(
                "cannot refer to group defined in the same lookbehind subpattern",
            ));
        }
        Ok(())
    }
    fn alternative(&mut self) -> Result<Node> {
        let mut out = vec![self.sequence()?];
        while self.peek() == Some(124) {
            self.i += 1;
            out.push(self.sequence()?)
        }
        Ok(if out.len() == 1 {
            out.remove(0)
        } else {
            Node::Alternative(out)
        })
    }
    fn sequence(&mut self) -> Result<Node> {
        let mut out = Vec::new();
        while self.skip()?.is_some_and(|c| c != 41 && c != 124) {
            let n = self.atom()?;
            out.push(self.quantify(n)?)
        }
        Ok(if out.is_empty() {
            Node::Empty
        } else if out.len() == 1 {
            out.remove(0)
        } else {
            Node::Sequence(out)
        })
    }
    fn atom(&mut self) -> Result<Node> {
        if self.peek() == Some(123) && self.braces()?.is_some() {
            return Err(invalid("nothing to repeat"));
        }
        Ok(
            match self.take().ok_or_else(|| invalid("unexpected end"))? {
                91 => self.class()?,
                92 => self.escape(false)?,
                46 => Node::Any(self.flags.s),
                94 => Node::Start(self.flags.m),
                36 => Node::End(self.flags.m),
                40 => self.group()?,
                42 | 43 | 63 => return Err(invalid("nothing to repeat")),
                c => {
                    self.literals.push(c);
                    Node::Point(c)
                }
            },
        )
    }
    fn group(&mut self) -> Result<Node> {
        self.depth += 1;
        if self.depth > 128 {
            return Err(self.undecided(unsupported("group nesting exceeds 128")));
        }
        let mut capture = true;
        let mut look = None;
        let mut name = None;
        let verbose = self.verbose;
        let lookbehind = self.lookbehind;
        let backrefs = self.backrefs;
        if self.peek() == Some(63) {
            self.i += 1;
            capture = false;
            match self.take() {
                Some(58) => (),
                Some(61) => look = Some("?="),
                Some(33) => look = Some("?!"),
                Some(60) => {
                    look = Some(match self.take() {
                        Some(61) => "?<=",
                        Some(33) => "?<!",
                        _ => return Err(invalid("unknown extension ?<")),
                    });
                    if self.lookbehind.is_none() {
                        self.lookbehind = Some(self.groups);
                    }
                }
                Some(c) if is_flag(c) => match self.flag_header(c)? {
                    FlagHeader::Global(_) => return Err(misplaced_flags()),
                    FlagHeader::Scoped(on, off) => {
                        self.defer(scoped_flags(), misplaced_flags());
                        self.verbose = (verbose || on & FLAG_X != 0) && off & FLAG_X == 0;
                    }
                },
                Some(80) => match self.take() {
                    Some(60) => {
                        let Some(n) = self.group_name(62)? else {
                            return Err(self.undecided(extension()));
                        };
                        if self.names.iter().any(|(other, _)| *other == n) {
                            return Err(invalid("redefinition of group name"));
                        }
                        self.defer(extension(), extension());
                        capture = true;
                        name = Some(n);
                    }
                    Some(61) => return self.named_reference(),
                    _ => return Err(invalid("unknown extension ?P")),
                },
                // Atomic group.
                Some(62) => self.defer(extension(), extension()),
                // Conditional group.
                Some(40) => return Err(self.undecided(extension())),
                None => return Err(invalid("unexpected end of pattern")),
                Some(_) => return Err(invalid("unknown extension")),
            }
        }
        let number = if capture {
            self.groups += 1;
            self.widths.push(None);
            if let Some(name) = name {
                self.names.push((name, self.groups));
            }
            Some(self.groups)
        } else {
            None
        };
        let n = self.alternative()?;
        if self.take() != Some(41) {
            return Err(invalid("missing ), unterminated subpattern"));
        }
        self.depth -= 1;
        self.verbose = verbose;
        self.lookbehind = lookbehind;
        if let Some(number) = number {
            self.closed.push(number);
            let width = n.width(&self.widths);
            self.widths[number] = width;
            Ok(Node::Group(number, Box::new(n)))
        } else if let Some(kind) = look {
            if kind.starts_with("?<") {
                match n.width(&self.widths) {
                    None => return Err(invalid("look-behind requires fixed-width pattern")),
                    // CPython's compiler refuses a lookbehind wider than its MAXCODE.
                    Some(w) if w > u32::MAX as usize => {
                        return Err(invalid("looks too much behind"));
                    }
                    Some(_) if self.backrefs > backrefs => self.defer(
                        unsupported("backreference in lookbehind"),
                        unsupported("backreference in lookbehind"),
                    ),
                    Some(_) => (),
                }
            }
            Ok(Node::Look(kind, Box::new(n)))
        } else {
            Ok(Node::Sequence(vec![n]))
        }
    }
    fn escape(&mut self, in_class: bool) -> Result<Node> {
        let c = self
            .take()
            .ok_or_else(|| invalid("bad escape (end of pattern)"))?;
        let n = match c {
            117 | 85 | 120 => {
                let count = if c == 117 {
                    4
                } else if c == 85 {
                    8
                } else {
                    2
                };
                let mut point = 0u32;
                for _ in 0..count {
                    point = point
                        .checked_mul(16)
                        .and_then(|p| {
                            self.take()
                                .and_then(char::from_u32)
                                .and_then(|c| c.to_digit(16))
                                .map(|d| p + d)
                        })
                        .ok_or_else(|| invalid("incomplete hexadecimal escape"))?
                }
                if point > 0x10ffff {
                    return Err(invalid("bad Unicode escape"));
                }
                Node::Point(point)
            }
            119 | 87 | 100 | 68 | 115 | 83 => Node::Category(char::from_u32(c).unwrap()),
            98 if !in_class => Node::Boundary(true),
            66 if !in_class => Node::Boundary(false),
            65 if !in_class => Node::AbsoluteStart,
            90 | 122 if !in_class => Node::AbsoluteEnd,
            97 => Node::Point(7),
            98 => Node::Point(8),
            102 => Node::Point(12),
            110 => Node::Point(10),
            114 => Node::Point(13),
            116 => Node::Point(9),
            118 => Node::Point(11),
            48..=55
                if in_class
                    || c == 48
                    || (self.peek().is_some_and(|p| (48..=55).contains(&p))
                        && self.at(1).is_some_and(|p| (48..=55).contains(&p))) =>
            {
                let mut point = c - 48;
                for _ in 0..2 {
                    if let Some(p) = self.peek().filter(|p| (48..=55).contains(p)) {
                        self.i += 1;
                        point = point * 8 + p - 48
                    } else {
                        break;
                    }
                }
                if point > 255 {
                    return Err(invalid("octal escape outside of range 0-0o377"));
                }
                Node::Point(point)
            }
            49..=57 if !in_class => {
                let mut n = (c - 48) as usize;
                if let Some(p) = self.peek().filter(|p| (48..=57).contains(p)) {
                    self.i += 1;
                    n = n * 10 + (p - 48) as usize
                }
                if !self.closed.contains(&n) {
                    return Err(invalid(
                        "invalid group reference or reference to an open group",
                    ));
                }
                self.check_lookbehind_reference(n)?;
                self.backrefs += 1;
                Node::Backref(n)
            }
            78 => return self.named_escape(),
            112 | 80 | 107 | 103 => return Err(invalid("bad escape")),
            c if c < 128 && (c as u8).is_ascii_alphanumeric() => return Err(invalid("bad escape")),
            _ => Node::Point(c),
        };
        if let Node::Point(p) = n {
            self.literals.push(p)
        }
        Ok(n)
    }
    fn class(&mut self) -> Result<Node> {
        let neg = self.peek() == Some(94);
        if neg {
            self.i += 1
        }
        let mut parts = Vec::new();
        let mut categories = Vec::new();
        let mut first = true;
        let mut closed = false;
        while let Some(c) = self.take() {
            if c == 93 && !first {
                closed = true;
                break;
            }
            first = false;
            let n = if c == 92 {
                self.escape(true)?
            } else {
                self.literals.push(c);
                Node::Point(c)
            };
            if self.peek() == Some(45) && self.at(1).is_some_and(|c| c != 93) {
                self.i += 1;
                let c = self
                    .take()
                    .ok_or_else(|| invalid("unterminated character set"))?;
                let end = if c == 92 {
                    self.escape(true)?
                } else {
                    self.literals.push(c);
                    Node::Point(c)
                };
                match (n, end) {
                    (Node::Point(a), Node::Point(b)) if a <= b => {
                        self.literals.extend(
                            crate::unicode::SPECIAL_FOLDS
                                .iter()
                                .filter(|p| a <= **p && **p <= b),
                        );
                        parts.push((a, b))
                    }
                    // A named endpoint's order cannot be judged.
                    (Node::Any(_), Node::Point(_) | Node::Any(_))
                    | (Node::Point(_), Node::Any(_)) => {
                        return Err(self.undecided(unsupported("named Unicode escape")));
                    }
                    _ => return Err(invalid("bad character range")),
                }
            } else {
                match n {
                    Node::Point(p) => parts.push((p, p)),
                    Node::Category(c) => categories.push(c),
                    // A named escape, refused before compilation.
                    Node::Any(_) => (),
                    _ => unreachable!(),
                }
            }
        }
        if !closed {
            return Err(invalid("unterminated character set"));
        }
        parts.sort_unstable();
        let mut merged: Vec<(u32, u32)> = Vec::new();
        for (a, b) in parts {
            if let Some(last) = merged.last_mut().filter(|last| a <= last.1 + 1) {
                last.1 = last.1.max(b)
            } else {
                merged.push((a, b))
            }
        }
        Ok(Node::Class(neg, merged, categories))
    }
    fn quantify(&mut self, n: Node) -> Result<Node> {
        let bounds = match self.skip()? {
            Some(42) => {
                self.i += 1;
                Some((0, None))
            }
            Some(43) => {
                self.i += 1;
                Some((1, None))
            }
            Some(63) => {
                self.i += 1;
                Some((0, Some(1)))
            }
            Some(123) => self.braces()?,
            _ => None,
        };
        let Some((min, max)) = bounds else {
            return Ok(n);
        };
        if matches!(
            n,
            Node::Start(_)
                | Node::End(_)
                | Node::AbsoluteStart
                | Node::AbsoluteEnd
                | Node::Boundary(_)
        ) {
            return Err(invalid("nothing to repeat"));
        }
        let lazy = self.peek() == Some(63);
        if lazy {
            self.i += 1
        }
        if !lazy && self.peek() == Some(43) {
            self.i += 1;
            self.defer(
                unsupported("possessive quantifier"),
                unsupported("possessive quantifier"),
            );
        }
        if self.skip()?.is_some_and(|c| matches!(c, 42 | 43 | 63)) {
            return Err(invalid("multiple repeat"));
        }
        if self.peek() == Some(123) && self.braces()?.is_some() {
            return Err(invalid("multiple repeat"));
        }
        Ok(Node::Repeat(Box::new(n), min, max, lazy))
    }
    fn scan_digits(&mut self) -> Option<(usize, usize)> {
        let start = self.i;
        while self.peek().is_some_and(|p| (48..=57).contains(&p)) {
            self.i += 1;
        }
        (self.i > start).then_some((start, self.i))
    }
    fn parse_repeat_digits(&self, range: (usize, usize)) -> Result<usize> {
        let mut n = 0usize;
        for &p in &self.p[range.0..range.1] {
            n = n
                .checked_mul(10)
                .and_then(|v| v.checked_add((p - 48) as usize))
                .filter(|&v| v <= MAX_REPEAT)
                .ok_or_else(|| invalid("repeat count too large"))?;
        }
        Ok(n)
    }
    fn braces(&mut self) -> Result<Option<(usize, Option<usize>)>> {
        let save = self.i;
        self.i += 1;
        let a_digits = self.scan_digits();
        let has_comma = self.peek() == Some(44);
        let b_digits = if has_comma {
            self.i += 1;
            self.scan_digits()
        } else {
            None
        };
        if self.peek() != Some(125) || (!has_comma && a_digits.is_none()) {
            self.i = save;
            return Ok(None);
        }
        self.i += 1;
        let a = match a_digits {
            Some(r) => self.parse_repeat_digits(r)?,
            None => 0,
        };
        let b = if has_comma {
            match b_digits {
                Some(r) => Some(self.parse_repeat_digits(r)?),
                None => None,
            }
        } else {
            Some(a)
        };
        if b.is_some_and(|b| a > b) {
            return Err(invalid("min repeat greater than max repeat"));
        }
        Ok(Some((a, b)))
    }
}
