# Consumer pattern inventory

The scope was derived from the two machine-tools reference commands and a
search of machine-tools Python, Markdown, PowerShell, command and TOML callers
and documentation. No concrete external `--watch` or `--match` recipe appeared
in that search: the documented public form is repeatable `NAME=REGEX`, compiled
with ignore-case enabled. That public form now accepts the README's declared
subset. It does not promise arbitrary Python or backend regex syntax.

Audit's built-ins (Python raw-string spellings; flags shown separately):

```text
PATH: (?<![\w.])(?:[A-Za-z]:[/\\][^'"\s;|)`<>,]*|/[a-zA-Z]/[^'"\s;|)`<>,]*)
QUOTED: (["'])((?:[A-Za-z]:[/\\]|/[a-zA-Z]/)[^"'\n]*)\1
URL [i]: https?://[^\s'"<>)`]+
NET [i]: https?://|\bcurl\b|\bwget\b|Invoke-WebRequest|Invoke-RestMethod|\biwr\b|\birm\b|\bgh\s|\bgit\s+(?:clone|fetch|pull)\b|\bpip3?\s|\bnpm\s
climb: \.\.[/\\]
env path [i]: \$env:|%[A-Za-z_]+%|\$HOME\b|\$\{?USERPROFILE|(?<![\w/])~[/\\]
recursive [i]: -Recurse\b|\brg\b|\bgrep\s+-[a-zA-Z]*r|\bfind\s|\bdir\s+/s\b|Get-ChildItem[^|;]*-R
DIRHEAD [m]: ^\s*Directory:\s*(.+?)\s*$
normalization drive prefix: ^/([a-zA-Z])/(.*)$
normalization slash runs: /+
```

Folder recognition also uses a full match of PATH, compiled as `^(?:PATH)$`.
Native normalization uses point operations for the drive-prefix and slash-run
rules. Glob selection generates dotall `\A...\z` patterns from literal points,
`.*`, `.`, and point/range classes after Windows filename normalization.

Route's built-ins:

```text
path suffix: :\d+$
TOKEN: `([^`]+)`
RANGE: `([\w.-]+)/([A-Za-z.]*?)(\d+)`\s*(?:to|through|-|–)\s*`(?:[\w.-]+/)?\2(\d+)`
Hand-offs heading [m]: ^#+\s*\d*\.?\s*Hand-offs.*?$
next heading: ^#+\s
observer token full match: [\w.-]+/[\w.-]+
```

Route's suffix uses the shared adapter. Its Markdown prose is decoded from
strict UTF-8 and retains the scalar built-in matcher. None of these built-ins
needs scoped flags, named groups, conditional groups, variable-width lookbehind
or possessive quantifiers. Audit needs positive/negative lookahead, fixed-width
lookbehind and case-sensitive numbered backreferences, so those constructs remain in the
declared grammar. Path and URL extraction need all-match iteration; existence
checks alone would lose evidence.
