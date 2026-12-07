// Copyright (c) 2025 Kodama Project. All rights reserved.
// Released under the GPL-3.0 license as described in the file LICENSE.
// Authors: Alias Qli (@AliasQli), Spore (@s-cerevisiae), Kokic (@kokic)

use super::anonymous_slug::AnonymousSlugState;
use super::subtree_slug::{ensure_unique_section_slugs, resolve_subtree_slug};
use camino::Utf8Path;
use eyre::{eyre, WrapErr};

use super::custom_tag::{HTMLParser, HTMLTagKind};
use super::section::{EmbedContent, LocalLink, SectionOption};
use super::section::{HTMLContent, HTMLContentBuilder, LazyContent};
use super::UnresolvedSection;
use crate::{
    entry::{is_plain_metadata, HTMLMetaData, KEY_SLUG, KEY_TAXON, KEY_TITLE},
    environment,
    markdown::metadata,
    slug::Slug,
    typst::cli as typst_cli,
};
use std::{borrow::Cow, collections::HashSet, str};

fn parse_bool(m: Option<&Cow<'_, str>>, def: bool) -> bool {
    match m.map(|s| s.as_ref()) {
        None | Some("auto") => def,
        Some("false") | Some("0") | Some("none") => false,
        _ => true,
    }
}

#[allow(clippy::too_many_arguments)]
fn parse_typst_html(
    html_str: &str,
    source_slug: Slug,
    current_slug: Slug,
    metadata: &mut HTMLMetaData,
    subtree_sections: &mut Vec<(Slug, UnresolvedSection)>,
    used_slugs: &mut HashSet<Slug>,
    anonymous_slugs: &mut AnonymousSlugState,
    metadata_field: Option<&str>,
    html_offset: usize,
) -> eyre::Result<HTMLContent> {
    let mut builder = HTMLContentBuilder::new();
    let mut cursor: usize = 0;

    for span in HTMLParser::new(html_str) {
        let span = span.wrap_err("failed to parse kodama tag from typst html")?;

        builder.push_str(&html_str[cursor..span.start]);
        cursor = span.end;

        let tag_location = || {
            format!(
                "`<{}>` at byte offset {} in generated Typst HTML",
                span.kind.name(),
                html_offset + span.start,
            )
        };
        let attr = |attr_name: &str| {
            span.attrs
                .get(attr_name)
                .ok_or_else(|| eyre!("missing attribute `{attr_name}` on {}", tag_location()))
        };

        let value = || {
            let value = span
                .attrs
                .get("value")
                .map_or_else(|| span.body.to_string(), |s| s.to_string());
            if value.is_empty() {
                None
            } else {
                Some(value)
            }
        };
        match span.kind {
            HTMLTagKind::Meta => {
                let key = attr("key")?.as_ref();
                let val = if let Some(value) = span.attrs.get("value") {
                    HTMLContent::Plain(value.to_string())
                } else {
                    parse_typst_html(
                        span.body,
                        source_slug,
                        current_slug,
                        &mut HTMLMetaData::default(),
                        subtree_sections,
                        used_slugs,
                        anonymous_slugs,
                        Some(key),
                        html_offset + span.body_start,
                    )?
                };
                if key == KEY_TAXON {
                    metadata.taxon = Some(match val {
                        HTMLContent::Plain(v) => HTMLContent::Plain(metadata::display_taxon(&v)),
                        other => other,
                    });
                } else if is_plain_metadata(key) {
                    let plain = val.as_str().ok_or_else(|| {
                        eyre!(
                            "metadata field `{key}` is expected to be plain text on {}",
                            tag_location(),
                        )
                    })?;
                    let metadata_slug = metadata.slug().unwrap_or(current_slug);
                    metadata
                        .builtin
                        .assign(key, plain, metadata_slug)
                        .wrap_err_with(tag_location)?;
                } else if key == KEY_TITLE {
                    metadata.title = Some(val);
                } else {
                    metadata.custom.insert(key.to_string(), val);
                }
            }
            HTMLTagKind::Embed => {
                if let Some(key) = metadata_field {
                    return Err(eyre!(
                        "section embeds are not allowed in metadata field `{key}`: {}; use a link instead",
                        tag_location(),
                    ));
                }
                let def = SectionOption::default();

                let url = attr("url")?.to_string();
                let title = value();
                let numbering = parse_bool(span.attrs.get("numbering"), def.numbering);
                let details_open = parse_bool(span.attrs.get("open"), def.details_open);
                let catalog = parse_bool(span.attrs.get("catalog"), def.catalog);
                builder.push(LazyContent::Embed(EmbedContent {
                    url,
                    title,
                    option: SectionOption::new(numbering, details_open, catalog),
                }))
            }
            HTMLTagKind::Local { span: _ } => {
                let url = attr(KEY_SLUG)?.to_string();
                let text = value();
                builder.push(LazyContent::Local(LocalLink { url, text }))
            }
            HTMLTagKind::Subtree => {
                if let Some(key) = metadata_field {
                    return Err(eyre!(
                        "Typst subtree tags are not allowed in metadata field `{key}`: {}",
                        tag_location(),
                    ));
                }

                let (subtree_slug, anonymous) = if let Some(raw_slug) = span.attrs.get("slug") {
                    let raw_slug = raw_slug.as_ref();
                    let subtree_slug =
                        resolve_subtree_slug(current_slug, raw_slug).wrap_err_with(|| {
                            eyre!(
                                "invalid Typst subtree slug `{raw_slug}` on {}",
                                tag_location()
                            )
                        })?;
                    if !used_slugs.insert(subtree_slug) {
                        return Err(eyre!(
                            "duplicate Typst subtree slug `{subtree_slug}` on {}",
                            tag_location(),
                        ));
                    }
                    (subtree_slug, false)
                } else {
                    (
                        anonymous_slugs.allocate_with_used(source_slug, used_slugs),
                        true,
                    )
                };

                let def = SectionOption::default();
                let numbering = parse_bool(span.attrs.get("numbering"), def.numbering);
                let details_open = parse_bool(span.attrs.get("open"), def.details_open);
                let catalog = parse_bool(span.attrs.get("catalog"), def.catalog);
                let option = SectionOption::new(numbering, details_open, catalog);

                let title = span
                    .attrs
                    .get("title")
                    .map(|s| s.to_string())
                    .filter(|s| !s.is_empty());
                let taxon = span
                    .attrs
                    .get("taxon")
                    .map(|s| s.to_string())
                    .filter(|s| !s.is_empty());

                builder.push(LazyContent::Embed(EmbedContent {
                    url: format!("/{subtree_slug}"),
                    title: title.clone(),
                    option,
                }));

                let mut subtree_metadata =
                    HTMLMetaData::with_slug_ext(subtree_slug, environment::typst_suffix());
                subtree_metadata.builtin.source_slug = Some(source_slug.to_string());
                if anonymous {
                    subtree_metadata.builtin.internal_anon_subtree = true;
                }
                let nested_current_slug = if anonymous {
                    current_slug
                } else {
                    subtree_slug
                };
                let subtree_content = parse_typst_html(
                    span.body,
                    source_slug,
                    nested_current_slug,
                    &mut subtree_metadata,
                    subtree_sections,
                    used_slugs,
                    anonymous_slugs,
                    None,
                    html_offset + span.body_start,
                )
                .wrap_err_with(|| {
                    eyre!(
                        "failed to parse typst subtree section `{}` in `{}`",
                        subtree_slug,
                        source_slug
                    )
                })?;
                apply_subtree_defaults(&mut subtree_metadata, title.as_deref(), taxon.as_deref());
                subtree_sections.push((
                    subtree_slug,
                    UnresolvedSection {
                        metadata: subtree_metadata,
                        content: subtree_content,
                    },
                ));
            }
        }
    }

    builder.push_str(&html_str[cursor..]);

    Ok(builder.build())
}

