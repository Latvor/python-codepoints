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
#[test]
fn huge_and_nested_repeat_counts_return_errors_without_overflow() {
    for pattern in [
        "(?:aa){9223372036854775808}",
        "(?:aa){4294967296}",
        "((?:aa){1000000000}){10000000000}",
        "((?:aa){2000000000}){2000000000}",
    ] {
        let err = Regex::new(pattern).unwrap_err();
        assert!(err.contains("repeat count too large"), "{pattern}: {err}");
    }
}
#[test]
fn python_repeat_sentinel_is_rejected_before_engine_compilation() {
    for pattern in [
        "a{4294967295}",
        "a{4294967295,}",
        "a{0,4294967295}",
        "a{0004294967295}",
    ] {
        let error = Regex::new(pattern).unwrap_err();
        assert!(
            error.contains("repeat count too large"),
            "{pattern}: {error}"
        );
    }
}

#[test]
fn lowercase_uses_python_314_unicode_data() {
    for (text, expected) in [
        ("\u{a7ce}\u{a7d2}\u{16ea0}", "\u{a7ce}\u{a7d2}\u{16ea0}"),
        ("\u{1c89}\u{10d50}\u{130}", "\u{1c8a}\u{10d70}i\u{307}"),
        ("\u{a7ce}Σ", "\u{a7ce}σ"),
        ("AΣ\u{16ea0}", "aς\u{16ea0}"),
        ("A\u{301}Σ\u{301}B", "a\u{301}σ\u{301}b"),
        ("A\u{301}Σ\u{301}", "a\u{301}ς\u{301}"),
        ("\u{345}Σ", "\u{345}σ"),
    ] {
        assert_eq!(PyString::from(text).lower(), expected, "{text:?}");
    }
    let text = PyString::from_points(vec![0x41, 0xd800, 0x3a3, 0x41, 0x3a3, 0xdfff, 0x42]).unwrap();
    assert_eq!(
        text.lower().points(),
        &[0x61, 0xd800, 0x3c3, 0x61, 0x3c2, 0xdfff, 0x62]
    );
}

#[test]
fn display_formats_lone_surrogates_without_panicking() {
    let scalar = PyString::from("plain text");
    assert_eq!(format!("{scalar}"), "plain text");
    let lone = PyString::from_points(vec![0x61, 0xd800, 0x62]).unwrap();
    assert_eq!(format!("{lone}"), r"a\ud800b");
    assert_eq!(lone.to_string(), r"a\ud800b");
}
#[test]
fn invalid_patterns_do_not_evict_cached_patterns() {
    let first = Regex::new("cache-preserve-0").unwrap();
    for i in 1..16 {
        let _ = Regex::new(&format!("cache-preserve-{i}")).unwrap();
    }
    for bad in [
        "[unterminated",
        "(?i",
        "a*?+",
        "(?:aa){9223372036854775808}",
    ] {
        assert!(Regex::new(bad).is_err(), "{bad}");
    }
    let again = Regex::new("cache-preserve-0").unwrap();
    assert_eq!(first.as_str(), again.as_str());
}
#[test]
fn parser_diagnostics_and_unclosed_braces_match_python_re() {
    let eof_flag = Regex::new("(?i").unwrap_err();
    assert!(eof_flag.contains("missing )"), "{eof_flag}");
    let lazy_plus = Regex::new("a*?+").unwrap_err();
    assert!(lazy_plus.contains("multiple repeat"), "{lazy_plus}");
    let possessive = Regex::new("a++").unwrap_err();
    assert!(possessive.contains("possessive quantifier"), "{possessive}");
    let literal = Regex::new("{99999999999999999999999999x").unwrap();
    assert!(
        literal
            .is_match(&"{99999999999999999999999999x".into())
            .unwrap()
    );
}
#[test]
fn lone_surrogate_pattern_skips_ascii_engine_and_matches_correctly() {
    let pat = PyString::from_points(vec![0xd800]).unwrap();
    let re = Regex::new_points(&pat).unwrap();
    assert!(re.is_match(&pat).unwrap());
    assert!(!re.is_match(&"ascii".into()).unwrap());
}
