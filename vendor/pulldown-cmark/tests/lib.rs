#![cfg(feature = "html")]

use pulldown_cmark::{Options, Parser};

#[rustfmt::skip]
mod suite;

fn suite_parser(
    input: &str,
    smart_punct: bool,
    metadata_blocks: bool,
    old_footnotes: bool,
    _subscript: bool, // Kept for the vendored generated test calls.
    wikilinks: bool,
    deflists: bool,
) -> Parser<'_> {
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_MATH);
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    if wikilinks {
        opts.insert(Options::ENABLE_WIKILINKS);
    }
    opts.insert(Options::ENABLE_TASKLISTS);
    opts.insert(Options::ENABLE_GFM);
    if old_footnotes {
        opts.insert(Options::ENABLE_OLD_FOOTNOTES);
    } else {
        opts.insert(Options::ENABLE_FOOTNOTES);
    }
    if metadata_blocks {
        opts.insert(Options::ENABLE_YAML_STYLE_METADATA_BLOCKS);
        opts.insert(Options::ENABLE_PLUSES_DELIMITED_METADATA_BLOCKS);
    }
    if smart_punct {
        opts.insert(Options::ENABLE_SMART_PUNCTUATION);
    }
    opts.insert(Options::ENABLE_HEADING_ATTRIBUTES);
    if deflists {
        opts.insert(Options::ENABLE_DEFINITION_LIST);
    }

    Parser::new_ext(input, opts)
}

#[inline(never)]
#[track_caller]
pub fn test_markdown_html(
    input: &str,
    output: &str,
    smart_punct: bool,
    metadata_blocks: bool,
    old_footnotes: bool,
    subscript: bool,
    wikilinks: bool,
    deflists: bool,
) {
    let mut parser = suite_parser(
        input,
        smart_punct,
        metadata_blocks,
        old_footnotes,
        subscript,
        wikilinks,
        deflists,
    );
    // Parse to completion first: an early end from the infallible iterator
    // could otherwise let partial output match the expected HTML.
    let events =
        std::iter::from_fn(|| parser.try_next().transpose()).collect::<Result<Vec<_>, _>>();
    let actual = events.map(|events| {
        let mut html = String::new();
        pulldown_cmark::html::push_html(&mut html, events.into_iter());
        html_standardize(&html)
    });
    assert_eq!(
        actual.map_err(|err| err.to_string()),
        Ok(html_standardize(output))
    );
}

#[track_caller]
pub fn test_markdown_error(
    input: &str,
    expected: &str,
    smart_punct: bool,
    metadata_blocks: bool,
    old_footnotes: bool,
    subscript: bool,
    wikilinks: bool,
    deflists: bool,
) {
    let mut parser = suite_parser(
        input,
        smart_punct,
        metadata_blocks,
        old_footnotes,
        subscript,
        wikilinks,
        deflists,
    );
    let result = std::iter::from_fn(|| parser.try_next().transpose())
        .try_for_each(|event| event.map(|_| ()));
    assert_eq!(
        result.map_err(|err| err.to_string()),
        Err(expected.to_owned())
    );
}

fn html_standardize(s: &str) -> String {
    s.replace("<br>", "<br />")
        .replace("<br/>", "<br />")
        .replace("<hr>", "<hr />")
        .replace("<hr/>", "<hr />")
        // permit extra or missing line breaks only between tags
        .replace(">\n<", "><")
}
