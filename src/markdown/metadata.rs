// Copyright (c) 2025 Kodama Project. All rights reserved.
// Released under the GPL-3.0 license as described in the file LICENSE.
// Authors: Kokic (@kokic), Spore (@s-cerevisiae)

use std::ops::Range;

use crate::{
    compiler::{
        markdown::{parse_spanned_markdown, MarkdownLocation},
        section::HTMLContent,
        ParseDiagnostics,
    },
    entry::{is_plain_metadata, HTMLMetaData, KEY_TAXON, KEY_TITLE},
    slug::Slug,
};
use eyre::eyre;
use pulldown_cmark::{Event, Tag, TagEnd};

pub struct Metadata<'m, 's, E> {
    events: E,
    diagnostics: &'m ParseDiagnostics,
    state: bool,
    metadata: &'m mut HTMLMetaData,
    location: MarkdownLocation<'s>,
}

impl<'m, 's, E> Metadata<'m, 's, E> {
    pub(crate) fn process(
        events: E,
        metadata: &'m mut HTMLMetaData,
        diagnostics: &'m ParseDiagnostics,
        location: MarkdownLocation<'s>,
    ) -> Self {
        Self {
            events,
            diagnostics,
            state: false,
            metadata,
            location,
        }
    }
}

impl<'e, E: Iterator<Item = eyre::Result<(Event<'e>, Range<usize>)>>> Iterator
    for Metadata<'_, '_, E>
{
    type Item = eyre::Result<Event<'e>>;

    fn next(&mut self) -> Option<Self::Item> {
        for event in self.events.by_ref() {
            let (e, span) = match event {
                Ok(event) => event,
                Err(err) => return Some(Err(err)),
            };
            match e {
                Event::Start(Tag::MetadataBlock(_)) => {
                    self.state = true;
                }
                Event::End(TagEnd::MetadataBlock(_)) => {
                    self.state = false;
                }
                Event::Text(ref text) => {
                    if !self.state || text.trim().is_empty() {
                        return Some(Ok(e));
                    }
                    if let Err(e) = parse_metadata(
                        text,
                        span.start,
                        self.metadata,
                        self.diagnostics,
                        self.location,
                    ) {
                        return Some(Err(e.wrap_err("failed to parse metadata")));
                    }
                }
                _ => return Some(Ok(e)),
            }
        }
        None
    }
}

/// A metadata text event can contain one line or several. `start` is its
/// byte offset in the section, before trimming the key and value.
fn parse_metadata(
    s: &str,
    start: usize,
    metadata: &mut HTMLMetaData,
    diagnostics: &ParseDiagnostics,
    location: MarkdownLocation<'_>,
) -> eyre::Result<()> {
    let current_slug = metadata
        .slug()
        .ok_or_else(|| eyre!("missing `slug` while parsing metadata block"))?;

    let mut line_start = start;
    for raw in s.split_inclusive('\n') {
        let line = raw.lines().next().unwrap_or_default();
        if !line.trim().is_empty() {
            let (key, val) = line.split_once(':').ok_or_else(|| {
                location.diagnostic(
                    line_start + line.len() - line.trim_start().len(),
                    format_args!("invalid metadata: expected `name: value`, found `{line}`"),
                )
            })?;
            let value_start = line_start + line.len() - val.trim_start().len();
            parse_metadata_value(
                key.trim(),
                val.trim(),
                current_slug,
                metadata,
                diagnostics,
                (location, value_start),
            )?;
        }
        line_start += raw.len();
    }
    Ok(())
}

fn parse_metadata_value(
    key: &str,
    value: &str,
    current_slug: Slug,
    metadata: &mut HTMLMetaData,
    diagnostics: &ParseDiagnostics,
    (location, start): (MarkdownLocation<'_>, usize),
) -> eyre::Result<()> {
    if is_plain_metadata(key) {
        return metadata
            .builtin
            .assign(key, value, current_slug)
            .map(|_| ())
            .map_err(|err| location.diagnostic(start, err));
    }

    let parsed = parse_spanned_markdown(value, current_slug, diagnostics)
        .map_err(|err| location.parse_error(start, err))?;
    match key {
        KEY_TITLE => metadata.title = Some(parsed),
        KEY_TAXON => {
            metadata.taxon = Some(match parsed {
                HTMLContent::Plain(v) => HTMLContent::Plain(display_taxon(&v)),
                other => other,
            })
        }
        _ => {
            metadata.custom.insert(key.to_string(), parsed);
        }
    }
    Ok(())
}

/// Format the taxon string for display.
pub fn display_taxon(s: &str) -> String {
    // Capitalize the first letter and add a period and space at the end.
    match s.split_at_checked(1) {
        Some((first, rest)) => format!("{}. ", first.to_uppercase() + rest),
        _ => format!("{}. ", s),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metadata_with_slug(slug: &str) -> HTMLMetaData {
        HTMLMetaData::with_slug_ext(Slug::new(slug), "md")
    }

    fn parse_test_metadata(source: &str, metadata: &mut HTMLMetaData) {
        parse_metadata(
            source,
            0,
            metadata,
            &ParseDiagnostics::default(),
            MarkdownLocation::new(std::path::Path::new("index.md"), source),
        )
        .unwrap();
    }

    #[test]
    fn test_page_title_is_plain_text_and_not_elaborated() {
        crate::environment::mock_environment().unwrap();

        let mut metadata = metadata_with_slug("index");
        parse_test_metadata("page-title: 中文", &mut metadata);

        let parsed = metadata.page_title().unwrap_or_default().to_string();
        assert_eq!(parsed, "中文");
        assert!(!parsed.contains("<span"));
    }

    #[test]
    fn test_title_stays_rich_and_allows_text_elaboration() {
        crate::environment::mock_environment().unwrap();

        let mut metadata = metadata_with_slug("index");
        parse_test_metadata("title: 中文", &mut metadata);

        let parsed = metadata
            .title()
            .and_then(HTMLContent::as_str)
            .unwrap_or_default()
            .to_string();
        assert!(parsed.contains("<span lang=\"zh\">"));
    }

    #[test]
    fn test_taxon_keeps_display_formatting() {
        crate::environment::mock_environment().unwrap();

        let mut metadata = metadata_with_slug("index");
        parse_test_metadata("taxon: remark", &mut metadata);

        let parsed = metadata
            .taxon()
            .and_then(HTMLContent::as_str)
            .unwrap_or_default()
            .to_string();
        assert_eq!(parsed, "Remark. ");
    }
}
