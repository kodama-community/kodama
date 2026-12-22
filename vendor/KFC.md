# (Experimental) Kodama Flavored CommonMark

KFC amends [CommonMark 0.31.2](https://spec.commonmark.org/0.31.2/). For the [optional extensions](https://docs.rs/pulldown-cmark/0.13.5/pulldown_cmark/struct.Options.html) `ENABLE_MATH`, `ENABLE_FOOTNOTES`, and `ENABLE_STRIKETHROUGH`, the [pulldown-cmark 0.13.5 parser](https://docs.rs/crate/pulldown-cmark/0.13.5/source/src/parse.rs) defines any rules not specified below.

## Blocks

Headings must use ATX syntax, code blocks must use backtick fences, and thematic breaks must use `-`.

## References and text

- Footnotes use `[^id]` and `[^id]: text`. Reference link, reference image, and footnote labels are case-sensitive (no Unicode case folding).
- HTML character references stay literal in Markdown, including link destinations and titles. Write `©` and `/?a=1&b=2` directly. Raw HTML and HTML output escaping are unchanged.

## Inline delimiters

Whitespace, punctuation, and word boundaries do not restrict `*`, `**`, `~~`, `$`, or `$$` delimiters. Only `_` and `__` retain CommonMark’s [opening and closing conditions](https://spec.commonmark.org/0.31.2/#emphasis-and-strong-emphasis). Use CommonMark backslash escapes for literal markers, e.g. `\$5 to \$10`.

`$…$` and `\(…\)` are inline math; `$$…$$` and `\[…\]` are display math. A backslash opener pairs with the first unescaped closer of its kind, without nesting. Empty display math is allowed; empty inline math is not. Unpaired backslash delimiters follow CommonMark backslash escaping.

Inline math stays within one inline scope. Display math may occur anywhere in a paragraph, including between runs of prose. Inside a matched display span, Markdown block syntax and blank lines are literal math content. Continuation lines must still belong to the enclosing containers: strip their required prefixes, and never extend a quote, list item, or footnote to find a closer. Only actual math spans protect their contents: unmatched delimiters and markers in code, HTML attributes, or link destinations do not affect block parsing.

In table headers and body rows, `|` inside any matched inline or display math span is literal TeX, not a cell separator. Preserve `\|` verbatim inside math; it is a TeX command, not a table escape. For example, `| \(x|y\) | z |` has two cells.

TeX handles scripts in math, e.g. `$x_i^2$`. Markdown has no superscript, subscript, or `==…==` highlight syntax.

### Strikethrough and emphasis

Pair strikethrough (`~~`) first. Only runs of exactly two unescaped tildes participate; `~text~` stays literal. Then pair emphasis (`*`, `_`) and strong emphasis (`**`, `__`) together, treating each strikethrough’s contents as a separate scope. Both passes skip code and math contents.

In each pass, scan maximal runs of the same unescaped marker from left to right within each inline scope. Runs of three or more markers stay literal. A shorter run closes the nearest identical unmatched opener if it can. Otherwise it opens if allowed. Pairs can nest but cannot cross: intervening unmatched openers become literal when a pair closes. All unpaired runs stay literal.

- `foo_bar_baz` stays literal; `foo*bar*baz` emphasizes `bar`.
- `*a _b* c_` emphasizes `a _b` (first to close wins).
- `*a ~~b* c~~` strikes out `b* c` (strikethrough wins).
