// Copyright (c) 2025 Kodama Project. All rights reserved.
// Released under the GPL-3.0 license as described in the file LICENSE.
// Authors: Kokic (@kokic)

use std::collections::{HashMap, HashSet};

use eyre::{eyre, WrapErr};

use crate::{line_index::LineIndex, markdown::metadata, slug::Slug};

use super::source::{MappedSource, MarkdownLocation};

use crate::compiler::{
    anonymous_slug::{anonymous_slug_for, ANON_SUBTREE_ORDINAL_INITIAL},
    section::{LazyContent, SectionOption},
    subtree_slug::resolve_subtree_slug,
    HTMLContent, UnresolvedSection,
};

const SUBTREE_PLACEHOLDER_PREFIX: &str = "/__kodama_subtree_internal__/";

fn is_subtree_tag(tag: &str) -> bool {
    matches!(
        tag,
        "block"
            | "exegesis"
            | "definition"
            | "proposition"
            | "remark"
            | "conjecture"
            | "postulate"
            | "claim"
            | "observation"
            | "fact"
            | "hypothesis"
            | "axiom"
            | "lemma"
            | "theorem"
            | "corollary"
            | "example"
            | "proof"
    )
}

#[derive(Debug, Clone)]
pub(super) struct SubtreeSpec {
    pub(super) tag: String,
    pub(super) slug: Slug,
    pub(super) body: String,
    pub(super) body_start: usize,
    pub(super) placeholder_url: String,
    pub(super) option: SectionOption,
    pub(super) title: Option<String>,
    pub(super) taxon: Option<String>,
    pub(super) anonymous: bool,
    pub(super) source_slug: Slug,
    pub(super) source_pos: String,
}

#[derive(Debug)]
pub(super) struct ExtractedSubtrees {
    pub(super) root_source: MappedSource,
    pub(super) subtrees: Vec<SubtreeSpec>,
}

#[derive(Debug)]
struct OpenTag {
    name: String,
    attrs: String,
    end: usize, // index of `>`
    self_closing: bool,
}

#[derive(Debug)]
struct CloseTag {
    name: String,
    end: usize, // index of `>`
}

#[derive(Debug, Clone, Copy)]
struct CloseTagRange {
    start: usize, // index of `<`
    end: usize,   // index of `>`
}

pub(super) fn compose_subtree_source(body: MappedSource, shared: &MappedSource) -> MappedSource {
    if shared.trim().is_empty() {
        return body;
    }
    let body_end = body.trim_end().len();
    let shared_start = shared.len() - shared.trim_start().len();
    let shared_end = shared.trim_end().len();
    let mut composed = MappedSource::default();
    composed.push_slice(&body, 0..body_end);
    composed.push_generated("\n\n", body.original_offset(body_end));
    composed.push_slice(shared, shared_start..shared_end);
    composed.push_generated("\n", shared.original_offset(shared_end));
    composed
}

pub(super) fn extract_shared_reference_definitions(root_source: &MappedSource) -> MappedSource {
    let mut shared = MappedSource::default();
    let mut seen_labels = HashSet::new();
    let mut lines = root_source
        .split_inclusive('\n')
        .scan(0, |offset, raw| {
            let start = *offset;
            *offset += raw.len();
            // Keep the old LF normalization, but retain the original byte positions.
            let line = raw.lines().next().unwrap_or_default();
            Some((line, start..start + line.len()))
        })
        .peekable();
    let mut in_fence: Option<char> = None;

    while let Some((line, range)) = lines.next() {
        let trimmed = line.trim_start();
        if let Some(marker) = fenced_code_marker(trimmed) {
            if in_fence == Some(marker) {
                in_fence = None;
            } else if in_fence.is_none() {
                in_fence = Some(marker);
            }
            continue;
        }
        if in_fence.is_some() {
            continue;
        }

        let Some(label) = parse_reference_definition_label(line) else {
            continue;
        };

        let keep = seen_labels.insert(label);
        let mut append_line = |range: std::ops::Range<usize>| {
            if keep {
                let end = range.end;
                shared.push_slice(root_source, range);
                shared.push_generated("\n", root_source.original_offset(end));
            }
        };
        append_line(range);
        while lines
            .peek()
            .is_some_and(|(line, _)| is_reference_definition_continuation(line))
        {
            let (_, range) = lines.next().unwrap();
            append_line(range);
        }
    }

    shared
}

