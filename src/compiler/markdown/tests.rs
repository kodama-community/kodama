// Copyright (c) 2025 Kodama Project. All rights reserved.
// Released under the GPL-3.0 license as described in the file LICENSE.
// Authors: Kokic (@kokic)

use super::*;
use crate::{
    compiler::section::{LazyContent, TypstFigure, TypstFigureKind},
    slug::Slug,
};

#[test]
pub fn test_table_td() {
    let source = "| a | b |\n| - | - |\n| c | d |";
    let mocked_slug = Slug::new("-");

    let diagnostics = ParseDiagnostics::default();
    let events = pulldown_cmark::Parser::new_ext(source, OPTIONS);
    let events = Footnote::process(events, mocked_slug);
    let events = Figure::process(events);
    let events = TypstImage::process(events, mocked_slug, &diagnostics);
    let events = TextElaborator::process(events);
    let events = Embed::process(events, mocked_slug, &diagnostics);

    let content = normalize_html_content(to_contents(events, mocked_slug, &diagnostics));
    assert_eq!(content.as_str().unwrap(), "<table><thead><tr><th>a</th><th>b</th></tr></thead><tbody>\n<tr><td>c</td><td>d</td></tr>\n</tbody></table>\n");
}

#[test]
pub fn test_code_block() {
    let source = "```rs\nlet x = 1;\n```";
    let mocked_slug = Slug::new("-");

    let diagnostics = ParseDiagnostics::default();
    let events = pulldown_cmark::Parser::new_ext(source, OPTIONS);
    let events = Footnote::process(events, mocked_slug);
    let events = Figure::process(events);
    let events = TypstImage::process(events, mocked_slug, &diagnostics);
    let events = TextElaborator::process(events);
    let events = Embed::process(events, mocked_slug, &diagnostics);

    let content = normalize_html_content(to_contents(events, mocked_slug, &diagnostics));
    assert_eq!(
        content.as_str().unwrap(),
        "<pre><code class=\"language-rs\">let x = 1;\n</code></pre>\n"
    );
}

#[test]
pub fn test_reference_link() {
    let source =
        "---\nlink: [Alice][example]\n---\n\n[Bob][example]\n\n[example]: https://example.com";
    let mocked_slug = Slug::new("-");

    let diagnostics = ParseDiagnostics::default();
    let events = pulldown_cmark::Parser::new_ext(source, OPTIONS);
    let events = Footnote::process(events, mocked_slug);
    let events = Figure::process(events);
    let events = TypstImage::process(events, mocked_slug, &diagnostics);
    let events = TextElaborator::process(events);
    let events = Embed::process(events, mocked_slug, &diagnostics);

    let content = normalize_html_content(to_contents(events, mocked_slug, &diagnostics));
    assert_eq!(content.as_str().unwrap(), "<p><span class=\"link external\"><a href=\"https://example.com\" title=\"Bob [https://example.com]\">Bob</a></span></p>\n");
}

#[test]
pub fn test_parse_spanned_markdown_wraps_cjk_text() {
    let content = parse_spanned_markdown(
        "hello \u{4e2d}\u{6587} world",
        Slug::new("-"),
        &ParseDiagnostics::default(),
    )
    .unwrap();
    assert_eq!(
        content.as_str().unwrap(),
        "hello <span lang=\"zh\">\u{4e2d}\u{6587}</span> world"
    );
}

#[test]
pub fn test_parse_spanned_markdown_drops_raw_html_tags_when_disabled() {
    let content = parse_spanned_markdown(
        r#"safe <span class="x">ok</span>"#,
        Slug::new("-"),
        &ParseDiagnostics::default(),
    )
    .unwrap();
    assert_eq!(content.as_str().unwrap(), "safe ok");
}

#[test]
pub fn test_parse_spanned_markdown_preserves_raw_html_when_allowed_by_config() {
    use std::fs;

    let root = crate::test_io::case_dir("parser-allow-unsafe-html");
    fs::create_dir_all(root.as_std_path()).unwrap();
    let config_path = root.join("Kodama.toml");
    fs::write(
        config_path.as_std_path(),
        r#"
[build]
allow-unsafe-html = true
"#,
    )
    .unwrap();

    crate::environment::with_test_environment(
        root.clone(),
        crate::environment::BuildMode::Publish,
        || {
            crate::environment::init_environment(
                &crate::config::ConfigSource::file(config_path.as_path()),
                crate::environment::BuildMode::Publish,
            )
            .unwrap();

            let content = parse_spanned_markdown(
                r#"safe <span class="x">ok</span>"#,
                Slug::new("-"),
                &ParseDiagnostics::default(),
            )
            .unwrap();
            assert_eq!(
                content.as_str().unwrap(),
                r#"safe <span class="x">ok</span>"#
            );
        },
    );

    let _ = fs::remove_dir_all(root.as_std_path());
}

#[test]
pub fn test_typst_figure_content_is_base_url_independent() {
    use std::fs;

    let root = crate::test_io::case_dir("parser-typst-figure-base-url");
    fs::create_dir_all(root.as_std_path()).unwrap();
    let mut config = crate::config::Config::default();
    config.kodama.base_url = "https://example.com/".to_string();

    crate::environment::with_test_environment_config(
        root.clone(),
        crate::environment::BuildMode::Publish,
        config,
        || {
            let section = parse_markdown_source(
                "[](/guide/fig.typ#:block)",
                Slug::new("guide/index"),
                Slug::new("guide/index"),
                &ParseDiagnostics::default(),
            )
            .unwrap();
            let HTMLContent::Lazy(contents) = section.content else {
                panic!("expected lazy content, got {:?}", section.content);
            };
            assert!(
                contents.iter().any(|content| matches!(
                    content,
                    LazyContent::TypstFigure(TypstFigure {
                        svg_url,
                        kind: TypstFigureKind::Block,
                        ..
                    }) if svg_url == "guide/fig.svg"
                )),
                "typst figure should keep a relative `svg_url` in parsed content, got {contents:?}"
            );
        },
    );

    let _ = fs::remove_dir_all(root.as_std_path());
}
