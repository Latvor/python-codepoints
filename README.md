# Python code-point strings

A small Rust library for Python string semantics at read-only JSON command
boundaries. `PyString` stores the complete `Vec<u32>` sequence, including isolated
surrogates. Equality, ordering and hashing use only that sequence. A UTF-8 view is
available only for scalar-only strings; there is no replacement-character view
or implicit string coercion. Slicing, lowercase and normalization helpers work
on the stored point sequence. Lowercasing uses Python 3.14's Unicode 16.0 data
and final-sigma rules. Surrogates remain unchanged and break case context.
Windows paths use UTF-16 units.

JSON decoding follows Python's surrogate-pair rules: an escaped high surrogate
immediately followed by an escaped low surrogate becomes one scalar. Isolated,
reversed or separated surrogate units remain individual code points. Quoting
and decoding therefore do not round-trip every sequence constructible with
`PyString::from_points`: `[0xd800, 0xdc00]` and `[0x10000]` both quote to
`"\ud800\udc00"` in ASCII mode, and decoding that token yields `[0x10000]`.
Those two point sequences remain distinct in memory.

```rust
use python_codepoints::PyString;
let value = PyString::decode(r#""\ud800z""#).unwrap();
assert_eq!(value.points(), &[0xd800, 122]);
assert!(value.as_str().is_none());
assert_eq!(value.quote(true), r#""\ud800z""#);
```

This library lives separately because permissive Python strings are an explicit
compatibility contract for their consumers. Keeping that contract independent
of a strict session Codec prevents its JSON admission rules from changing for
other users. Consumers can pin one shared implementation without adopting a new
Codec version, C ABI or unrelated capabilities.

The regex adapter supports a declared subset of Python 3.14 `re`. One parser
produces one syntax tree; the compiler never rescans pattern text. Supported
syntax is literals (including lone units), escaped punctuation, control escapes,
two/four/eight-digit `\x`/`\u`/`\U` escapes, byte octal escapes, dot, classes
and inverse classes, and ranges with single-point endpoints. An initial `]` is
a class member. Classes do not admit a category as a range endpoint; reversed
ranges are errors. `\d`, `\w`, `\s` and their inverses use generated Python
Unicode 16.0 decimal, alphanumeric-plus-underscore and whitespace tables.
`\b` and `\B` use that same word definition, including Python 3.14's empty
input rule. Lone units are nonword, nondigit and nonspace.