fn parse_reference_definition_label(line: &str) -> Option<String> {
    let leading_spaces = line.bytes().take_while(|&c| c == b' ').count();
    if leading_spaces > 3 {
        return None;
    }
    let trimmed = &line[leading_spaces..];
    if !trimmed.starts_with('[') {
        return None;
    }
    let close = trimmed.find("]:")?;
    let raw_label = trimmed.get(1..close)?.trim();
    if raw_label.is_empty() {
        return None;
    }
    Some(normalize_reference_label(raw_label))
}

fn normalize_reference_label(label: &str) -> String {
    label.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_reference_definition_continuation(line: &str) -> bool {
    !line.trim().is_empty() && (line.starts_with(' ') || line.starts_with('\t'))
}

fn fenced_code_marker(line: &str) -> Option<char> {
    let mut chars = line.chars();
    let marker = chars.next()?;
    if marker != '`' && marker != '~' {
        return None;
    }
    let count = 1 + chars.take_while(|ch| *ch == marker).count();
    (count >= 3).then_some(marker)
}

#[cfg(test)]
fn extract_subtrees_root(source: &str, source_slug: Slug) -> eyre::Result<ExtractedSubtrees> {
    let path = format!("{source_slug}.md");
    let location = MarkdownLocation::new(std::path::Path::new(&path), source);
    extract_subtrees_nested(source, 0, source_slug, source_slug, location)
}

pub(super) fn extract_subtrees_nested(
    source: &str,
    original_start: usize,
    current_slug: Slug,
    source_slug: Slug,
    location: MarkdownLocation<'_>,
) -> eyre::Result<ExtractedSubtrees> {
    let mut root_source = MappedSource::default();
    let mut subtrees = Vec::new();
    let mut cursor = 0;
    let mut copied_until = 0;
    let index = LineIndex::new(source);

    while let Some(rel) = source[cursor..].find('<') {
        let lt = cursor + rel;
        cursor = lt + 1;
        let Some(open_tag) = parse_open_tag(source, lt) else {
            continue;
        };
        if !is_subtree_tag(&open_tag.name) || open_tag.self_closing {
            continue;
        }

        let tag_offset = original_start + lt;
        let attrs =
            parse_attrs(&open_tag.attrs).map_err(|err| location.diagnostic(tag_offset, err))?;

        let Some(close_range) = find_matching_close_tag(source, open_tag.end + 1, &open_tag.name)
        else {
            return Err(location.diagnostic(
                tag_offset,
                format_args!("unclosed subtree tag `<{}>`", open_tag.name),
            ));
        };

        let option = parse_subtree_option(&attrs);
        let (slug, anonymous) = if let Some(raw_slug) = attrs.get("slug") {
            if raw_slug.trim().is_empty() {
                return Err(location.diagnostic(
                    tag_offset,
                    format_args!(
                        "invalid subtree tag `<{}>`: `slug` cannot be empty",
                        open_tag.name
                    ),
                ));
            }
            (
                resolve_subtree_slug(current_slug, raw_slug).wrap_err_with(|| {
                    location.diagnostic(
                        tag_offset,
                        format_args!(
                            "invalid subtree tag `<{} slug=\"{}\">`",
                            open_tag.name, raw_slug
                        ),
                    )
                })?,
                false,
            )
        } else {
            (
                anonymous_slug_for(source_slug, ANON_SUBTREE_ORDINAL_INITIAL + subtrees.len()),
                true,
            )
        };
        let (line, col) = index.line_col_at(source, lt);
        let placeholder_url = format!("{SUBTREE_PLACEHOLDER_PREFIX}{}", subtrees.len());

        root_source.push_original(&source[copied_until..lt], original_start + copied_until);
        root_source.push_generated(
            &format!("\n[]({placeholder_url}#:embed)\n"),
            original_start + lt,
        );

        let body_offset = open_tag.end + 1;
        let body = source[body_offset..close_range.start].to_string();
        let title = attrs.get("title").cloned();
        let taxon = attrs.get("taxon").cloned();

        subtrees.push(SubtreeSpec {
            tag: open_tag.name,
            slug,
            body,
            body_start: original_start + body_offset,
            placeholder_url,
            option,
            title,
            taxon,
            anonymous,
            source_slug,
            source_pos: format!("{line}:{col}"),
        });

        cursor = close_range.end + 1;
        copied_until = cursor;
    }

    root_source.push_original(&source[copied_until..], original_start + copied_until);
    Ok(ExtractedSubtrees {
        root_source,
        subtrees,
    })
}

fn find_matching_close_tag(
    source: &str,
    mut cursor: usize,
    tag_name: &str,
) -> Option<CloseTagRange> {
    let mut depth = 1usize;

    while let Some(rel) = source[cursor..].find('<') {
        let start = cursor + rel;

        if let Some(open) = parse_open_tag(source, start) {
            if open.name.eq_ignore_ascii_case(tag_name) && !open.self_closing {
                depth += 1;
            }
            cursor = open.end + 1;
            continue;
        }

        if let Some(close) = parse_close_tag(source, start) {
            if close.name.eq_ignore_ascii_case(tag_name) {
                depth -= 1;
                if depth == 0 {
                    return Some(CloseTagRange {
                        start,
                        end: close.end,
                    });
                }
            }
            cursor = close.end + 1;
            continue;
        }

        cursor = start + 1;
    }

    None
}

fn parse_open_tag(source: &str, start: usize) -> Option<OpenTag> {
    let bytes = source.as_bytes();
    if bytes.get(start).copied()? != b'<' {
        return None;
    }
    if bytes.get(start + 1).copied() == Some(b'/') {
        return None;
    }

    let end = find_tag_end(source, start + 1)?;
    let mut inner = source[start + 1..end].trim();
    if inner.is_empty() {
        return None;
    }

    let mut self_closing = false;
    if let Some(trimmed) = inner.strip_suffix('/') {
        self_closing = true;
        inner = trimmed.trim_end();
    }

    let (name, attrs) = split_tag_name_and_attrs(inner)?;
    Some(OpenTag {
        name: name.to_ascii_lowercase(),
        attrs: attrs.to_string(),
        end,
        self_closing,
    })
}

fn parse_close_tag(source: &str, start: usize) -> Option<CloseTag> {
    let bytes = source.as_bytes();
    if bytes.get(start).copied()? != b'<' {
        return None;
    }
    if bytes.get(start + 1).copied()? != b'/' {
        return None;
    }

    let end = find_tag_end(source, start + 2)?;
    let inner = source[start + 2..end].trim();
    if !is_valid_tag_name(inner) {
        return None;
    }

    Some(CloseTag {
        name: inner.to_ascii_lowercase(),
        end,
    })
}

fn split_tag_name_and_attrs(inner: &str) -> Option<(&str, &str)> {
    let mut split_at = inner.len();
    for (idx, ch) in inner.char_indices() {
        if ch.is_whitespace() {
            split_at = idx;
            break;
        }
    }
    let name = &inner[..split_at];
    if !is_valid_tag_name(name) {
        return None;
    }
    let attrs = if split_at < inner.len() {
        inner[split_at..].trim()
    } else {
        ""
    };
    Some((name, attrs))
}

fn is_valid_tag_name(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_alphabetic() {
        return false;
    }
    chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '-')
}

