use pulldown_cmark::{Event, Options, Parser};

#[track_caller]
fn assert_parses(mut parser: Parser<'_>) {
    let result = std::iter::from_fn(|| parser.try_next().transpose())
        .try_for_each(|event| event.map(|_| ()));
    assert_eq!(result.map_err(|err| err.to_string()), Ok(()));
}

#[track_caller]
fn parse(md: &str) {
    assert_parses(Parser::new(md));
}

#[track_caller]
fn parse_all_options(md: &str) {
    assert_parses(Parser::new_ext(md, Options::all()));
}

#[test]
fn invalid_emphasis_in_offset_iter() {
    let mut parser = Parser::new("é\n\n*oops").into_offset_iter();
    let mut saw_text = false;
    let result = std::iter::from_fn(|| parser.try_next().transpose()).try_for_each(|item| {
        item.map(|(event, range)| {
            if let Event::Text(text) = event {
                assert_eq!(text.as_ref(), "é");
                assert_eq!(range, 0..2);
                saw_text = true;
            }
        })
    });
    assert!(saw_text, "expected text before the parse error");
    assert_eq!(
        result.map_err(|err| err.to_string()),
        Err("invalid emphasis at bytes 4..5: unclosed delimiter \"*\"".to_owned()),
    );
    assert!(matches!(parser.try_next(), Ok(None)));
}

#[test]
fn test_lists_inside_code_spans() {
    parse(
        r"- `
x
**
  *
  `",
    );
}

#[test]
fn test_fuzzer_input_1() {
    parse(">\n >>><N\n");
}

#[test]
fn test_fuzzer_input_2() {
    parse(" \u{b}\\\r- ");
}

#[test]
fn test_fuzzer_input_3() {
    parse_all_options("\n # #\r\u{1c} ");
}

#[test]
fn test_fuzzer_input_4() {
    parse_all_options("\u{0}{\tϐ}\n-");
}

#[test]
fn test_fuzzer_input_5() {
    parse_all_options(" \u{c}{}\n-\n");
}

#[test]
fn test_fuzzer_input_6() {
    parse("*\t[][\n\t<p]>\n\t[]");
}

#[test]
fn test_fuzzer_input_7() {
    parse_all_options("[][{]}\n-");
}

#[test]
fn test_fuzzer_input_8() {
    parse_all_options("a\n \u{c}{}\n-");
}

#[test]
fn test_fuzzer_input_9() {
    parse_all_options("a\n \u{c}{}\\\n-");
}

#[test]
fn test_fuzzer_input_10() {
    parse_all_options("[[    \t\n   \u{c}\u{c}\u{c}\u{c}\u{c}    {}\n-\r\u{e}\u{0}\u{0}{# }\n\u{b}\u{b}\u{b}\u{b}\u{b}\u{b}\u{b}\u{b}\u{b}\u{b}\u{0}\u{0}");
}

#[test]
fn test_fuzzer_input_11() {
    parse_all_options(
        "[[\u{c}\u{c}   \t\n   \u{c}\u{c}\u{c}\u{c}\u{c}\u{c}\u{c}\u{c}\u{c}       {}\n-\r\u{e}",
    );
}

#[test]
fn test_fuzzer_input_12() {
    parse_all_options("\u{c}-\n\u{c}\n-");
}

#[test]
fn test_fuzzer_input_13() {
    // Does not fail with Options::all():
    assert_parses(Parser::new_ext(
        ".\r> ^](\r\u{c}\r\0\0\r.\r[^\0\0\\\0\0\0^^^^^]",
        Options::ENABLE_FOOTNOTES,
    ));
}

#[test]
fn test_wrong_code_block() {
    parse(
        r##"```
 * ```
 "##,
    );
}

#[test]
fn test_unterminated_link() {
    parse("[](\\");
}

#[test]
fn test_unterminated_autolink() {
    parse("<a");
}

#[test]
fn test_infinite_loop() {
    parse("[<!W\n\\\n");
}

#[test]
fn test_html_tag() {
    parse("<script\u{feff}");
}

// all of test_bad_slice_* were found in https://github.com/raphlinus/pulldown-cmark/issues/521
#[test]
fn test_bad_slice_a() {
    parse("><a\n");
}

#[test]
fn test_bad_slice_b() {
    parse("><a a\n");
}

#[test]
fn test_bad_slice_unicode() {
    parse("><a a=\n毿>")
}

#[test]
fn test_simd_wrapping_shr_issue_651() {
    parse("`````````````````````````````````x`");
}
