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
    Group(Box<Node>),
    Look(&'static str, Box<Node>),
    Repeat(Box<Node>, usize, Option<usize>, bool),
    Backref(usize, bool),
}
impl Node {
    pub fn width(&self) -> Option<usize> {
        match self {
            Self::Empty
            | Self::Start(_)
            | Self::End(_)
            | Self::AbsoluteStart
            | Self::AbsoluteEnd
            | Self::Boundary(_)
            | Self::Look(..) => Some(0),
            Self::Point(_) | Self::Category(_) | Self::Class(..) | Self::Any(_) => Some(1),
            Self::Group(n) => n.width(),
            Self::Sequence(ns) => ns
                .iter()
                .try_fold(0usize, |sum, n| sum.checked_add(n.width()?)),
            Self::Alternative(ns) => {
                let w = ns.first()?.width()?;
                ns.iter().all(|n| n.width() == Some(w)).then_some(w)
            }
            Self::Repeat(n, a, Some(b), _) if a == b => n.width()?.checked_mul(*a),
            _ => None,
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
            Self::Group(n) | Self::Look(_, n) | Self::Repeat(n, ..) => n.literals(out),
            _ => (),
        }
    }
    pub fn has_lone(&self) -> bool {
        let mut points = Vec::new();
        self.literals(&mut points);
        points.iter().any(|p| (0xd800..=0xdfff).contains(p))
    }
    fn has_backref(&self) -> bool {
        match self {
            Self::Backref(..) => true,
            Self::Sequence(ns) | Self::Alternative(ns) => ns.iter().any(Self::has_backref),
            Self::Group(n) | Self::Look(_, n) | Self::Repeat(n, ..) => n.has_backref(),
            _ => false,
        }
    }
    fn nullable(&self) -> bool {
        match self {
            Self::Empty
            | Self::Start(_)
            | Self::End(_)
            | Self::AbsoluteStart
            | Self::AbsoluteEnd
            | Self::Boundary(_)
            | Self::Look(..) => true,
            Self::Point(_) | Self::Category(_) | Self::Class(..) | Self::Any(_) => false,
            Self::Sequence(ns) => ns.iter().all(Self::nullable),
            Self::Alternative(ns) => ns.iter().any(Self::nullable),
            Self::Group(n) => n.nullable(),
            Self::Repeat(n, min, ..) => *min == 0 || n.nullable(),
            Self::Backref(_, nullable) => *nullable,
        }
    }
    fn has_capture(&self) -> bool {
        match self {
            Self::Group(_) => true,
            Self::Sequence(ns) | Self::Alternative(ns) => ns.iter().any(Self::has_capture),
            Self::Look(_, n) | Self::Repeat(n, ..) => n.has_capture(),
            _ => false,
        }
    }
    fn has_nullable_capture(&self) -> bool {
        match self {
            Self::Group(n) => n.nullable() || n.has_nullable_capture(),
            Self::Sequence(ns) | Self::Alternative(ns) => ns.iter().any(Self::has_nullable_capture),
            Self::Look(_, n) | Self::Repeat(n, ..) => n.has_nullable_capture(),
            _ => false,
        }
    }
    fn validate_operations(&self, ignore_case: bool) -> Result<()> {
        match self {
            Self::Backref(..) if ignore_case => {
                return Err(unsupported("case-insensitive backreference"));
            }
            Self::Repeat(n, _, max, _) => {
                if *max == Some(0) && n.has_capture() {
                    return Err(unsupported("capturing group under zero repeat"));
                }
                if n.has_nullable_capture() {
                    return Err(unsupported("nullable capturing group inside repetition"));
                }
                n.validate_operations(ignore_case)?;
            }
            Self::Sequence(ns) | Self::Alternative(ns) => {
                for n in ns {
                    n.validate_operations(ignore_case)?
                }
            }
            Self::Group(n) | Self::Look(_, n) => n.validate_operations(ignore_case)?,
            _ => (),
        }
        Ok(())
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
    closed: Vec<(usize, bool)>,
    literals: Vec<u32>,
    depth: usize,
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
        };
        while p.peek() == Some(40) && p.at(1) == Some(63) && p.at(2).is_some_and(is_flag) {
            p.i += 2;
            while let Some(c) = p.peek().filter(|c| is_flag(*c)) {
                match c {
                    105 => p.flags.i = true,
                    109 => p.flags.m = true,
                    115 => p.flags.s = true,
                    _ => {
                        return Err(unsupported(
                            "extended, ASCII, locale, Unicode or disabled flags",
                        ));
                    }
                };
                p.i += 1;
            }
            if p.take() != Some(41) {
                return Err(unsupported("scoped or disabled flags"));
            }
        }
        let node = p.alternative()?;
        if p.i != p.p.len() {
            return Err(invalid("unbalanced parenthesis"));
        }
        node.validate_operations(p.flags.i)?;
        Ok(Self {
            node,
            flags: p.flags,
            literals: p.literals,
            groups: p.groups,
        })
    }
}
fn is_flag(c: u32) -> bool {
    matches!(c, 105 | 109 | 115 | 120 | 97 | 117 | 76 | 45)
}
impl Parser<'_> {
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
        while self.peek().is_some_and(|c| c != 41 && c != 124) {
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
            return Err(unsupported("group nesting exceeds 128"));
        }
        let mut capture = true;
        let mut look = None;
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
                        _ => return Err(unsupported("named groups or unknown group extension")),
                    })
                }
                Some(c) if is_flag(c) => {
                    return Err(invalid(
                        "global flags not at the start of the expression (scoped flags unsupported)",
                    ));
                }
                _ => {
                    return Err(unsupported(
                        "group extension (named/atomic/conditional/comment groups)",
                    ));
                }
            }
        }
        let number = if capture {
            self.groups += 1;
            Some(self.groups)
        } else {
            None
        };
        let n = self.alternative()?;
        if self.take() != Some(41) {
            return Err(invalid("missing ), unterminated subpattern"));
        }
        self.depth -= 1;
        if let Some(number) = number {
            self.closed.push((number, n.nullable()));
            Ok(Node::Group(Box::new(n)))
        } else if let Some(kind) = look {
            if kind.starts_with("?<") && n.has_backref() {
                return Err(unsupported("backreference in lookbehind"));
            }
            if kind.starts_with("?<") && n.width().is_none() {
                return Err(invalid("look-behind requires fixed-width pattern"));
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
                let Some((_, nullable)) = self.closed.iter().find(|(number, _)| *number == n)
                else {
                    return Err(invalid(
                        "invalid group reference or reference to an open group",
                    ));
                };
                Node::Backref(n, *nullable)
            }
            78 | 112 | 80 | 107 | 103 => {
                return Err(unsupported(
                    "named Unicode, Unicode property or alternate backreference escape",
                ));
            }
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
                    _ => return Err(invalid("bad character range")),
                }
            } else {
                match n {
                    Node::Point(p) => parts.push((p, p)),
                    Node::Category(c) => categories.push(c),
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
        let bounds = match self.peek() {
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
        if self.peek() == Some(43) {
            return Err(unsupported("possessive quantifier"));
        }
        if self.peek().is_some_and(|c| matches!(c, 42 | 43 | 63)) {
            return Err(invalid("multiple repeat"));
        }
        if self.peek() == Some(123) && self.braces()?.is_some() {
            return Err(invalid("multiple repeat"));
        }
        Ok(Node::Repeat(Box::new(n), min, max, lazy))
    }
    fn decimal(&mut self) -> Result<Option<usize>> {
        let mut n = None;
        while let Some(p) = self.peek().filter(|p| (48..=57).contains(p)) {
            self.i += 1;
            n = Some(
                n.unwrap_or(0usize)
                    .checked_mul(10)
                    .and_then(|n| n.checked_add((p - 48) as usize))
                    .ok_or_else(|| invalid("repeat count too large"))?,
            )
        }
        Ok(n)
    }
    fn braces(&mut self) -> Result<Option<(usize, Option<usize>)>> {
        let save = self.i;
        self.i += 1;
        let a = self.decimal()?;
        let bounds = if self.peek() == Some(44) {
            self.i += 1;
            let b = self.decimal()?;
            Some((a.unwrap_or(0), b))
        } else {
            a.map(|n| (n, Some(n)))
        };
        if self.peek() != Some(125) || bounds.is_none() {
            self.i = save;
            return Ok(None);
        }
        self.i += 1;
        let (a, b) = bounds.unwrap();
        if b.is_some_and(|b| a > b) {
            return Err(invalid("min repeat greater than max repeat"));
        }
        Ok(Some((a, b)))
    }
}