fn find_tag_end(source: &str, mut idx: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    let mut quote: Option<u8> = None;

    while idx < bytes.len() {
        let b = bytes[idx];
        if let Some(q) = quote {
            if b == q {
                quote = None;
            } else if b == b'\\' {
                idx += 1;
            }
        } else if b == b'"' || b == b'\'' {
            quote = Some(b);
        } else if b == b'>' {
            return Some(idx);
        }
        idx += 1;
    }

    None
}

fn parse_attrs(attrs: &str) -> eyre::Result<HashMap<String, String>> {
    let bytes = attrs.as_bytes();
    let mut i = 0usize;
    let mut parsed = HashMap::new();

    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }

        let key_start = i;
        while i < bytes.len()
            && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'-' || bytes[i] == b'_')
        {
            i += 1;
        }
        if key_start == i {
            return Err(eyre!("malformed subtree tag attribute: `{}`", attrs));
        }
        let key = attrs[key_start..i].to_ascii_lowercase();

        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }

        let mut value = String::new();
        if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i >= bytes.len() {
                return Err(eyre!(
                    "malformed subtree tag attribute `{}` in `{}`: missing value",
                    key,
                    attrs
                ));
            }

            if bytes[i] == b'"' || bytes[i] == b'\'' {
                let quote = bytes[i];
                i += 1;
                while i < bytes.len() && bytes[i] != quote {
                    if bytes[i] == b'\\'
                        && i + 1 < bytes.len()
                        && (bytes[i + 1] == quote || bytes[i + 1] == b'\\')
                    {
                        value.push(bytes[i + 1] as char);
                        i += 2;
                    } else {
                        let ch = attrs[i..]
                            .chars()
                            .next()
                            .expect("attribute scanning stays on char boundaries");
                        value.push(ch);
                        i += ch.len_utf8();
                    }
                }
                if i >= bytes.len() {
                    return Err(eyre!("malformed subtree tag attribute: unclosed quote"));
                }
                i += 1;
            } else {
                let start = i;
                while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                value = attrs[start..i].to_string();
            }
        }

        let value = htmlize::unescape_attribute(&value).into_owned();
        parsed.insert(key, value);
    }

    Ok(parsed)
}

