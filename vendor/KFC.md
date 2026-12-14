# (Experimental) Kodama Flavored CommonMark

KFC amends [CommonMark 0.31.2](https://spec.commonmark.org/0.31.2/). For the [optional extensions](https://docs.rs/pulldown-cmark/0.13.5/pulldown_cmark/struct.Options.html) `ENABLE_MATH`, `ENABLE_FOOTNOTES`, and `ENABLE_STRIKETHROUGH`, the [pulldown-cmark 0.13.5 parser](https://docs.rs/crate/pulldown-cmark/0.13.5/source/src/parse.rs) defines any rules not specified below.

## Blocks

Headings must use ATX syntax, code blocks must use backtick fences, and thematic breaks must use `-`.

## References and text

- Footnotes use `[^id]` and `[^id]: text`. Reference link, reference image, and footnote labels are case-sensitive (no Unicode case folding).
- HTML character references stay literal in Markdown, including link destinations and titles. Write `©` and `/?a=1&b=2` directly. Raw HTML and HTML output escaping are unchanged.

## Inline delimiters

Whitespace, punctuation, and word boundaries do not restrict `*`, `~`, or `$` runs. Only `_` and `__` retain CommonMark’s [opening and closing conditions](https://spec.commonmark.org/0.31.2/#emphasis-and-strong-emphasis). Use CommonMark backslash escapes for literal markers, e.g. `\$5 to \$10`.

`$…$` is inline math; `$$…$$` is display math. TeX handles scripts in math, e.g. `$x_i^2$`. Markdown has no superscript, subscript, or `==…==` highlight syntax.

### Strikethrough and emphasis

Pair strikethrough (`~`, `~~`) first. Then pair emphasis (`*`, `_`) and strong emphasis (`**`, `__`) together, treating each strikethrough’s contents as a separate scope. Both passes skip code and math contents.

In each pass, scan maximal runs of the same unescaped marker from left to right within each inline scope. Runs of three or more markers stay literal. A shorter run closes the nearest identical unmatched opener if it can. Otherwise it opens if allowed. Pairs can nest but cannot cross: intervening unmatched openers become literal when a pair closes. All unpaired runs stay literal.

- `foo_bar_baz` stays literal; `foo*bar*baz` emphasizes `bar`.
- `*a _b* c_` emphasizes `a _b` (first to close wins).
- `*a ~b* c~` strikes out `b* c` (strikethrough wins).
