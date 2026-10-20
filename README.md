# Python code-point strings

A small Rust library for Python string semantics at read-only JSON command
boundaries. `PyString` stores the complete `Vec<u32>` sequence, including isolated
surrogates. Equality, ordering and hashing use only that sequence. A UTF-8 view is
available only for scalar-only strings; there is no replacement-character view
or implicit string coercion. JSON string decoding/quoting, slicing, lowercase,
normalization helpers and Windows UTF-16 paths preserve the same code points.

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

The `regex::Regex` adapter uses a collision-free, reversible scalar alphabet for
isolated surrogates during each regex operation. It translates character ranges
in the original code-point domain, preserves one code point per engine character,
and returns code-point ranges. Original scalars, surrogate identities and literal
U+FFFD remain distinct. This also preserves equality for backreferences and
positions for lookarounds/quantifiers. Python word/digit/space classes and word
boundaries are explicit; surrogate points are nonword, nondigit and nonspace.
Dot, inverse classes, literal/range classes, captures, lookarounds and ordinary
backreferences can therefore match them normally. Errors and backtracking limits
are returned; they never become a negative match.

The adapter deliberately refuses extended, ASCII, locale, Unicode-mode, disabled
and scoped flags; named Unicode escapes, Unicode-property syntax and alternate
backreference escapes are also refused. A surrogate-containing input combined
with case-insensitive matching and the special-fold scalars U+0130, U+0131,
U+017F or U+212A is refused rather than delegated to a different fold contract.
Other syntax the underlying engine cannot compile also returns an explicit
error. Consumers must propagate these refusals. Ordinary scalar Unicode regex
tables follow the pinned Rust regex engine; this is not an exhaustive Python
runtime Unicode-version equivalence claim.

Windows paths preserve UTF-16 units; non-Windows OS-path conversion requires
valid scalar UTF-8. The library performs no I/O or process invocation.

```text
cargo test --locked -j 8
cargo clippy --locked --all-targets -- -D warnings
```