fn parse_subtree_option(attrs: &HashMap<String, String>) -> SectionOption {
    let defaults = SectionOption::default();
    SectionOption::new(
        parse_bool_attr(
            attrs.get("numbering").map(String::as_str),
            defaults.numbering,
        ),
        parse_bool_attr(attrs.get("open").map(String::as_str), defaults.details_open),
        parse_bool_attr(attrs.get("catalog").map(String::as_str), defaults.catalog),
    )
}

fn parse_bool_attr(value: Option<&str>, default: bool) -> bool {
    match value {
        None | Some("auto") => default,
        Some("false") | Some("0") | Some("none") => false,
        _ => true,
    }
}

pub(super) fn patch_root_subtree_embeds(
    root: &mut UnresolvedSection,
    subtrees: &[SubtreeSpec],
) -> eyre::Result<()> {
    if subtrees.is_empty() {
        return Ok(());
    }

    let mut matched = HashSet::new();
    let mut by_placeholder = HashMap::new();
    for subtree in subtrees {
        by_placeholder.insert(subtree.placeholder_url.as_str(), subtree);
    }

    let HTMLContent::Lazy(contents) = &mut root.content else {
        return Err(eyre!(
            "internal subtree parser error: expected lazy root content with embed placeholders"
        ));
    };

    for content in contents {
        let LazyContent::Embed(embed) = content else {
            continue;
        };
        let Some(spec) = by_placeholder.get(embed.url.as_str()) else {
            continue;
        };
        embed.url = format!("/{}", spec.slug);
        embed.option = spec.option;
        if let Some(title) = &spec.title {
            embed.title = Some(title.clone());
        }
        matched.insert(spec.placeholder_url.as_str());
    }

    if matched.len() != subtrees.len() {
        return Err(eyre!(
            "internal subtree parser error: placeholder count mismatch (matched {}, expected {})",
            matched.len(),
            subtrees.len()
        ));
    }

    Ok(())
}

