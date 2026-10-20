use python_codepoints::{PyString, regex::Regex};
#[test]
fn pattern_side_special_folds_refuse() {
    for p in [r"(?i)\u0130", "(?i)İ", r"(?i)[\u0130]", r"(?i)\u0131"] {
        assert!(Regex::new(p).is_err(), "{p}");
    }
}
#[test]
fn class_contents_never_become_flags() {
    for text in [
        "echo ]\nx".into(),
        PyString::from_points(vec![0xd800, 93, 10, 120]).unwrap(),
    ] {
        assert_eq!(
            Regex::new("[](?m)]$").unwrap().find_all(&text).unwrap(),
            Vec::<std::ops::Range<usize>>::new()
        );
    }
}
#[test]
fn invalid_python_patterns_are_not_admitted() {
    for pattern in [r"[\w-a]", r"[a-\s]", "[z-a]", "a(?i)b"] {
        assert!(Regex::new(pattern).is_err(), "{pattern}");
    }
}
#[test]
fn iteration_retries_nonempty_at_the_same_position() {
    for unit in [0xd800, 0xdfff] {
        let text = PyString::from_points(vec![unit, 97]).unwrap();
        for pattern in [".*?", "|."] {
            assert_eq!(
                Regex::new(pattern).unwrap().find_all(&text).unwrap(),
                vec![0..0, 0..1, 1..1, 1..2, 2..2],
                "{pattern}"
            );
        }
        assert_eq!(
            Regex::new("x*").unwrap().find_all(&text).unwrap(),
            vec![0..0, 1..1, 2..2]
        );
    }
}
#[test]
fn ordinary_text_never_needs_a_surrogate_alphabet() {
    let text = PyString::from_points((0..64).map(|n| 0xf0000 + n * 2048).collect()).unwrap();
    assert_eq!(Regex::new(r":\d+$").unwrap().find(&text).unwrap(), None);
}