fn apply_subtree_defaults(metadata: &mut HTMLMetaData, title: Option<&str>, taxon: Option<&str>) {
    if metadata.title.is_none() {
        if let Some(title) = title {
            metadata.title = Some(HTMLContent::Plain(title.to_string()));
        }
    }
    if metadata.taxon.is_none() {
        if let Some(taxon) = taxon {
            metadata.taxon = Some(HTMLContent::Plain(metadata::display_taxon(taxon)));
        }
    }
}

fn parse_typst_sections_from_html(
    source_slug: Slug,
    html_str: &str,
) -> eyre::Result<Vec<(Slug, UnresolvedSection)>> {
    let html_str = if environment::is_free() {
        Cow::Owned(crate::html::free_urls::resources_in_html(
            html_str,
            source_slug,
        ))
    } else {
        Cow::Borrowed(html_str)
    };
    let mut metadata = HTMLMetaData::with_slug_ext(source_slug, environment::typst_suffix());
    metadata.builtin.source_slug = Some(source_slug.to_string());

    let mut used_slugs = HashSet::from([source_slug]);
    let mut anonymous_slugs = AnonymousSlugState::default();
    let mut subtree_sections = Vec::new();
    let content = parse_typst_html(
        &html_str,
        source_slug,
        source_slug,
        &mut metadata,
        &mut subtree_sections,
        &mut used_slugs,
        &mut anonymous_slugs,
        None,
        0,
    )?;

    let mut sections = vec![(source_slug, UnresolvedSection { metadata, content })];
    sections.extend(subtree_sections);
    ensure_unique_section_slugs(&sections, source_slug, "typst subtree")?;
    Ok(sections)
}

