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
fn lookaround_captures_keep_point_spans_across_an_empty_match_retry() {
    let text = PyString::from_points(vec![0xd800]).unwrap();
    let regex = Regex::new("(?=(.))|(?<=(.))|(.)").unwrap();
    let all = regex.captures_all(&text).unwrap();

    // Both assertions capture the same point outside their empty whole matches.
    // Only the consuming branch can win the retry at the start.
    assert_eq!(all.len(), 3);
    assert_eq!(all[0].0, vec![Some(0..0), Some(0..1), None, None]);
    assert_eq!(all[1].0, vec![Some(0..1), None, None, Some(0..1)]);
    assert_eq!(all[2].0, vec![Some(1..1), None, Some(0..1), None]);
    assert_eq!(regex.captures(&text).unwrap().unwrap().0, all[0].0);
    assert_eq!(text.slice(all[0].get(1).unwrap()), text);
    assert_eq!(text.slice(all[2].get(2).unwrap()), text);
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
fn only_json_combines_adjacent_surrogate_escapes() {
    let scalar = PyString::decode(r#""\ud800\udc00""#).unwrap();
    let escapes = PyString::decode(r#""\\ud800\\udc00""#).unwrap();
    assert_eq!(scalar.points(), &[0x10000]);
    assert_eq!(escapes.as_str(), Some(r"\ud800\udc00"));

    let units = PyString::from_points(vec![0xd800, 0xdc00]).unwrap();
    let one = Regex::new_points(&scalar).unwrap();
    let two = Regex::new_points(&escapes).unwrap();
    assert_eq!(one.find(&scalar).unwrap(), Some(0..1));
    assert_eq!(one.find(&units).unwrap(), None);
    assert_eq!(two.find(&units).unwrap(), Some(0..2));
    assert_eq!(two.find(&scalar).unwrap(), None);

    let fixed = PyString::decode(r#""(?<=\ud800\udc00|a)x""#).unwrap();
    let mixed = PyString::decode(r#""(?<=\\ud800\\udc00|a)x""#).unwrap();
    let re = Regex::new_points(&fixed).unwrap();
    assert_eq!(re.find(&"\u{10000}x".into()).unwrap(), Some(1..2));
    assert_eq!(
        Regex::new_points(&mixed).unwrap_err(),
        "invalid code-point regex: look-behind requires fixed-width pattern"
    );
}

#[test]
fn recompiling_as_str_counts_the_expanded_surrogate_escape() {
    // Each backslash-surrogate pair renders as ten ASCII points.
    let render = |suffix: &str| {
        let mut points = [0x5c, 0xd800].repeat(1638);
        points.extend(suffix.chars().map(u32::from));
        Regex::new_points(&PyString::from_points(points).unwrap()).unwrap()
    };
    let at_limit = render("abc\u{10000}");
    assert_eq!(at_limit.as_str().chars().count(), 16_384);
    Regex::new(at_limit.as_str()).unwrap();

    let over_limit = render("abc\u{10000}d");
    assert_eq!(over_limit.as_str().chars().count(), 16_385);
    assert_eq!(
        Regex::new(over_limit.as_str()).unwrap_err(),
        "unsupported code-point regex: pattern length exceeds 16384 code points"
    );
}

#[test]
fn as_str_distinguishes_escaped_lone_surrogate_from_literal_backslash_escape_and_roundtrips() {
    let escaped_lone =
        Regex::new_points(&PyString::from_points(vec![0x5c, 0xd800]).unwrap()).unwrap();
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

    // Both alphabets map surrogates into the supplementary range. Its class
    // must still match only the original scalars between the two surrogates.
    let supplementary = Regex::new(r"[\U00010000-\U0010ffff]+").unwrap();
    let bmp = Regex::new(r"[^\U00010000-\U0010ffff]+").unwrap();
    let last = PyString::from_points(vec![0xdfff]).unwrap();
    for mut text in [subj64, subj384] {
        let end = text.len();
        text.append(&last);
        assert_eq!(supplementary.find_all(&text).unwrap(), vec![1..end]);
        assert_eq!(bmp.find_all(&text).unwrap(), vec![0..1, end..end + 1]);
    }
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

#[test]
fn unsupported_constructs_do_not_hide_invalid_syntax() {
    // Both public constructors, with the second spelling built from scalars.
    let both = |pat: &str| {
        let points = PyString::from_points(pat.chars().map(u32::from).collect()).unwrap();
        [Regex::new(pat), Regex::new_points(&points)]
    };
    // CPython-valid scoped groups combined with verbose syntax or other
    // unsupported constructs, leading or later.
    for pat in [
        "(?x:b)",
        "(?i:(?P<n>b))",
        "(?i)a(?x:b)",
        "a(?i:(?P<n>b))",
        "a(?i:(?x: c ))",
        "a(?i:b)(?P<n>c)",
        "a(?i:b)(?x:c)",
        "a(?i:b)(x)(?<=\\1)",
        "a(?i:b)++",
        "a(?i:b)c++",
        "a(?x:b)",
    ] {
        for result in both(pat) {
            let err = result.unwrap_err();
            assert!(
                err.starts_with("unsupported code-point regex: scoped or disabled flags"),
                "{pat}: {err}"
            );
        }
    }
    // Other unsupported constructs that CPython accepts.
    for pat in [
        "(a)(?<=\\1)b",
        "(?P<n>a)(?P=n)",
        "(?>a)",
        "a(?#c)*b",
        "(?#c)(?i)a",
        "a++",
    ] {
        for result in both(pat) {
            let err = result.unwrap_err();
            assert!(
                err.starts_with("unsupported code-point regex:"),
                "{pat}: {err}"
            );
        }
    }
    // CPython-invalid syntax inside or after an unsupported construct, and
    // malformed group extensions.
    for pat in [
        "(?i:(?P<n>b))[",
        "(?i:[)",
        "(?s:a)(?m)b",
        "(?x:b)[",
        "a(?i:b)(?P<n>c)[",
        "a(?i:b)c++[",
        "a(?x:[)",
        "(?i:b)(?<=a{4294967294}aa)",
        "(?<=(a)\\1)",
        "(a*)(?<=\\1)b",
        "(?P<n>a)(?P=m)",
        "(?P<1a>x)",
        "(?P<n>a)(?P<n>b)",
        "(?<n>a)",
        "(?q)",
        "(?",
        "a*(?#c)*",
        "(?#c",
        "a+++",
        "(?>a)[",
    ] {
        for result in both(pat) {
            let err = result.unwrap_err();
            assert!(err.starts_with("invalid code-point regex:"), "{pat}: {err}");
        }
    }
}
#[test]
fn exact_zero_repetitions_keep_lookbehinds_fixed_width() {
    let both = |pat: &str| {
        let points = PyString::from_points(pat.chars().map(u32::from).collect()).unwrap();
        [Regex::new(pat), Regex::new_points(&points)]
    };
    for look in ["(?<=", "(?<!"] {
        // Zero repetitions consume nothing even when the child varies, so
        // CPython accepts these; a deferred refusal still decides them.
        for body in ["(?:a|bb){0}", "(?:a|bb){0,0}", "(?:a?){0}", "(?:a){0}"] {
            for prefix in ["(?i:a)", "(?x:b)", "(?P<n>a)", "(?>a)", "a++", "(?#x)"] {
                let pat = format!("{prefix}{look}{body})");
                for result in both(&pat) {
                    let err = result.unwrap_err();
                    assert!(
                        err.starts_with("unsupported code-point regex:"),
                        "{pat}: {err}"
                    );
                }
            }
        }
        let pat = format!("((?:a|bb){{0}}){look}\\1)");
        for result in both(&pat) {
            let err = result.unwrap_err();
            assert_eq!(
                err, "unsupported code-point regex: backreference in lookbehind",
                "{pat}"
            );
        }
        // Without a refusal they compile and match as in CPython.
        let positive = look == "(?<=";
        for (pat, text, found) in [
            (format!("{look}(?:a|bb){{0}})b"), "ab", 1..2),
            (format!("x{look}(?:a|bb){{,0}}x)b"), "xb", 0..2),
        ] {
            let expected = if positive { vec![found] } else { vec![] };
            for result in both(&pat) {
                let regex = result.unwrap();
                assert_eq!(regex.find_all(&text.into()).unwrap(), expected, "{pat}");
            }
        }
        // Positive counts of a variable child and excessive widths stay invalid.
        let fixed = "look-behind requires fixed-width pattern";
        for (pat, reason) in [
            (format!("{look}(?:a|bb){{1}})"), fixed),
            (format!("{look}(?:a|bb){{0,1}})"), fixed),
            (format!("(?i:a){look}(?:a?){{1}})"), fixed),
            (format!("(a|bb){look}\\1)"), fixed),
            (
                format!("a++{look}(?:a|bb){{0}}a{{4294967294}}aa)"),
                "looks too much behind",
            ),
        ] {
            for result in both(&pat) {
                let err = result.unwrap_err();
                assert_eq!(err, format!("invalid code-point regex: {reason}"), "{pat}");
            }
        }
    }
}
#[test]
fn width_checks_visit_each_branch_once() {
    let both = |pat: &str| {
        let points = PyString::from_points(pat.chars().map(u32::from).collect()).unwrap();
        [Regex::new(pat), Regex::new_points(&points)]
    };
    let nested = |open: &str, depth: usize, first: &str| {
        format!("{}{first}{}", open.repeat(depth), "|b)".repeat(depth))
    };
    // Revisiting a first branch or a closed group's body doubles the work at
    // each level, so these finish only when a width query visits each node
    // once. The engine refuses the deeper nesting, which CPython accepts.
    for (depth, compiles) in [(30, true), (120, false)] {
        for pat in [
            nested("(", depth, "a"),
            format!("(?<={})", nested("(?:", depth, "a")),
            format!("(?<!{})", nested("(", depth, "a")),
        ] {
            for result in both(&pat) {
                if compiles {
                    assert!(result.unwrap().is_match(&"ab".into()).unwrap(), "{pat}");
                } else {
                    let err = result.unwrap_err();
                    assert!(
                        err.starts_with("unsupported code-point regex:"),
                        "{pat}: {err}"
                    );
                }
            }
        }
    }
    // Closed groups keep their recorded widths, known or unknown.
    for (pat, expected) in [
        (
            format!("{}(?<=\\1)", nested("(", 30, "a")),
            "unsupported code-point regex: backreference in lookbehind",
        ),
        (
            format!("(?<={})", nested("(", 30, "a|bb")),
            "invalid code-point regex: look-behind requires fixed-width pattern",
        ),
    ] {
        for result in both(&pat) {
            assert_eq!(result.unwrap_err(), expected, "{pat}");
        }
    }
}
#[test]
fn named_escapes_check_syntax_around_unknown_names() {
    let both = |pat: &str| {
        let points = PyString::from_points(pat.chars().map(u32::from).collect()).unwrap();
        [Regex::new(pat), Regex::new_points(&points)]
    };
    // CPython accepts these; the named escape, or an earlier scope, is refused.
    for (pat, feature) in [
        ("\\N{DIGIT ONE}", "named Unicode escape"),
        ("\\N{digit one}", "named Unicode escape"),
        ("[\\N{LINE FEED}]", "named Unicode escape"),
        ("[\\N{DIGIT ONE}-a]", "named Unicode escape"),
        ("(?<=\\N{DIGIT ONE}|b)", "named Unicode escape"),
        ("\\N{DIGIT ONE}(?i:b)", "named Unicode escape"),
        ("(?i:b)\\N{DIGIT ONE}", "scoped or disabled flags"),
    ] {
        for result in both(pat) {
            let err = result.unwrap_err();
            assert_eq!(
                err,
                format!("unsupported code-point regex: {feature}"),
                "{pat}"
            );
        }
    }
    // Malformed escapes, names outside the Unicode name alphabet, and invalid
    // syntax after a name, whether or not the name exists.
    for pat in [
        "\\N",
        "\\Nx",
        "\\N{",
        "\\N{}",
        "\\N{A",
        "[\\N]",
        "\\N{x_y}",
        "\\N{ DIGIT ONE}",
        "\\N{DIGIT  ONE}",
        "\\N{A\\}B}",
        "[\\d-\\N{DIGIT ONE}]",
        "[\\N{DIGIT ONE}-\\d]",
        "\\N{DIGIT ONE}{3,2}",
        "\\N{DIGIT ONE}(?i)",
        "(?<=\\N{DIGIT ONE}|bb)",
        "(?i:b)\\N{DIGIT ONE}[",
        "(?i:b)\\N{NOT A UNICODE NAME}[",
    ] {
        for result in both(pat) {
            let err = result.unwrap_err();
            assert!(err.starts_with("invalid code-point regex:"), "{pat}: {err}");
        }
    }
}

#[test]
fn named_escapes_resolve_python_3_14_unicode_16_names() {
    let both = |pat: &str| {
        let points = PyString::from_points(pat.chars().map(u32::from).collect()).unwrap();
        [Regex::new(pat), Regex::new_points(&points)]
    };
    let expect = |pat: &str, want: &str| {
        for result in both(pat) {
            assert_eq!(result.unwrap_err(), want, "{pat}");
        }
    };
    let named = "unsupported code-point regex: named Unicode escape";
    let undefined = "invalid code-point regex: undefined character name";
    // Explicit, alias, corrected, case-folded and algorithmic single-point names.
    for name in [
        "DIGIT ONE",
        "digit one",
        "LINE FEED",
        "lf",
        "NUL",
        "BYTE ORDER MARK",
        "LATIN CAPITAL LETTER GHA",
        "CJK COMPATIBILITY IDEOGRAPH-F900",
        "HANGUL SYLLABLE GA",
        "hangul syllable ggag",
        "HANGUL SYLLABLE HIH",
        "CJK UNIFIED IDEOGRAPH-4E00",
        "cjk unified ideograph-4e00",
        "CJK UNIFIED IDEOGRAPH-323AF",
        "TANGUT IDEOGRAPH-18D08",
        "tangut ideograph-17000",
    ] {
        expect(&format!("\\N{{{name}}}"), named);
        expect(&format!("[\\N{{{name}}}]"), named);
    }
    // Named sequences, names added after Unicode 16, malformed algorithmic
    // names, inexact separators and names past CPython's length limit.
    let long = "A".repeat(257);
    for name in [
        "KEYCAP DIGIT ONE",
        "BERIA ERFE CAPITAL LETTER ARKAB",
        "CJK UNIFIED IDEOGRAPH-323B0",
        "CJK UNIFIED IDEOGRAPH-04E00",
        "CJK UNIFIED IDEOGRAPH-+4E00",
        "CJK UNIFIED IDEOGRAPH-17000",
        "TANGUT IDEOGRAPH-187F8",
        "TANGUT IDEOGRAPH-18D09",
        "TANGUT IDEOGRAPH-4E00",
        "HANGUL SYLLABLE GAX",
        "DIGIT ON",
        "DIGIT  ONE",
        " DIGIT ONE",
        "X_Y",
        "NOT A UNICODE NAME",
        &long,
    ] {
        expect(&format!("\\N{{{name}}}"), undefined);
        expect(&format!("[\\N{{{name}}}]"), undefined);
    }
    // The name is judged before later syntax and earlier refusals.
    for pat in [
        "\\N{NOT A UNICODE NAME}{3,2}",
        "\\N{NOT A UNICODE NAME}(?i)",
        "(?i:b)\\N{NOT A UNICODE NAME}",
        "a(?i:b)\\N{NOT A UNICODE NAME}[",
        "(?<=\\N{NOT A UNICODE NAME}|aa)",
        "[a-\\N{NOT A UNICODE NAME}]",
        "[\\N{KEYCAP DIGIT ONE}-a]",
    ] {
        expect(pat, undefined);
    }
    // Resolved points are ordered as range endpoints and counted in widths.
    for pat in [
        "[\\N{DIGIT ONE}-a]",
        "[\\N{DIGIT ONE}-1]",
        "[\\N{LF}-\\N{LF}]",
        "[a-\\N{CJK UNIFIED IDEOGRAPH-4E00}]",
        "(?<=\\N{CJK UNIFIED IDEOGRAPH-4E00}|a)",
    ] {
        expect(pat, named);
    }
    for pat in [
        "[a-\\N{DIGIT ONE}]",
        "[2-\\N{DIGIT ONE}]",
        "[\\N{CJK UNIFIED IDEOGRAPH-4E00}-a]",
        "[\\N{HANGUL SYLLABLE HIH}-\\N{HANGUL SYLLABLE GA}]",
    ] {
        expect(pat, "invalid code-point regex: bad character range");
    }
    expect(
        "(?<=\\N{LF}|aa)",
        "invalid code-point regex: look-behind requires fixed-width pattern",
    );
    // An earlier scope keeps its refusal; later invalid syntax still wins.
    expect(
        "a(?i:b)\\N{DIGIT ONE}",
        "unsupported code-point regex: scoped or disabled flags",
    );
    expect(
        "a(?i:b)\\N{DIGIT ONE}[",
        "invalid code-point regex: unterminated character set",
    );
}

#[test]
fn named_escapes_keep_cpython_read_ahead_precedence() {
    let both = |pat: &str| {
        let points = PyString::from_points(pat.chars().map(u32::from).collect()).unwrap();
        [Regex::new(pat), Regex::new_points(&points)]
    };
    let end = "invalid code-point regex: bad escape (end of pattern)";
    let undefined = "invalid code-point regex: undefined character name";
    let unterminated = "invalid code-point regex: unterminated character set";
    let named = "unsupported code-point regex: named Unicode escape";
    // CPython reads the token after the closing brace before it looks the name
    // up, so only a lone final backslash right there outranks the name.
    let mut cases = Vec::new();
    for name in ["KEYCAP DIGIT ONE", "NOT A UNICODE NAME", "X_Y"] {
        for open in ["", "["] {
            let escape = format!("{open}\\N{{{name}}}");
            cases.push((format!("{escape}\\"), end));
            for tail in ["a\\", "[", "]", ")\\", "\\\\"] {
                cases.push((format!("{escape}{tail}"), undefined));
            }
        }
    }
    for (tail, plain, class) in [
        ("\\", end, end),
        ("a\\", end, end),
        ("[", unterminated, unterminated),
        ("]", named, named),
    ] {
        cases.push((format!("\\N{{DIGIT ONE}}{tail}"), plain));
        cases.push((format!("[\\N{{DIGIT ONE}}{tail}"), class));
    }
    for (pat, want) in [
        ("\\N\\", end),
        ("[\\N\\", end),
        ("\\N{\\", end),
        ("\\N{}\\", end),
        ("\\N{}", "invalid code-point regex: missing character name"),
        ("\\Nx\\", "invalid code-point regex: missing {"),
        ("[a-\\N{DIGIT ONE}\\", end),
        (
            "[a-\\N{DIGIT ONE}]\\",
            "invalid code-point regex: bad character range",
        ),
        ("\\N{CJK UNIFIED IDEOGRAPH-323B0}\\", end),
        ("\\N{CJK UNIFIED IDEOGRAPH-323B0}a\\", undefined),
        ("(?i:b)\\N{KEYCAP DIGIT ONE}\\", end),
        ("a(?i:b)\\N{NOT A UNICODE NAME}a\\", undefined),
    ] {
        cases.push((pat.to_string(), want));
    }
    for (pat, want) in &cases {
        for result in both(pat) {
            assert_eq!(result.unwrap_err(), *want, "{pat}");
        }
    }
}

#[test]
fn repeat_diagnostics_keep_cpython_read_ahead_precedence() {
    let both = |pat: &str| {
        let points = PyString::from_points(pat.chars().map(u32::from).collect()).unwrap();
        [Regex::new(pat), Regex::new_points(&points)]
    };
    let end = "invalid code-point regex: bad escape (end of pattern)";
    let reversed = "invalid code-point regex: min repeat greater than max repeat";
    let large = "invalid code-point regex: repeat count too large";
    let multiple = "invalid code-point regex: multiple repeat";
    let nothing = "invalid code-point regex: nothing to repeat";
    // CPython reads the token after a quantifier before it judges the repeat, so
    // only a lone final backslash right there outranks the repeat diagnostic.
    let mut cases = Vec::new();
    for operand in ["a", "\\N{DIGIT ONE}", "\\U00000031", "(a)", "[a]"] {
        for (quantifier, want) in [
            ("{3,2}", reversed),
            ("{4294967295}", large),
            ("{1,4294967295}", large),
            ("**", multiple),
            ("*{2}", multiple),
            ("*??", multiple),
        ] {
            let repeat = format!("{operand}{quantifier}");
            cases.push((format!("{repeat}\\"), end));
            for tail in ["", "\\\\", "a\\", "?\\"] {
                cases.push((format!("{repeat}{tail}"), want));
            }
        }
    }
    for (pat, want) in [
        ("*", nothing),
        ("*\\", end),
        ("^*", nothing),
        ("^*\\", end),
        ("{2}\\", end),
        ("^{2}\\", end),
        ("\\b{2}a\\", nothing),
        ("a{2}{3,2}\\", end),
        ("(?:a{3,2})\\", reversed),
        ("a{3,2}+\\", reversed),
        ("a{3,2\\", end),
        ("a{3\\", end),
        ("a{\\", end),
        ("a{,}\\", end),
    ] {
        cases.push((pat.to_string(), want));
    }
    for (pat, want) in &cases {
        for result in both(pat) {
            assert_eq!(result.unwrap_err(), *want, "{pat}");
        }
    }
    // Braces that do not form a quantifier stay literal.
    for pat in ["a{3,2", "a{}", "a{x}", "a{,"] {
        for result in both(pat) {
            assert!(result.is_ok(), "{pat}");
        }
    }
}
