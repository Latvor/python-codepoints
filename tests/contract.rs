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
fn legal_counts_overflowing_the_byte_bound_are_unsupported() {
    // Both public constructors, with the second spelling built from scalars.
    let both = |pat: &str| {
        let points = PyString::from_points(pat.chars().map(u32::from).collect()).unwrap();
        [Regex::new(pat), Regex::new_points(&points)]
    };
    // CPython accepts every count; only the provider's checked estimate overflows.
    for pat in [
        "((?:aa){2000000000}){2000000000}",
        "(?:a{4294967294}){1,4294967294}",
        "(?:(?:aa){2000000000}){1000000000}(?:(?:aa){2000000000}){1000000000}",
    ] {
        for result in both(pat) {
            let err = result.unwrap_err();
            assert!(
                err.starts_with("unsupported code-point regex: repeat count too large"),
                "{pat}: {err}"
            );
        }
    }
    // Reserved and oversized counts, reversed intervals and oversized lookbehinds.
    for pat in [
        "a{4294967295}",
        "(?:aa){4294967296}",
        "((?:aa){1000000000}){10000000000}",
        "a{4,3}",
        "(?<=(?:a{65536}){65536})",
    ] {
        for result in both(pat) {
            let err = result.unwrap_err();
            assert!(err.starts_with("invalid code-point regex:"), "{pat}: {err}");
        }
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

#[test]
fn parser_error_categories_match_cpython_314_validity() {
    // CPython-valid patterns that hit unsupported subset features or backend limits
    // must report `unsupported code-point regex:`.
    for pat in [
        r"(?<=(?:^)?)a",
        r"(?<!(?=a)?)b",
        r"a{4294967294}",
        r"\N{DIGIT ONE}",
        r"(?:a?)*",
        r"(?a)\w",
        r"(?i:a)",
        r"(?-i:a)",
    ] {
        let err = Regex::new(pat).unwrap_err();
        assert!(
            err.starts_with("unsupported code-point regex:"),
            "{pat} should be unsupported, got: {err}"
        );
    }
    // CPython-invalid patterns must report `invalid code-point regex:`.
    for pat in [
        r"\p{L}",
        r"\P{L}",
        r"\k<a>",
        r"\g<1>",
        r"(?L)a",
        r"(?-i)a",
        r"(?<=a|bc)",
    ] {
        let err = Regex::new(pat).unwrap_err();
        assert!(
            err.starts_with("invalid code-point regex:"),
            "{pat} should be invalid, got: {err}"
        );
    }
}

#[test]
fn as_str_distinguishes_escaped_lone_surrogate_from_literal_backslash_escape_and_roundtrips() {
    let escaped_lone = Regex::new_points(&PyString::from_points(vec![0x5c, 0xd800]).unwrap()).unwrap();
    let literal_escape = Regex::new(r"\\ud800").unwrap();
    let bare_lone = Regex::new_points(&PyString::from_points(vec![0xd800]).unwrap()).unwrap();
    let double_bs_lone =
        Regex::new_points(&PyString::from_points(vec![0x5c, 0x5c, 0xd800]).unwrap()).unwrap();

    assert_ne!(escaped_lone.as_str(), literal_escape.as_str());
    assert_ne!(escaped_lone.as_str(), bare_lone.as_str());
    assert_ne!(bare_lone.as_str(), literal_escape.as_str());

    let subj_lone = PyString::from_points(vec![0xd800]).unwrap();
    let subj_lit = PyString::from(r"\ud800");
    let subj_bs_lone = PyString::from_points(vec![0x5c, 0xd800]).unwrap();

    for re in [&escaped_lone, &literal_escape, &bare_lone, &double_bs_lone] {
        let recompiled = Regex::new(re.as_str()).unwrap();
        for subj in [&subj_lone, &subj_lit, &subj_bs_lone] {
            assert_eq!(
                re.is_match(subj).unwrap(),
                recompiled.is_match(subj).unwrap(),
                "roundtrip mismatch for as_str() = {:?} on {:?}",
                re.as_str(),
                subj.points()
            );
        }
    }
    assert!(escaped_lone.is_match(&subj_lone).unwrap());
    assert!(!literal_escape.is_match(&subj_lone).unwrap());
    assert!(literal_escape.is_match(&subj_lit).unwrap());
    assert!(double_bs_lone.is_match(&subj_bs_lone).unwrap());
}

#[test]
fn surrogate_alphabet_survives_64_and_384_punctured_windows() {
    // Probe 1: 64 points every 2048 code points across planes 15-16 plus lone surrogate.
    let mut pts64 = vec![0xd800];
    pts64.extend((0..64).map(|k| 0xf0000 + 2048 * k));
    let subj64 = PyString::from_points(pts64).unwrap();
    let dot = Regex::new(".").unwrap();
    assert_eq!(dot.find_all(&subj64).unwrap().len(), 65);

    // Probe 2: puncture EVERY contiguous 2048-point window across planes 4-13 AND 15-16
    // (384 windows total) plus lone surrogate, exercising the sparse fallback.
    let mut pts384 = vec![0xd800];
    pts384.extend((0..320).map(|k| 0x40000 + 2048 * k));
    pts384.extend((0..64).map(|k| 0xf0000 + 2048 * k));
    let subj384 = PyString::from_points(pts384).unwrap();
    assert_eq!(dot.find_all(&subj384).unwrap().len(), 385);
    assert_eq!(
        Regex::new(r"[\ud800-\udfff]")
            .unwrap()
            .find_all(&subj384)
            .unwrap(),
        vec![0..1]
    );
    assert!(
        Regex::new(r"\w")
            .unwrap()
            .find_all(&subj384)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn later_scoped_groups_are_unsupported_without_losing_invalid_syntax() {
    // Both public constructors, with the second spelling built from scalars.
    let both = |pat: &str| {
        let points = PyString::from_points(pat.chars().map(u32::from).collect()).unwrap();
        [Regex::new(pat), Regex::new_points(&points)]
    };
    // CPython-valid scoped groups, leading or after pattern content.
    for pat in [
        "(?i:a)",
        "a(?i:b)",
        "(?-i:a)",
        "a(?-i:b)",
        "a(?im:b)",
        "(?:a|(?s-i:b))",
        "a(?i:(?m:b))",
        "a(?m:b)(c)\\1",
        "a(?i:b)(?<=a{4294967294}a)",
    ] {
        for result in both(pat) {
            let err = result.unwrap_err();
            assert!(
                err.starts_with("unsupported code-point regex: scoped or disabled flags"),
                "{pat}: {err}"
            );
        }
    }
    // CPython-invalid: malformed flag headers, misplaced global flags, invalid
    // syntax inside or after a later scoped group, and lookbehinds wider than
    // CPython's compiler admits.
    for pat in [
        "a(?i)b",
        "(?-i)a",
        "a(?L:b)",
        "(?-:a)",
        "a(?-:b)",
        "(?i-i:a)",
        "a(?i-i:b)",
        "(?-a:a)",
        "(?au:a)",
        "a(?au:b)",
        "a(?i:b)[",
        "a(?x:b)[",
        "a(?i:(?P<n>b))[",
        "a(?i:b)(?<!(?:a{65536}){65536})",
        "a(?i:b)(?<=(?:a{65536}){65536})",
        "a(?i:b)(?<=a{4294967294}aa)",
        "(?<=a{4294967294}aa)",
    ] {
        for result in both(pat) {
            let err = result.unwrap_err();
            assert!(err.starts_with("invalid code-point regex:"), "{pat}: {err}");
        }
    }
    for pat in ["(?i)ab", "a(?:b)", "(?i)(?ms)a"] {
        for result in both(pat) {
            assert!(result.is_ok(), "{pat}: {result:?}");
        }
    }
}
