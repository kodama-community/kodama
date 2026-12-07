// Copyright (c) 2025 Kodama Project. All rights reserved.
// Released under the GPL-3.0 license as described in the file LICENSE.
// Authors: Kokic (@kokic), Spore (@s-cerevisiae)

use std::{
    collections::{HashSet, VecDeque},
    iter, mem,
};

use camino::Utf8PathBuf;
use eyre::{eyre, WrapErr};
use pulldown_cmark::{Options, ParseError, Parser};

use crate::{
    entry::HTMLMetaData,
    environment,
    environment::input_path,
    markdown::{
        content::to_contents, embed_markdown::Embed, figure::Figure, filter_raw_html,
        footnote::Footnote, ignore_paragraph, metadata::Metadata, text_elaborator::TextElaborator,
        typst_image::TypstImage,
    },
    slug::Slug,
};

use super::anonymous_slug::AnonymousSlugState;
use super::subtree_slug::ensure_unique_section_slugs;
use super::{section::LazyContent, HTMLContent, ParseDiagnostics, UnresolvedSection};

mod source;
mod subtree;
pub(crate) use source::MarkdownLocation;
use subtree::{
    apply_subtree_defaults, compose_subtree_source, extract_shared_reference_definitions,
    extract_subtrees_nested, patch_root_subtree_embeds, SubtreeSpec,
};

pub const OPTIONS: Options = Options::ENABLE_MATH
    .union(Options::ENABLE_YAML_STYLE_METADATA_BLOCKS)
    .union(Options::ENABLE_TABLES)
    .union(Options::ENABLE_SMART_PUNCTUATION)
    .union(Options::ENABLE_FOOTNOTES)
    .union(Options::ENABLE_GFM)
    .union(Options::ENABLE_STRIKETHROUGH)
    .union(Options::ENABLE_TASKLISTS)
    .union(Options::ENABLE_WIKILINKS)
    .union(Options::ENABLE_DEFINITION_LIST)
    .union(Options::ENABLE_HEADING_ATTRIBUTES);

fn markdown_path(slug: Slug) -> Utf8PathBuf {
    input_path(format!("{}.{}", slug, environment::markdown_suffix()))
}

pub(crate) fn parse_markdown_sections(
    source_slug: Slug,
    diagnostics: &ParseDiagnostics,
) -> eyre::Result<Vec<(Slug, UnresolvedSection)>> {
    let path = markdown_path(source_slug);
    let source = std::fs::read_to_string(&path)
        .wrap_err_with(|| eyre!("failed to read markdown file `{path}`"))?;
    parse_markdown_sections_with_location(
        &source,
        source_slug,
        diagnostics,
        MarkdownLocation::new(path.as_std_path(), &source),
    )
}

#[cfg(test)]
pub(super) fn parse_markdown_sections_from_source(
    source: &str,
    source_slug: Slug,
    diagnostics: &ParseDiagnostics,
) -> eyre::Result<Vec<(Slug, UnresolvedSection)>> {
    let path = markdown_path(source_slug);
    parse_markdown_sections_with_location(
        source,
        source_slug,
        diagnostics,
        MarkdownLocation::new(path.as_std_path(), source),
    )
}

fn parse_markdown_sections_with_location(
    source: &str,
    source_slug: Slug,
    diagnostics: &ParseDiagnostics,
    location: MarkdownLocation<'_>,
) -> eyre::Result<Vec<(Slug, UnresolvedSection)>> {
    let extracted = extract_subtrees_nested(source, 0, source_slug, source_slug, location)?;
    let shared_reference_definitions = extract_shared_reference_definitions(&extracted.root_source);

    let mut root = parse_markdown_source_with_location(
        &extracted.root_source,
        source_slug,
        source_slug,
        diagnostics,
        location.with_map(&extracted.root_source),
    )
    .wrap_err_with(|| eyre!("failed to parse root markdown section `{source_slug}`"))?;
    patch_root_subtree_embeds(&mut root, &extracted.subtrees)?;

    let mut sections = vec![(source_slug, root)];
    let mut used_slugs = HashSet::from([source_slug]);
    let mut pending: VecDeque<(SubtreeSpec, Slug)> = VecDeque::new();
    let mut anonymous_slugs = AnonymousSlugState::default();

    for subtree in extracted.subtrees {
        used_slugs.insert(subtree.slug);
        let nested_base_slug = if subtree.anonymous {
            source_slug
        } else {
            subtree.slug
        };
        pending.push_back((subtree, nested_base_slug));
    }

    while let Some((subtree, nested_base_slug)) = pending.pop_front() {
        let extracted_nested = extract_subtrees_nested(
            &subtree.body,
            subtree.body_start,
            nested_base_slug,
            subtree.source_slug,
            location,
        )?;
        let mut nested_subtrees = extracted_nested.subtrees;
        for nested in &mut nested_subtrees {
            nested.source_slug = subtree.source_slug;
            if nested.anonymous && used_slugs.contains(&nested.slug) {
                nested.slug =
                    anonymous_slugs.allocate_with_used(nested.source_slug, &mut used_slugs);
            } else {
                used_slugs.insert(nested.slug);
            }
        }
        let subtree_source =
            compose_subtree_source(extracted_nested.root_source, &shared_reference_definitions);
        let mut section = parse_markdown_source_with_location(
            &subtree_source,
            subtree.slug,
            subtree.source_slug,
            diagnostics,
            location.with_map(&subtree_source),
        )
        .wrap_err_with(|| {
            eyre!(
                "failed to parse subtree section `{}` (from `{}`)",
                subtree.slug,
                source_slug
            )
        })?;
        patch_root_subtree_embeds(&mut section, &nested_subtrees)?;
        apply_subtree_defaults(&mut section, &subtree);

        for nested in nested_subtrees {
            let next_base_slug = if nested.anonymous {
                nested_base_slug
            } else {
                nested.slug
            };
            pending.push_back((nested, next_base_slug));
        }

        sections.push((subtree.slug, section));
    }

    ensure_unique_section_slugs(&sections, source_slug, "subtree")?;
    Ok(sections)
}