Also supported are `^`, `$` (including Python's final-newline rule), `\A`,
`\Z`/`\z`, leading global `(?i)`, `(?m)`, `(?s)` flags in any combination,
capturing/noncapturing groups, alternation, greedy/lazy `*`, `+`, `?` and
`{min,max}` quantifiers, case-sensitive numbered backreferences to closed groups,
positive/negative lookahead, and positive/negative fixed-width lookbehind.
Lookbehind containing a backreference is outside this subset. A global flag
after pattern content, malformed escape, invalid range or invalid repetition
returns an invalid-pattern error. Assertions retain their original text context.
Explicit repetition counts must be below Python's reserved maximum of
4,294,967,295.

Extended, ASCII, explicit Unicode-mode and scoped flags;
named Unicode escapes (`\N{...}`); named, atomic, conditional and comment groups;
possessive quantifiers; and backend compilation/resource limits return
`unsupported code-point regex` errors with their feature named. CPython-invalid
syntax — including locale flags on string patterns (`(?L)`), global disabled
flags without a scope (`(?-i)`), invalid escapes (`\p`, `\P`, `\k`, `\g`),
variable-width lookbehind, malformed escapes, undefined character names,
invalid ranges and invalid repetitions — returns `invalid code-point regex`
errors. Character names are judged as CPython 3.14.4 judges them against Unicode
16.0.0: names, aliases and algorithmic Hangul, CJK and Tangut names must resolve
to one code point, which then takes part in range and width checks. A lone
backslash ending the pattern right after `\N`, a name's closing brace or a
quantifier is reported first, as CPython's one-token read-ahead reports it.
`tools/unicode_names.py` regenerates the packed name tables from CPython
3.14.4's `Modules/unicodename_db.h`. This is a bounded dialect, not a
pass-through for arbitrary backend syntax. Backend compilation, resource and
backtracking errors also return `Result`, never a negative match.
Patterns longer than 16,384 code points or nested beyond 128 groups are explicitly
refused before engine construction.

Category and boundary membership is unchanged by `i`. Every category atom and
boundary is emitted in a backend scope with folding disabled. Classes keep
categories separate from literal ranges: unions combine folded literals with
case-invariant categories, and inverse classes complement that union.

Ignore-case backreferences are explicitly refused, even on ASCII input.
Python's backreference comparison is a different relation from literal/set
folding; this adapter does not implement it. Case-sensitive references remain.
Capturing groups that are structurally nullable anywhere inside a repetition
(including optional/bounded repetition) are refused, as are capturing groups
under a zero repeat such as `(a){0}`. `(a?)*` and `(a|())*` therefore refuse.
All repetitions whose bodies are structurally nullable are also refused with
`nullable repetition body`, whether capturing or noncapturing, greedy or lazy,
optional, zero-count or bounded. Examples include `(?:a?|b)*`, `(?:(a)?|b)*`
and `(?:\b|a*\W+?){0,2}`. Removing captures does not exempt a nullable body.
Unquantified nullable groups and non-nullable repeated bodies remain admitted.
For example, `a*` remains admitted: its body consumes one point even though
the repeat itself can match empty.
One postorder AST walk computes nullability and admission together, including
empty alternatives, zero-minimum repeats, assertions/boundaries, and the prior
referenced group's facts. Zero-width assertions are conservatively nullable;
this does not attempt to prove whether their conditions can succeed.
Capture vectors always have the pattern's syntactic group count
plus one; absent groups are `None`, including any optimized out by the backend.
These restrictions affect regex consumers instead of substituting different
capture-update rules.

Ignore-case operations refuse if either the pattern's decoded literals/ranges
or the subject contains a generated special-fold point, even without surrogates.
The set is generated by comparing every scalar's Python 3.14 fold-equivalence
class with the pinned engine and retaining exceptional non-ASCII vertices,
plus Python's non-ASCII-to-ASCII bridges. The current set is U+0130, U+0131,
U+017F and U+212A. Removing these points makes the compared fold classes agree;
ordinary ASCII folding remains available. This explicit restriction affects
watch/match callers and built-in ignore-case indicators. No caller receives a
successful negative result for a refused operand. Tables are versioned source
data, rather than a claim about future runtime Unicode versions.

Patterns share engines by complete point sequence in a bounded process-global
**16-entry LRU** for common built-in and caller expressions.
Eviction releases the cache reference; active handles retain their engines.
Reconstructing an evicted pattern may compile again. The same tree compiles an
ASCII-domain engine and a lazy full Unicode scalar engine, each once per
compiled pattern. Restricting generated classes to ASCII for
ASCII subjects avoids building large Unicode boundary tables on ordinary
commands. This changes no fold behavior on admitted inputs; non-ASCII/ASCII
fold bridges are among the generated refusals. Scalar text uses its compiled
engine on its UTF-8 cache directly. Only a pattern or subject with a lone unit invokes the
collision-free alphabet allocator. It first selects the lowest collision-free
contiguous 2,048-point window in planes 15–16 (`U+F0000..=U+10FFFD`) and then
in unassigned planes 4–13 (`U+40000..=U+DFFFD`), caching contiguous bases in a
per-pattern **two-entry alphabet LRU**; if all 384 contiguous windows are
occupied, a one-shot sparse allocator collects 2,048 free scalars across planes
4–13 and 15–16, refusing only when fewer than 2,048 free scalars remain across
all 786,430 points in those bands. Hits promote entries; misses evict the least
recently used entry before engine compilation (without holding the cache lock
during compilation). Translated engines are cached by alphabet;
original scalars and U+FFFD remain distinct. Exhausted alphabets return errors.
`Regex::as_str()` renders lone surrogates as `\uxxxx` (or `\U0000xxxx` when
escaped by an immediately preceding odd run of `\`). This keeps a surrogate
distinct from a literal `\` followed by `uXXXX`. Recompiling `as_str()` preserves
match behavior when the rendered pattern fits the parser's 16,384-code-point
limit. The expanded escapes count toward that limit.
The `regex-syntax = "=0.8.11"` runtime dependency pins the simple-fold engine
to Unicode 16.0.0 (matching CPython 3.14) across consumer lockfiles; table
digests and fold-orbit witnesses are verified in `tests/unicode_tables.rs` and
`tests/lowercase_tables.rs`.
Results use code-point ranges. Both all-match APIs remain because audit needs
them for path and URL evidence. They follow Python's `finditer` advance rule:
after an empty match, a nonempty match at that same position is still eligible.
An auxiliary engine, compiled once on demand, rejects only the empty result at
the retry position, allowing normal backtracking and preserving capture numbers.

Windows paths preserve UTF-16 units; non-Windows OS-path conversion requires
valid scalar UTF-8. Prefer `PyString::try_from_os` and `PyString::try_to_os`
(returning `Result<_, OsConversionError>`) at fallible boundaries; `from_os`
and `to_os` remain as panicking convenience wrappers on non-Windows platforms.
The library performs no I/O or process invocation.

```text
cargo test --locked -j 8
cargo clippy --locked --all-targets -- -D warnings
```

## License

The project is licensed under the MIT License. See [LICENSE](LICENSE).

The [third-party notice](src/regex/NAMES_NOTICE.txt) documents the Python-derived
Unicode tables, including `src/lowercase.rs` and `src/unicode.rs`.

The character-name tables `src/regex/names_dawg.bin` and
`src/regex/names_points.bin` are derived from CPython 3.14.4's
`Modules/unicodename_db.h`, which CPython generates from the Unicode Character
Database 16.0.0, and `src/regex/names.rs` ports CPython's name lookup.
The notice summarizes the changes. It and
[CPython's license](src/regex/LICENSE-CPYTHON.txt) (including the PSF License
Agreement) and the [Unicode License V3](src/regex/LICENSE-UNICODE.txt)
must accompany every copy of the tables, including builds that embed them.
