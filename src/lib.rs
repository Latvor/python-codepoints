//! Python strings are sequences of code points, including isolated surrogates.
//! The optional UTF-8 cache is available only when every point is a scalar.
//! JSON decoding combines adjacent escaped high/low surrogates into one scalar,
//! so quoting and decoding need not preserve every constructible point sequence.
//! Isolated, reversed or separated units remain individual code points.
pub mod regex;
mod unicode;
use std::{
    cmp::Ordering,
    fmt,
    hash::{Hash, Hasher},
    ops::Range,
};
#[derive(Clone, Debug, Default)]
pub struct PyString {
    points: Vec<u32>,
    utf8: Option<String>,
}
impl PartialEq for PyString {
    fn eq(&self, other: &Self) -> bool {
        self.points == other.points
    }
}
impl Eq for PyString {}
impl PartialOrd for PyString {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for PyString {
    fn cmp(&self, other: &Self) -> Ordering {
        self.points.cmp(&other.points)
    }
}
impl Hash for PyString {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.points.hash(state)
    }
}
impl From<&str> for PyString {
    fn from(s: &str) -> Self {
        Self {
            points: s.chars().map(u32::from).collect(),
            utf8: Some(s.into()),
        }
    }
}
impl From<String> for PyString {
    fn from(s: String) -> Self {
        Self {
            points: s.chars().map(u32::from).collect(),
            utf8: Some(s),
        }
    }
}
impl PartialEq<str> for PyString {
    fn eq(&self, s: &str) -> bool {
        self.points.iter().copied().eq(s.chars().map(u32::from))
    }
}
impl PartialEq<&str> for PyString {
    fn eq(&self, s: &&str) -> bool {
        self == *s
    }
}
impl fmt::Display for PyString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(s) = self.as_str() {
            return f.write_str(s);
        }
        for &p in &self.points {
            match char::from_u32(p) {
                Some(c) => fmt::Write::write_char(f, c)?,
                None => write!(f, "\\u{p:04x}")?,
            }
        }
        Ok(())
    }
}
impl PyString {
    pub fn from_points(points: Vec<u32>) -> Result<Self, String> {
        if points.iter().any(|p| *p > 0x10ffff) {
            return Err("code point out of range".into());
        }
        let utf8 = points
            .iter()
            .map(|p| char::from_u32(*p))
            .collect::<Option<String>>();
        Ok(Self { points, utf8 })
    }
    fn valid(points: Vec<u32>) -> Self {
        Self::from_points(points).expect("existing code points")
    }
    pub fn points(&self) -> &[u32] {
        &self.points
    }
    pub fn as_str(&self) -> Option<&str> {
        if self.points.is_empty() {
            Some("")
        } else {
            self.utf8.as_deref()
        }
    }
    pub fn has_lone(&self) -> bool {
        !self.points.is_empty() && self.utf8.is_none()
    }
    pub fn len(&self) -> usize {
        self.points.len()
    }
    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }
    pub fn slice(&self, r: Range<usize>) -> Self {
        Self::valid(self.points[r].to_vec())
    }
    pub fn find(&self, c: char) -> Option<usize> {
        self.points.iter().position(|p| *p == u32::from(c))
    }
    pub fn starts_with(&self, prefix: &Self) -> bool {
        self.points.starts_with(&prefix.points)
    }
    pub fn starts_scalar(&self, prefix: &str) -> bool {
        self.starts_with(&prefix.into())
    }
    pub fn append(&mut self, other: &Self) {
        *self = Self::valid(self.points.iter().chain(&other.points).copied().collect())
    }
    pub fn join(parts: &[Self], sep: &str) -> Self {
        let mut points = Vec::new();
        for (i, p) in parts.iter().enumerate() {
            if i > 0 {
                points.extend(sep.chars().map(u32::from))
            }
            points.extend(&p.points)
        }
        Self::valid(points)
    }
    pub fn format(template: &str, args: &[Self]) -> Self {
        let mut parts = template.split("{}");
        let mut out: Self = parts.next().unwrap().into();
        assert_eq!(parts.clone().count(), args.len(), "format argument count");
        for (tail, arg) in parts.zip(args) {
            out.append(arg);
            out.append(&tail.into())
        }
        out
    }
    pub fn replace_point(&self, from: char, to: char) -> Self {
        Self::valid(
            self.points
                .iter()
                .map(|p| if *p == from as u32 { to as u32 } else { *p })
                .collect(),
        )
    }
    pub fn slashes(self) -> Self {
        self.replace_point('\\', '/')
    }
    pub fn trimmed(&self) -> Self {
        let start = self
            .points
            .iter()
            .position(|p| !space(*p))
            .unwrap_or(self.len());
        let end = self
            .points
            .iter()
            .rposition(|p| !space(*p))
            .map_or(start, |i| i + 1);
        self.slice(start..end)
    }
    pub fn trim_end_points(&self, set: &[u32]) -> Self {
        let end = self
            .points
            .iter()
            .rposition(|p| !set.contains(p))
            .map_or(0, |i| i + 1);
        self.slice(0..end)
    }
    pub fn lower(&self) -> Self {
        // Surrogates are unchanged and break case context. Lowercase each scalar
        // run together so contextual sigma is not reduced to per-scalar mapping.
        let mut points = Vec::new();
        let mut run = String::new();
        for p in &self.points {
            if let Some(c) = char::from_u32(*p) {
                run.push(c)
            } else {
                points.extend(run.to_lowercase().chars().map(u32::from));
                run.clear();
                points.push(*p)
            }
        }
        points.extend(run.to_lowercase().chars().map(u32::from));
        Self::valid(points)
    }
    pub fn lines(&self) -> Vec<Self> {
        let mut out = Vec::new();
        let mut start = 0;
        let mut i = 0;
        while i < self.len() {
            if [10, 13, 11, 12, 28, 29, 30, 133, 0x2028, 0x2029].contains(&self.points[i]) {
                out.push(self.slice(start..i));
                if self.points[i] == 13 && self.points.get(i + 1) == Some(&10) {
                    i += 1
                }
                start = i + 1
            }
            i += 1
        }
        if start < self.len() {
            out.push(self.slice(start..self.len()))
        }
        out
    }
    pub fn decode(token: &str) -> Result<Self, String> {
        if !token.starts_with('"') || !token.ends_with('"') || token.len() < 2 {
            return Err("string delimiter".into());
        }
        let mut chars = token[1..token.len() - 1].chars().peekable();
        let mut points = Vec::new();
        while let Some(c) = chars.next() {
            if c != '\\' {
                if c < ' ' || c == '"' {
                    return Err("string control or quote".into());
                }
                points.push(c as u32);
                continue;
            }
            let c = chars.next().ok_or("string escape")?;
            let p = match c {
                '"' => 34,
                '\\' => 92,
                '/' => 47,
                'b' => 8,
                'f' => 12,
                'n' => 10,
                'r' => 13,
                't' => 9,
                'u' => {
                    let mut n = 0;
                    for _ in 0..4 {
                        n = (n << 4)
                            | chars
                                .next()
                                .and_then(|c| c.to_digit(16))
                                .ok_or("unicode escape")?
                    }
                    n
                }
                _ => return Err("string escape".into()),
            };
            if (0xd800..=0xdbff).contains(&p) {
                let mut look = chars.clone();
                if look.next() == Some('\\') && look.next() == Some('u') {
                    let mut low = 0;
                    let mut good = true;
                    for _ in 0..4 {
                        if let Some(n) = look.next().and_then(|c| c.to_digit(16)) {
                            low = (low << 4) | n
                        } else {
                            good = false;
                            break;
                        }
                    }
                    if good && (0xdc00..=0xdfff).contains(&low) {
                        points.push(0x10000 + ((p - 0xd800) << 10) + (low - 0xdc00));
                        chars = look;
                        continue;
                    }
                }
            }
            points.push(p);
        }
        Ok(Self::valid(points))
    }
    pub fn quote(&self, ascii: bool) -> String {
        let mut out = String::from("\"");
        for p in &self.points {
            match *p {
                34 => out.push_str("\\\""),
                92 => out.push_str("\\\\"),
                8 => out.push_str("\\b"),
                12 => out.push_str("\\f"),
                10 => out.push_str("\\n"),
                13 => out.push_str("\\r"),
                9 => out.push_str("\\t"),
                p if p < 32 || (0xd800..=0xdfff).contains(&p) || (ascii && p > 126) => {
                    if p > 0xffff {
                        let n = p - 0x10000;
                        out.push_str(&format!(
                            "\\u{:04x}\\u{:04x}",
                            0xd800 + (n >> 10),
                            0xdc00 + (n & 1023)
                        ))
                    } else {
                        out.push_str(&format!("\\u{p:04x}"))
                    }
                }
                p => out.push(char::from_u32(p).unwrap()),
            }
        }
        out.push('"');
        out
    }
    #[cfg(windows)]
    pub fn from_os(s: &std::ffi::OsStr) -> Self {
        use std::os::windows::ffi::OsStrExt;
        Self::valid(
            char::decode_utf16(s.encode_wide())
                .map(|r| {
                    r.map(u32::from)
                        .unwrap_or_else(|e| u32::from(e.unpaired_surrogate()))
                })
                .collect(),
        )
    }
    #[cfg(not(windows))]
    pub fn from_os(s: &std::ffi::OsStr) -> Self {
        s.to_str()
            .expect("non-Unicode OS path is outside this platform adapter")
            .into()
    }
    #[cfg(windows)]
    pub fn to_os(&self) -> std::ffi::OsString {
        use std::os::windows::ffi::OsStringExt;
        let mut units = Vec::new();
        for p in &self.points {
            if *p <= 0xffff {
                units.push(*p as u16)
            } else {
                let mut buf = [0; 2];
                units.extend_from_slice(char::from_u32(*p).unwrap().encode_utf16(&mut buf))
            }
        }
        std::ffi::OsString::from_wide(&units)
    }
    #[cfg(not(windows))]
    pub fn to_os(&self) -> std::ffi::OsString {
        self.as_str()
            .expect("surrogate OS paths require Windows")
            .into()
    }
}
pub fn space(p: u32) -> bool {
    (0x1c..=0x1f).contains(&p) || char::from_u32(p).is_some_and(char::is_whitespace)
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeSet, HashSet};
    #[test]
    fn ordering_equality_hashing_and_normalization_use_points() {
        let source = [r#""\ufffd""#, r#""\udfffa""#, r#""\ue000""#, r#""\ud800z""#];
        let expected = [r#""\ud800z""#, r#""\udfffa""#, r#""\ue000""#, r#""\ufffd""#];
        let values = source.map(|v| PyString::decode(v).unwrap());
        let sorted: BTreeSet<_> = values.iter().cloned().collect();
        assert_eq!(
            sorted.iter().map(|s| s.quote(true)).collect::<Vec<_>>(),
            expected
        );
        assert_eq!(values.into_iter().collect::<HashSet<_>>().len(), 4);
        let input =
            r#""  __DRIVE__\\\ud800/ΟΣ/  ""#.replace("__DRIVE__", &format!("{}:", char::from(81)));
        let s = PyString::decode(&input).unwrap();
        assert!(s.as_str().is_none());
        assert_eq!(
            s.trimmed().slashes().lower().quote(true),
            r#""__DRIVE__/\ud800/\u03bf\u03c2/""#
                .replace("__DRIVE__", &format!("{}:", char::from(113)))
        )
    }
    #[test]
    fn every_isolated_unit_round_trips() {
        for p in 0xd800..=0xdfff {
            let raw = format!("\"\\u{p:04x}\"");
            let s = PyString::decode(&raw).unwrap();
            assert_eq!(s.points(), &[p]);
            assert_eq!(s.quote(false), raw)
        }
        assert_eq!(
            PyString::decode(r#""\ud83d\ude00""#).unwrap().points(),
            &[0x1f600]
        );
    }
}