#[cfg(test)]
pub(super) fn parse_markdown_source(
    source: &str,
    slug: Slug,
    source_slug: Slug,
    diagnostics: &ParseDiagnostics,
) -> eyre::Result<UnresolvedSection> {
    let path = markdown_path(source_slug);
    parse_markdown_source_with_location(
        source,
        slug,
        source_slug,
        diagnostics,
        MarkdownLocation::new(path.as_std_path(), source),
    )
}

fn parse_markdown_source_with_location(
    source: &str,
    slug: Slug,
    source_slug: Slug,
    diagnostics: &ParseDiagnostics,
    location: MarkdownLocation<'_>,
) -> eyre::Result<UnresolvedSection> {
    let mut metadata = HTMLMetaData::with_slug_ext(slug, environment::markdown_suffix());
    let mut parser = Parser::new_ext(source, OPTIONS).into_offset_iter();
    let events = iter::from_fn(|| {
        parser
            .try_next()
            .map_err(|err| location.parse_error(0, err))
            .transpose()
    });
    let mut error = None;
    let events = Metadata::process(events, &mut metadata, diagnostics, location);
    let events = events.map_while(stop_at_error(&mut error)).fuse();
    let events = filter_raw_html(events, environment::allow_unsafe_html());
    let content = {
        let events = crate::html::free_urls::images(events, source_slug);
        let events = Footnote::process(events, slug);
        let events = Figure::process(events);
        let resource_slug = if environment::is_free() {
            source_slug
        } else {
            slug
        };
        let events = TypstImage::process(events, resource_slug, diagnostics);
        let events =
            TextElaborator::process(events).with_enabled(environment::elaborate_cjk_text());
        let events = Embed::process(events, resource_slug, diagnostics);
        normalize_html_content(to_contents(events, slug, diagnostics))
    };
    if let Some(err) = error {
        return Err(err);
    }

    Ok(UnresolvedSection { metadata, content })
}

pub(crate) fn parse_spanned_markdown(
    markdown_input: &str,
    slug: Slug,
    diagnostics: &ParseDiagnostics,
) -> Result<HTMLContent, ParseError> {
    let mut parser = Parser::new_ext(markdown_input, OPTIONS);
    let mut error = None;
    let events = iter::from_fn(|| parser.try_next().transpose());
    let events = events.map_while(stop_at_error(&mut error)).fuse();
    let events = filter_raw_html(events, environment::allow_unsafe_html());
    let events = ignore_paragraph(events);
    let events = crate::html::free_urls::images(events, slug);
    let events = Footnote::process(events, slug);
    let events = TypstImage::process(events, slug, diagnostics);
    let events = TextElaborator::process(events).with_enabled(environment::elaborate_cjk_text());
    let events = Embed::process(events, slug, diagnostics);
    let content = normalize_html_content(to_contents(events, slug, diagnostics));
    error.map_or(Ok(content), Err)
}

/// Record the first parse error and stop sending events to the renderer.
fn stop_at_error<T, E>(error: &mut Option<E>) -> impl FnMut(Result<T, E>) -> Option<T> + '_ {
    |event| match event {
        Ok(event) => Some(event),
        Err(err) => {
            *error = Some(err);
            None
        }
    }
}

fn normalize_html_content(mut content: Vec<LazyContent>) -> HTMLContent {
    if let [LazyContent::Plain(html)] = content.as_mut_slice() {
        HTMLContent::Plain(mem::take(html))
    } else {
        HTMLContent::Lazy(content)
    }
}

#[cfg(test)]
mod tests;
