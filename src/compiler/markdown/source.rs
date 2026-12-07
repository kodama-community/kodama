// Copyright (c) 2025 Kodama Project. All rights reserved.
// Released under the GPL-3.0 license as described in the file LICENSE.

use std::{
    fmt::Display,
    ops::{Deref, Range},
    path::Path,
};

use pulldown_cmark::ParseError;

use crate::line_index::LineIndex;

/// Markdown assembled from original text and generated placeholders/separators.
#[derive(Debug, Default)]
pub(super) struct MappedSource {
    text: String,
    segments: Vec<Segment>,
}

#[derive(Debug)]
struct Segment {
    start: usize,
    original_start: usize,
    generated: bool,
}

impl MappedSource {
    pub(super) fn push_original(&mut self, text: &str, original_start: usize) {
        self.push(text, original_start, false);
    }

    pub(super) fn push_generated(&mut self, text: &str, original_anchor: usize) {
        self.push(text, original_anchor, true);
    }

    fn push(&mut self, text: &str, original_start: usize, generated: bool) {
        if !text.is_empty() {
            self.segments.push(Segment {
                start: self.text.len(),
                original_start,
                generated,
            });
            self.text.push_str(text);
        }
    }

    /// Append a slice from another assembled buffer, preserving its mapping.
    pub(super) fn push_slice(&mut self, source: &Self, range: Range<usize>) {
        if range.is_empty() {
            return;
        }
        let first = source.segment_at(range.start).unwrap();
        let mut segments = source.segments[first..].iter().peekable();
        while let Some(segment) = segments.next() {
            let start = segment.start.max(range.start);
            if start >= range.end {
                break;
            }
            let end = segments
                .peek()
                .map_or(range.end, |s| s.start.min(range.end));
            self.push(
                &source.text[start..end],
                segment.original_offset(start),
                segment.generated,
            );
        }
    }

    fn segment_at(&self, offset: usize) -> Option<usize> {
        self.segments
            .partition_point(|segment| segment.start <= offset)
            .checked_sub(1)
    }

    pub(super) fn original_offset(&self, offset: usize) -> usize {
        self.segment_at(offset)
            .map_or(offset, |index| self.segments[index].original_offset(offset))
    }
}

impl Deref for MappedSource {
    type Target = str;

    fn deref(&self) -> &str {
        &self.text
    }
}

impl Segment {
    fn original_offset(&self, offset: usize) -> usize {
        if self.generated {
            self.original_start
        } else {
            self.original_start + offset - self.start
        }
    }
}

/// The original file and the mapping for the buffer currently being parsed.
#[derive(Clone, Copy)]
pub(crate) struct MarkdownLocation<'a> {
    path: &'a Path,
    original: &'a str,
    map: Option<&'a MappedSource>,
}

impl<'a> MarkdownLocation<'a> {
    pub(crate) fn new(path: &'a Path, original: &'a str) -> Self {
        Self {
            path,
            original,
            map: None,
        }
    }

    pub(super) fn with_map<'b>(self, map: &'b MappedSource) -> MarkdownLocation<'b>
    where
        'a: 'b,
    {
        MarkdownLocation {
            path: self.path,
            original: self.original,
            map: Some(map),
        }
    }

    pub(crate) fn diagnostic(self, offset: usize, message: impl Display) -> eyre::Error {
        let original = self.map.map_or(offset, |map| map.original_offset(offset));
        let (line, column) = LineIndex::new(self.original).line_col_at(self.original, original);
        eyre::eyre!("{}:{line}:{column}: {message}", self.path.display())
    }

    pub(crate) fn parse_error(self, start: usize, error: ParseError) -> eyre::Error {
        self.diagnostic(
            start + error.span.start,
            format_args!("invalid emphasis: {}", error.message()),
        )
    }
}