pub(super) fn apply_subtree_defaults(section: &mut UnresolvedSection, spec: &SubtreeSpec) {
    section.metadata.builtin.slug = Some(spec.slug);
    section.metadata.builtin.ext = Some("md".to_string());
    section.metadata.builtin.source_slug = Some(spec.source_slug.to_string());
    section.metadata.builtin.source_pos = Some(spec.source_pos.clone());
    if spec.anonymous {
        section.metadata.builtin.internal_anon_subtree = true;
    }

    if section.metadata.title().is_none() {
        if let Some(title) = &spec.title {
            section.metadata.title = Some(HTMLContent::Plain(title.clone()));
        }
    }

    if section.metadata.taxon().is_none() {
        let default_taxon = if spec.tag == "block" {
            None
        } else {
            Some(spec.tag.as_str())
        };
        let taxon = spec
            .taxon
            .as_deref()
            .or(default_taxon)
            .map(metadata::display_taxon);
        if let Some(taxon) = taxon {
            section.metadata.taxon = Some(HTMLContent::Plain(taxon));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::super::{parse_markdown_sections_from_source, parse_markdown_source};
    use super::*;
    use crate::compiler::anonymous_slug::{ANON_SUBTREE_ORDINAL_INITIAL, ANON_SUBTREE_SLUG_PREFIX};
    use crate::{
        compiler::{HTMLContent, ParseDiagnostics},
        slug::Slug,
    };

    fn compose_test_subtree_source(spec: &SubtreeSpec, shared: &MappedSource) -> MappedSource {
        let mut body = MappedSource::default();
        body.push_original(&spec.body, spec.body_start);
        compose_subtree_source(body, shared)
    }

    #[test]
    fn test_extract_shared_reference_definitions_skips_fenced_code() {
        let source = r#"
[outside]: https://outside.example
```md
[inside-fence]: https://inside.example
```
[outside]: https://outside-duplicate.example
"#;

        let extracted = extract_subtrees_root(source, Slug::new("index")).unwrap();
        let shared = extract_shared_reference_definitions(&extracted.root_source);

        assert!(shared.contains("[outside]: https://outside.example"));
        assert!(!shared.contains("inside-fence"));
        assert!(!shared.contains("outside-duplicate"));
    }

    #[test]
    fn test_subtree_can_use_shared_reference_definitions_from_root() {
        let source = r#"
<remark slug="child">

[Subtree][shared-ref]

</remark>

[shared-ref]: https://example.com/shared
"#;

        let extracted = extract_subtrees_root(source, Slug::new("book/index")).unwrap();
        let shared = extract_shared_reference_definitions(&extracted.root_source);
        let subtree_source = compose_test_subtree_source(&extracted.subtrees[0], &shared);

        let child = parse_markdown_source(
            &subtree_source,
            extracted.subtrees[0].slug,
            extracted.subtrees[0].source_slug,
            &ParseDiagnostics::default(),
        )
        .unwrap();
        let html = child.content.as_str().unwrap_or_default();
        assert!(html.contains(r#"href="https://example.com/shared""#));
    }

    #[test]
    fn test_subtree_reference_definition_overrides_shared_root_definition() {
        let source = r#"
<remark slug="child">

[Subtree][same]

[same]: https://example.com/inner

</remark>

[same]: https://example.com/outer
"#;

        let extracted = extract_subtrees_root(source, Slug::new("book/index")).unwrap();
        let shared = extract_shared_reference_definitions(&extracted.root_source);
        let subtree_source = compose_test_subtree_source(&extracted.subtrees[0], &shared);

        let child = parse_markdown_source(
            &subtree_source,
            extracted.subtrees[0].slug,
            extracted.subtrees[0].source_slug,
            &ParseDiagnostics::default(),
        )
        .unwrap();
        let html = child.content.as_str().unwrap_or_default();
        assert!(html.contains(r#"href="https://example.com/inner""#));
        assert!(!html.contains(r#"href="https://example.com/outer""#));
    }

    #[test]
    fn test_subtree_shared_reference_labels_are_case_sensitive() {
        let source = r#"
<remark slug="child">

[Upper][Note] [Lower][note] [Unicode][Straße] [Caps][STRASSE]

</remark>

[Note]: https://example.com/upper
[note]: https://example.com/lower
[Straße]: https://example.com/street
[STRASSE]: https://example.com/caps
[Note]: https://example.com/duplicate
"#;

        let extracted = extract_subtrees_root(source, Slug::new("book/index")).unwrap();
        let shared = extract_shared_reference_definitions(&extracted.root_source);
        let subtree_source = compose_test_subtree_source(&extracted.subtrees[0], &shared);
        let child = parse_markdown_source(
            &subtree_source,
            extracted.subtrees[0].slug,
            extracted.subtrees[0].source_slug,
            &ParseDiagnostics::default(),
        )
        .unwrap();
        let html = child.content.as_str().unwrap_or_default();

        for path in ["upper", "lower", "street", "caps"] {
            assert!(html.contains(&format!("href=\"https://example.com/{path}\"")));
        }
        assert!(!shared.contains("duplicate"));
    }

    #[test]
    fn test_extract_subtrees_rewrites_root_to_embed_placeholders() {
        let source = "before\n<remark slug=\"child\" title=\"Child\">\nhello\n</remark>\nafter";
        let extracted = extract_subtrees_root(source, Slug::new("doc/index")).unwrap();

        assert!(extracted
            .root_source
            .contains("[](/__kodama_subtree_internal__/0#:embed)"));
        assert_eq!(extracted.subtrees.len(), 1);
        assert_eq!(extracted.subtrees[0].slug, Slug::new("doc/child"));
        assert_eq!(extracted.subtrees[0].title.as_deref(), Some("Child"));
        assert_eq!(extracted.subtrees[0].tag, "remark");
        assert_eq!(extracted.subtrees[0].source_slug, Slug::new("doc/index"));
        assert_eq!(extracted.subtrees[0].source_pos, "2:1");
    }

    #[test]
    fn test_extract_subtrees_preserves_backslashes_in_title() {
        let source = r#"<block taxon="Step 1" title="$\sqrt{\Delta} \in F$">body</block>"#;
        let extracted = extract_subtrees_root(source, Slug::new("doc/index")).unwrap();

        assert_eq!(
            extracted.subtrees[0].title.as_deref(),
            Some(r"$\sqrt{\Delta} \in F$")
        );
        assert_eq!(extracted.subtrees[0].taxon.as_deref(), Some("Step 1"));
    }

    #[test]
    fn test_extract_subtrees_unescapes_quotes_in_title() {
        let source = r#"<remark slug="child" title="He said \"hi\"" >body</remark>"#;
        let extracted = extract_subtrees_root(source, Slug::new("doc/index")).unwrap();

        assert_eq!(
            extracted.subtrees[0].title.as_deref(),
            Some(r#"He said "hi""#)
        );
    }

    #[test]
    fn test_extract_subtrees_keeps_multibyte_chars_in_title() {
        let source = r#"<remark slug="child" title="$\sqrt{\Delta} \in F$ 中文">body</remark>"#;
        let extracted = extract_subtrees_root(source, Slug::new("doc/index")).unwrap();

        assert_eq!(
            extracted.subtrees[0].title.as_deref(),
            Some(r"$\sqrt{\Delta} \in F$ 中文")
        );
    }

    #[test]
    fn test_extract_subtrees_extracts_anonymous_tags_without_slug_attribute() {
        let source = "<remark>plain</remark>";
        let extracted = extract_subtrees_root(source, Slug::new("index")).unwrap();
        assert_eq!(extracted.subtrees.len(), 1);
        assert!(extracted
            .root_source
            .contains("[](/__kodama_subtree_internal__/0#:embed)"));
        assert!(extracted.subtrees[0].anonymous);
        assert!(extracted.subtrees[0]
            .slug
            .as_str()
            .contains(ANON_SUBTREE_SLUG_PREFIX));
    }
    #[test]
    fn test_extract_subtrees_nested_anonymous_slug_uses_source_prefix() {
        let source = "<remark>plain</remark>";
        let extracted = extract_subtrees_nested(
            source,
            0,
            Slug::new("daily/surf"),
            Slug::new("daily-surf/windows-skill"),
            MarkdownLocation::new(std::path::Path::new("source.md"), source),
        )
        .unwrap();

        assert_eq!(extracted.subtrees.len(), 1);
        assert_eq!(
            extracted.subtrees[0].slug,
            anonymous_slug_for(
                Slug::new("daily-surf/windows-skill"),
                ANON_SUBTREE_ORDINAL_INITIAL,
            )
        );
    }
    #[test]
    fn test_extract_subtrees_treats_anonymous_wrapper_as_single_extracted_subtree() {
        let source = r#"
<remark>

<proof slug="child">inner</proof>

</remark>"#;
        let extracted = extract_subtrees_root(source, Slug::new("index")).unwrap();
        assert_eq!(extracted.subtrees.len(), 1);
        assert!(extracted.subtrees[0].anonymous);
        assert!(extracted
            .subtrees
            .first()
            .map(|spec| spec.body.contains("<proof slug=\"child\">inner</proof>"))
            .unwrap_or(false));
    }

    #[test]
    fn test_parse_markdown_sections_anonymous_subtree_has_internal_section_structure() {
        let source = r#"
<remark>
anonymous body
</remark>
"#;
        let extracted = extract_subtrees_root(source, Slug::new("index")).unwrap();
        let mut root = parse_markdown_source(
            &extracted.root_source,
            Slug::new("index"),
            Slug::new("index"),
            &ParseDiagnostics::default(),
        )
        .unwrap();
        patch_root_subtree_embeds(&mut root, &extracted.subtrees).unwrap();
        let mut anonymous = parse_markdown_source(
            &extracted.subtrees[0].body,
            extracted.subtrees[0].slug,
            extracted.subtrees[0].source_slug,
            &ParseDiagnostics::default(),
        )
        .unwrap();
        apply_subtree_defaults(&mut anonymous, &extracted.subtrees[0]);

        assert_eq!(extracted.subtrees.len(), 1);
        assert!(extracted.subtrees[0].anonymous);
        let HTMLContent::Lazy(contents) = &root.content else {
            panic!("expected lazy root content");
        };
        let embed_urls: Vec<_> = contents
            .iter()
            .filter_map(|content| match content {
                LazyContent::Embed(embed) => Some(embed.url.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(embed_urls.len(), 1);
        assert!(embed_urls[0].contains(ANON_SUBTREE_SLUG_PREFIX));
        assert!(anonymous.metadata.internal_anon_subtree());
    }

    #[test]
    fn test_parse_markdown_sections_yields_root_and_child_sections() {
        let source = r#"
---
title: Root
---
<remark slug="child">
---
title: Child
---
child body
</remark>
"#;
        let extracted = extract_subtrees_root(source, Slug::new("book/index")).unwrap();
        let mut root = parse_markdown_source(
            &extracted.root_source,
            Slug::new("book/index"),
            Slug::new("book/index"),
            &ParseDiagnostics::default(),
        )
        .unwrap();
        patch_root_subtree_embeds(&mut root, &extracted.subtrees).unwrap();

        let HTMLContent::Lazy(contents) = &root.content else {
            panic!("expected lazy root content");
        };
        let embeds: Vec<_> = contents
            .iter()
            .filter_map(|content| match content {
                LazyContent::Embed(embed) => Some(embed.url.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(embeds, vec!["/book/child".to_string()]);

        let mut child = parse_markdown_source(
            &extracted.subtrees[0].body,
            extracted.subtrees[0].slug,
            extracted.subtrees[0].source_slug,
            &ParseDiagnostics::default(),
        )
        .unwrap();
        apply_subtree_defaults(&mut child, &extracted.subtrees[0]);
        assert_eq!(child.metadata.slug(), Some(Slug::new("book/child")));
        assert_eq!(
            child.metadata.title().and_then(HTMLContent::as_str),
            Some("Child")
        );
        assert_eq!(child.metadata.source_slug(), Some("book/index"));
        assert_eq!(child.metadata.source_pos(), Some("5:1"));
    }

    #[test]
    fn test_extract_subtrees_rejects_relative_prefix_slug() {
        let source = r#"<remark slug="./child">x</remark>"#;
        let err = extract_subtrees_root(source, Slug::new("doc/index")).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("invalid subtree tag"));
        assert!(msg.contains(r#"slug="./child""#));
    }

    #[test]
    fn test_extract_subtrees_rejects_absolute_or_nested_slug() {
        let absolute = r#"<remark slug="/child">x</remark>"#;
        let nested = r#"<remark slug="a/b">x</remark>"#;

        let absolute_err = extract_subtrees_root(absolute, Slug::new("doc/index")).unwrap_err();
        let nested_err = extract_subtrees_root(nested, Slug::new("doc/index")).unwrap_err();
        assert!(absolute_err.to_string().contains(r#"slug="/child""#));
        assert!(nested_err.to_string().contains(r#"slug="a/b""#));
    }

    #[test]
    fn test_parse_markdown_sections_supports_nested_named_subtrees() {
        let source = r#"
<remark slug="parent" title="Parent">
outer
<lemma slug="child" title="Child">inner</lemma>
</remark>
"#;

        let sections = parse_markdown_sections_from_source(
            source,
            Slug::new("index"),
            &ParseDiagnostics::default(),
        )
        .unwrap();
        assert!(sections.iter().any(|(slug, _)| *slug == Slug::new("index")));
        assert!(sections
            .iter()
            .any(|(slug, _)| *slug == Slug::new("parent")));
        assert!(sections.iter().any(|(slug, _)| *slug == Slug::new("child")));

        let parent = sections
            .iter()
            .find_map(|(slug, section)| (*slug == Slug::new("parent")).then_some(section))
            .expect("parent section should exist");
        let HTMLContent::Lazy(contents) = &parent.content else {
            panic!("expected lazy parent content with subtree embed");
        };
        let embeds: Vec<_> = contents
            .iter()
            .filter_map(|content| match content {
                LazyContent::Embed(embed) => Some(embed.url.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(embeds, vec!["/child".to_string()]);
    }

    #[test]
    fn test_parse_markdown_sections_nested_named_subtree_under_anonymous_wrapper_uses_visible_prefix(
    ) {
        let source = r#"
<remark>
<lemma slug="child" title="Child">inner</lemma>
</remark>
"#;

        let sections = parse_markdown_sections_from_source(
            source,
            Slug::new("book/index"),
            &ParseDiagnostics::default(),
        )
        .unwrap();
        assert!(sections
            .iter()
            .any(|(slug, _)| *slug == Slug::new("book/child")));

        let anonymous = sections
            .iter()
            .find_map(|(_, section)| section.metadata.internal_anon_subtree().then_some(section))
            .expect("anonymous wrapper section should exist");
        let HTMLContent::Lazy(contents) = &anonymous.content else {
            panic!("expected lazy anonymous content with nested subtree embed");
        };
        let embeds: Vec<_> = contents
            .iter()
            .filter_map(|content| match content {
                LazyContent::Embed(embed) => Some(embed.url.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(embeds, vec!["/book/child".to_string()]);
    }

    #[test]
    fn test_parse_markdown_sections_nested_anonymous_subtrees_have_unique_internal_slugs() {
        let source = r#"
<remark>
<proof>a</proof>
</remark>
<lemma>
<proof>b</proof>
</lemma>
"#;

        let sections = parse_markdown_sections_from_source(
            source,
            Slug::new("GALA"),
            &ParseDiagnostics::default(),
        )
        .unwrap();
        let anonymous_slugs: Vec<Slug> = sections
            .iter()
            .filter_map(|(slug, section)| section.metadata.internal_anon_subtree().then_some(*slug))
            .collect();

        assert_eq!(anonymous_slugs.len(), 4);
        let unique: HashSet<Slug> = anonymous_slugs.iter().copied().collect();
        assert_eq!(unique.len(), 4);
    }
}
