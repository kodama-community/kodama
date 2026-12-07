// Copyright (c) 2025 Kodama Project. All rights reserved.
// Released under the GPL-3.0 license as described in the file LICENSE.
// Authors: Kokic (@kokic), Spore (@s-cerevisiae)

use eyre::eyre;
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, mem};

use crate::{
    entry::{EntryMetaData, HTMLMetaData},
    slug::Slug,
};

/// Strip HTML tags from `s`, mirroring the tag shape
/// `<[A-Za-z]+ .../>|</[A-Za-z]+>` (tags starting with a letter, with optional
/// attributes and a quoted attribute value may contain `>`). Non-tag text and
/// angle brackets in text (e.g. `<1>`, `<!-- -->`) are preserved. A single
/// pass, no allocations beyond the returned string.
fn strip_tags(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(bytes.len());
    let mut i = 0;
    let mut in_tag = false;
    let mut in_quote = false;
    while i < bytes.len() {
        let byte = bytes[i];
        if in_tag {
            match byte {
                b'"' => in_quote = !in_quote,
                b'\\' if in_quote => {
                    i += 1; // skip the escaped byte; continuation bytes never match `"`, `>`, `\`
                }
                b'>' if !in_quote => in_tag = false,
                _ => {}
            }
            i += 1;
            continue;
        }

        let is_open = bytes.get(i + 1).is_some_and(u8::is_ascii_alphabetic);
        let is_close = bytes.get(i + 1) == Some(&b'/')
            && bytes.get(i + 2).is_some_and(u8::is_ascii_alphabetic);
        if byte == b'<' && (is_open || is_close) {
            in_tag = true;
            in_quote = false;
            i += 1;
            continue;
        }

        let ch = s[i..]
            .chars()
            .next()
            .expect("byte is within a char boundary");
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct SectionOption {
    pub numbering: bool, // default: false

    /// Display children catalog
    pub details_open: bool, // default: true

    /// Display in catalog
    pub catalog: bool, // default: true
}

impl Default for SectionOption {
    fn default() -> Self {
        SectionOption::new(false, true, true)
    }
}

impl SectionOption {
    pub fn new(numbering: bool, details_open: bool, catalog: bool) -> SectionOption {
        SectionOption {
            numbering,
            details_open,
            catalog,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbedContent {
    pub url: String,
    pub title: Option<String>,
    pub option: SectionOption,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalLink {
    pub url: String,
    pub text: Option<String>,
}

/// How a markdown-embedded Typst figure should be rendered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TypstFigureKind {
    /// Inline `<span>` figure.
    Span,
    /// Block `<figure>` figure.
    Block,
    /// Block `<details>` figure with the Typst source code.
    Code,
}

/// A Typst figure embedded from Markdown. The SVG path is kept relative to the
/// output root so the content stays independent of the build environment; the
/// `base_url` prefix is applied when the section is compiled into a page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TypstFigure {
    /// Relative path of the compiled SVG, e.g. `guide/fig.svg`.
    pub svg_url: String,
    pub caption: String,
    pub kind: TypstFigureKind,
    /// Typst source code shown for [`TypstFigureKind::Code`]; empty otherwise.
    pub code: String,
}

/// Plain HTMLs & lazy embedding HTMLs, This means that
/// the embedded structure within are not expanded.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum LazyContent {
    Plain(String),
    Embed(EmbedContent),
    Local(LocalLink),
    TypstFigure(TypstFigure),
}

pub type LazyContents = Vec<LazyContent>;

/// The purpose of this structure is to handle cases like [`LocalLink`],
/// where full information cannot be directly obtained during the parsing stage.
///
/// Additionally, it is designed with the consideration that
/// when all contents in `Vec<LazyContent>` are [`LazyContent::Plain`],
/// this structure will naturally be lifted to [`HTMLContent::Plain`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum HTMLContent {
    Plain(String),
    Lazy(LazyContents),
}

impl HTMLContent {
    pub fn as_str(&self) -> Option<&str> {
        if let HTMLContent::Plain(s) = self {
            Some(s)
        } else {
            None
        }
    }

    pub fn remove_all_tags(&self) -> String {
        match self {
            HTMLContent::Plain(s) => strip_tags(s),
            HTMLContent::Lazy(contents) => {
                let mut str = String::new();
                for content in contents {
                    let s = match content {
                        LazyContent::Plain(s) => strip_tags(s),
                        LazyContent::Embed(embed) => embed
                            .title
                            .as_ref()
                            .map(|s| strip_tags(s))
                            .unwrap_or_default(),

                        LazyContent::Local(local) => local
                            .text
                            .as_ref()
                            .map(|s| strip_tags(s))
                            .unwrap_or_default(),
                        LazyContent::TypstFigure(figure) => strip_tags(&figure.caption),
                    };
                    str.push_str(&s);
                }
                str
            }
        }
    }
}

pub struct HTMLContentBuilder {
    contents: LazyContents,
    content: String,
}

impl HTMLContentBuilder {
    pub fn new() -> HTMLContentBuilder {
        HTMLContentBuilder {
            contents: vec![],
            content: String::new(),
        }
    }
    pub fn push_str(&mut self, s: &str) {
        if !s.is_empty() {
            self.content.push_str(s);
        }
    }
    fn push_content(&mut self) {
        if !self.content.is_empty() {
            self.contents
                .push(LazyContent::Plain(mem::take(&mut self.content)));
        }
    }
    pub fn push(&mut self, c: LazyContent) {
        match c {
            LazyContent::Plain(s) => {
                self.push_str(&s);
            }
            _ => {
                self.push_content();
                self.contents.push(c);
            }
        }
    }
    pub fn build(mut self) -> HTMLContent {
        if self.contents.is_empty() {
            return HTMLContent::Plain(mem::take(&mut self.content));
        }
        self.push_content();
        HTMLContent::Lazy(self.contents)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnresolvedSection {
    pub metadata: HTMLMetaData,
    pub content: HTMLContent,
}

impl UnresolvedSection {
    pub fn slug(&self) -> eyre::Result<Slug> {
        self.metadata
            .slug()
            .ok_or_else(|| eyre!("missing required metadata `slug` in section"))
    }

    pub fn ext(&self) -> eyre::Result<&str> {
        self.metadata.ext().ok_or_else(|| {
            eyre!(
                "missing required metadata `ext` in section. Please update kodama to v0.3.3+ and delete the expired `.cache` folder"
            )
        })
    }
}

pub type SectionContents = Vec<SectionContent>;

#[derive(Debug, Clone)]
pub enum SectionContent {
    Plain(String),
    Embed(Section),
}

#[derive(Debug, Clone)]
pub struct Section {
    pub metadata: EntryMetaData,
    pub children: SectionContents,
    pub option: SectionOption,
    pub references: HashSet<Slug>,
    pub(super) embed_depth: usize,
}

impl Section {
    pub fn new(
        metadata: EntryMetaData,
        children: SectionContents,
        references: HashSet<Slug>,
    ) -> Section {
        let embed_depth = children
            .iter()
            .filter_map(|child| match child {
                SectionContent::Plain(_) => None,
                SectionContent::Embed(section) => Some(section.embed_depth + 1),
            })
            .max()
            .unwrap_or(0);
        Section {
            metadata,
            children,
            option: SectionOption::new(false, true, true),
            references,
            embed_depth,
        }
    }

    pub fn slug(&self) -> eyre::Result<Slug> {
        self.metadata
            .slug()
            .ok_or_else(|| eyre!("missing required metadata `slug` in compiled section"))
    }

    pub fn spanned(&self) -> String {
        let mut html = String::new();
        for content in &self.children {
            match content {
                SectionContent::Plain(text) => html.push_str(text),
                SectionContent::Embed(_) => unreachable!(),
            }
        }
        html
    }
}

#[cfg(test)]
mod tests {
    use super::strip_tags;

    #[test]
    fn test_strip_tags_removes_common_tags() {
        assert_eq!(strip_tags("<p>hello <b>world</b></p>"), "hello world");
        assert_eq!(strip_tags("<a href=\"/x\">link</a>"), "link");
        assert_eq!(strip_tags("<img src=\"a.png\" />"), "");
        assert_eq!(strip_tags("</span>"), "");
    }

    #[test]
    fn test_strip_tags_keeps_non_tag_angle_brackets() {
        assert_eq!(strip_tags("a < b > c"), "a < b > c");
        assert_eq!(strip_tags("<!-- comment -->"), "<!-- comment -->");
        assert_eq!(strip_tags("<1> not a tag"), "<1> not a tag");
    }

    #[test]
    fn test_strip_tags_handles_quoted_angle_brackets_and_escapes() {
        assert_eq!(
            strip_tags(r#"<div data="a>b" class="x">text</div>"#),
            "text"
        );
        assert_eq!(strip_tags(r#"<div title="say \"hi\">">x</div>"#), "x");
    }

    #[test]
    fn test_strip_tags_preserves_unicode_and_empty() {
        assert_eq!(strip_tags("<p>中文 café</p>"), "中文 café");
        assert_eq!(strip_tags(""), "");
        assert_eq!(strip_tags("plain text"), "plain text");
    }
}