pub fn parse_typst_sections<P: AsRef<Utf8Path>>(
    slug: Slug,
    root_dir: P,
) -> eyre::Result<Vec<(Slug, UnresolvedSection)>> {
    let typst_root_dir = root_dir.as_ref();
    let relative_path = format!("{}.{}", slug, environment::typst_suffix());
    let html_str = typst_cli::file_to_html(&relative_path, typst_root_dir.as_ref())
        .wrap_err_with(|| eyre!("failed to compile typst file `{relative_path}` to html"))?;

    parse_typst_sections_from_html(slug, &html_str)
        .wrap_err_with(|| eyre!("failed to parse typst html structure in `{relative_path}`"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        compiler::{
            anonymous_slug::{anonymous_slug_for, ANON_SUBTREE_ORDINAL_INITIAL},
            section::LazyContent,
        },
        slug::Slug,
    };

    fn find_section(sections: &[(Slug, UnresolvedSection)], slug: Slug) -> &UnresolvedSection {
        sections
            .iter()
            .find_map(|(s, section)| (*s == slug).then_some(section))
            .expect("expected section")
    }

    #[test]
    fn test_parse_typst_sections_extracts_named_subtree() {
        let html = r#"
<p>root</p>
<kodama-subtree slug="child" title="Child" numbering="true"><p>child</p></kodama-subtree>
"#;
        let sections = parse_typst_sections_from_html(Slug::new("book/index"), html).unwrap();
        assert_eq!(sections.len(), 2);

        let root = find_section(&sections, Slug::new("book/index"));
        let root_contents = match &root.content {
            HTMLContent::Lazy(contents) => contents,
            _ => panic!("expected lazy root content"),
        };
        let embed = root_contents
            .iter()
            .find_map(|content| match content {
                LazyContent::Embed(embed) => Some(embed),
                _ => None,
            })
            .expect("expected subtree embed");
        assert_eq!(embed.url, "/book/child");
        assert_eq!(embed.title.as_deref(), Some("Child"));
        assert!(embed.option.numbering);

        let child = find_section(&sections, Slug::new("book/child"));
        assert_eq!(
            child.metadata.title().and_then(HTMLContent::as_str),
            Some("Child")
        );
        assert_eq!(child.metadata.ext(), Some("typst"));
        assert_eq!(child.metadata.source_slug(), Some("book/index"));
    }

    #[test]
    fn test_parse_typst_sections_subtree_body_metadata_overrides_attr_defaults() {
        let html = r#"
<kodama-subtree slug="child" title="Outer">
<kodama-meta key="title" value="Inner"></kodama-meta>
<p>child</p>
</kodama-subtree>
"#;
        let sections = parse_typst_sections_from_html(Slug::new("book/index"), html).unwrap();
        let root = find_section(&sections, Slug::new("book/index"));
        let root_contents = match &root.content {
            HTMLContent::Lazy(contents) => contents,
            _ => panic!("expected lazy root content"),
        };
        let embed = root_contents
            .iter()
            .find_map(|content| match content {
                LazyContent::Embed(embed) => Some(embed),
                _ => None,
            })
            .expect("expected subtree embed");
        assert_eq!(embed.title.as_deref(), Some("Outer"));

        let child = find_section(&sections, Slug::new("book/child"));
        assert_eq!(
            child.metadata.title().and_then(HTMLContent::as_str),
            Some("Inner")
        );
    }

    #[test]
    fn test_parse_typst_sections_extracts_anonymous_subtree() {
        let html = r#"
<p>root</p>
<kodama-subtree title="Anonymous"><p>child</p></kodama-subtree>
"#;
        let sections = parse_typst_sections_from_html(Slug::new("book/index"), html).unwrap();
        assert_eq!(sections.len(), 2);

        let root = find_section(&sections, Slug::new("book/index"));
        let root_contents = match &root.content {
            HTMLContent::Lazy(contents) => contents,
            _ => panic!("expected lazy root content"),
        };
        let embed = root_contents
            .iter()
            .find_map(|content| match content {
                LazyContent::Embed(embed) => Some(embed),
                _ => None,
            })
            .expect("expected subtree embed");
        let anonymous_slug =
            anonymous_slug_for(Slug::new("book/index"), ANON_SUBTREE_ORDINAL_INITIAL);
        assert_eq!(embed.url, format!("/{anonymous_slug}"));
        assert_eq!(embed.title.as_deref(), Some("Anonymous"));

        let anonymous = find_section(&sections, anonymous_slug);
        assert!(anonymous.metadata.internal_anon_subtree());
    }

    #[test]
    fn test_parse_typst_sections_nested_named_subtree_under_anonymous_wrapper_uses_visible_prefix()
    {
        let html = r#"
<kodama-subtree>
  <kodama-subtree slug="child"><p>nested</p></kodama-subtree>
</kodama-subtree>
"#;
        let sections = parse_typst_sections_from_html(Slug::new("book/index"), html).unwrap();
        assert!(sections
            .iter()
            .any(|(slug, _)| *slug == Slug::new("book/child")));

        let anonymous = sections
            .iter()
            .find_map(|(_, section)| section.metadata.internal_anon_subtree().then_some(section))
            .expect("expected anonymous wrapper section");
        let HTMLContent::Lazy(contents) = &anonymous.content else {
            panic!("expected lazy anonymous content");
        };
        let nested_embed_urls: Vec<_> = contents
            .iter()
            .filter_map(|content| match content {
                LazyContent::Embed(embed) => Some(embed.url.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(nested_embed_urls, vec!["/book/child".to_string()]);
    }
}
