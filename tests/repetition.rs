use python_codepoints::regex::Regex;

fn refused(pattern: &str) {
    assert_eq!(
        Regex::new(pattern).unwrap_err(),
        "unsupported code-point regex: nullable repetition body",
        "{pattern}"
    );
}

#[test]
fn optional_alternative_in_repetition_is_refused() {
    refused("(?:a?|b)*");
}

#[test]
fn optional_nonnullable_capture_does_not_make_the_body_nonnullable() {
    refused("(?:(a)?|b)*");
}

#[test]
fn boundary_alternative_in_bounded_repetition_is_refused() {
    refused(r"(?:\b|a*\W+?){0,2}");
}

#[test]
fn structural_empty_bodies_refuse_for_every_quantifier_mode() {
    for pattern in [
        "(?:a?|b)*?",
        "(?:a?)*",
        "(?:a|(?:))*",
        "(?:a|)*",
        "(?:(?:a*)b?)+",
        "(?=a)*",
        "(?!a)?",
        "(?<=a){0}",
        r"(?:\b){1}",
        r"(?:\B)+?",
        "(?:^)*",
        "(?:$)+",
        r"(?:\A){0,1}",
        r"(?:\z){1,3}",
        "(?:a{0})*",
        "(?:a??){1}",
        "(?:a?){0}",
        r"(a?)\1*",
    ] {
        refused(pattern);
    }
}

#[test]
fn nonnullable_repeats_and_unquantified_nullable_groups_keep_python_spans() {
    for (pattern, text, expected) in [
        ("(?:a|b)*", "ab", vec![0..2, 2..2]),
        ("(?:(a)|b)*", "ab", vec![0..2, 2..2]),
        (r"(?:a*\W+?){0,2}", "a!!", vec![0..3, 3..3]),
        ("(?:a|b)*?", "ab", vec![0..0, 0..1, 1..1, 1..2, 2..2]),
        ("(?:a?|b)", "ab", vec![0..1, 1..1, 1..2, 2..2]),
    ] {
        let regex = Regex::new(pattern).unwrap();
        let text = text.into();
        assert_eq!(regex.find_all(&text).unwrap(), expected, "{pattern}");
        assert_eq!(
            regex.find(&text).unwrap(),
            expected.first().cloned(),
            "{pattern}"
        );
        assert_eq!(
            regex.captures(&text).unwrap().and_then(|c| c.get(0)),
            expected.first().cloned(),
            "{pattern}"
        );
        assert_eq!(
            regex
                .captures_all(&text)
                .unwrap()
                .into_iter()
                .map(|c| c.get(0).unwrap())
                .collect::<Vec<_>>(),
            expected,
            "{pattern}"
        );
    }
}
