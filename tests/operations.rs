use python_codepoints::{PyString, regex::Regex};
#[test]
fn ignore_case_does_not_fold_categories_or_boundaries() {
    for (pattern, text) in [
        (r"(?i)\w", "\u{345}"),
        (r"(?i)\W", "ι"),
        (r"(?i)[\w]", "\u{345}"),
        (r"(?i)[^\W]", "\u{345}"),
    ] {
        assert!(
            !Regex::new(pattern).unwrap().is_match(&text.into()).unwrap(),
            "{pattern}"
        );
    }
    assert!(
        Regex::new(r"(?i)\b")
            .unwrap()
            .find_all(&"\u{345}".into())
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        Regex::new(r"(?i)\b")
            .unwrap()
            .find_all(&"ι".into())
            .unwrap(),
        vec![0..0, 1..1]
    );
    for (pattern, text) in [
        (r"(?i)[\w\u0345]", "ι"),
        (r"(?i)[\WΣ]", "ς"),
        (r"(?i)\W", "\u{345}"),
        (r"(?i)\w", "ι"),
    ] {
        assert!(
            Regex::new(pattern).unwrap().is_match(&text.into()).unwrap(),
            "{pattern}"
        );
    }
    assert!(
        !Regex::new(r"(?i)[^\W\u0345]")
            .unwrap()
            .is_match(&"ι".into())
            .unwrap()
    );
}
#[test]
fn case_insensitive_backreferences_are_named_refusals() {
    for text in ["Σς", "\u{345}ι"] {
        let result = Regex::new(r"(?i)(.)\1").and_then(|r| r.captures_all(&text.into()));
        assert!(
            result
                .unwrap_err()
                .contains("case-insensitive backreference")
        );
    }
    assert!(
        Regex::new(r"(.)\1")
            .unwrap()
            .is_match(&"ΣΣ".into())
            .unwrap()
    );
    assert!(
        !Regex::new(r"(.)\1")
            .unwrap()
            .is_match(&"Σς".into())
            .unwrap()
    );
}
#[test]
fn unsupported_capture_updates_are_named_refusals() {
    for (pattern, reason) in [
        ("(a?)*", "nullable capturing group inside repetition"),
        ("(a|())*", "nullable capturing group inside repetition"),
        ("(a){0}", "capturing group under zero repeat"),
    ] {
        assert!(
            Regex::new(pattern).unwrap_err().contains(reason),
            "{pattern}"
        );
    }
    for pattern in ["(?:a|b)*", "(?:a){0}", "(a?)", "(a|())"] {
        assert!(Regex::new(pattern).is_ok(), "{pattern}")
    }
}
#[test]
fn admitted_capture_vectors_retain_all_syntactic_slots() {
    for (pattern, groups) in [
        ("(a)?|(b)", 2),
        ("(a?)", 1),
        ("(a{0})", 1),
        ("((a)b)?", 2),
        ("(a)?b|(c)", 2),
    ] {
        let regex = Regex::new(pattern).unwrap();
        for text in ["", "a", "b", "c"] {
            for captures in regex.captures_all(&PyString::from(text)).unwrap() {
                assert_eq!(captures.0.len(), groups + 1, "{pattern}")
            }
        }
    }
    let c = Regex::new("(a)?b|(c)")
        .unwrap()
        .captures(&"b".into())
        .unwrap()
        .unwrap();
    assert_eq!(c.0, vec![Some(0..1), None, None]);

    // A nullable group can participate with an empty span; an absent group
    // still owns a slot but has no span.
    for (pattern, expected) in [
        ("(a?)", vec![Some(0..0), Some(0..0)]),
        ("(a{0})", vec![Some(0..0), Some(0..0)]),
        ("(a)?", vec![Some(0..0), None]),
        ("(a?)(b)?", vec![Some(0..0), Some(0..0), None]),
        ("(a|())", vec![Some(0..0), Some(0..0), Some(0..0)]),
    ] {
        let regex = Regex::new(pattern).unwrap();
        let text = PyString::from("");
        assert_eq!(
            regex.captures(&text).unwrap().unwrap().0,
            expected,
            "captures: {pattern} on empty input"
        );
        let all = regex.captures_all(&text).unwrap();
        assert_eq!(all.len(), 1, "captures_all: {pattern} on empty input");
        assert_eq!(all[0].0, expected, "captures_all: {pattern} on empty input");
    }
}
