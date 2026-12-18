//! Zero-allocation structured diagnostics built on `Error`, document traversal
//! and optional `SourceMap` line/column information.

use crate::doc::{Doc, NodeView};
use crate::error::{Error, ErrorCode};
use crate::node::{NodeId, ValueTag};
use crate::source::{LineCol, SourceMap};
use core::fmt;

/// One segment of a document path (object key bytes or array index).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathSegment<'a> {
    Key(&'a [u8]),
    Index(u32),
}

/// Fixed-capacity path stack (max nesting depth 128), borrowing keys from a
/// document. No heap allocation is performed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathStack<'a> {
    segments: [PathSegment<'a>; 128],
    len: u8,
}

impl<'a> PathStack<'a> {
    pub const fn new() -> Self {
        PathStack {
            segments: [PathSegment::Index(0); 128],
            len: 0,
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.len as usize
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline]
    pub fn as_slice(&self) -> &[PathSegment<'a>] {
        &self.segments[..self.len as usize]
    }

    #[inline]
    pub fn clear(&mut self) {
        self.len = 0;
    }

    #[inline]
    pub fn push_key(&mut self, key: &'a [u8]) -> bool {
        if self.len as usize >= 128 {
            return false;
        }
        self.segments[self.len as usize] = PathSegment::Key(key);
        self.len += 1;
        true
    }

    #[inline]
    pub fn push_index(&mut self, index: u32) -> bool {
        if self.len as usize >= 128 {
            return false;
        }
        self.segments[self.len as usize] = PathSegment::Index(index);
        self.len += 1;
        true
    }

    #[inline]
    pub fn pop(&mut self) -> Option<PathSegment<'a>> {
        if self.len == 0 {
            return None;
        }
        self.len -= 1;
        Some(self.segments[self.len as usize])
    }

    /// Writes an RFC 6901 JSON Pointer into `out`, returning its byte length.
    /// Returns `None` when the buffer is too small.
    pub fn write_pointer(&self, out: &mut [u8]) -> Option<usize> {
        let mut pos = 0usize;
        for seg in self.as_slice() {
            if pos >= out.len() {
                return None;
            }
            out[pos] = b'/';
            pos += 1;
            match seg {
                PathSegment::Key(key) => {
                    for &b in *key {
                        if b == b'~' {
                            if pos + 2 > out.len() {
                                return None;
                            }
                            out[pos] = b'~';
                            out[pos + 1] = b'0';
                            pos += 2;
                        } else if b == b'/' {
                            if pos + 2 > out.len() {
                                return None;
                            }
                            out[pos] = b'~';
                            out[pos + 1] = b'1';
                            pos += 2;
                        } else {
                            if pos >= out.len() {
                                return None;
                            }
                            out[pos] = b;
                            pos += 1;
                        }
                    }
                }
                PathSegment::Index(i) => {
                    let mut buf = [0u8; 10];
                    let mut n = 0usize;
                    let mut v = *i;
                    if v == 0 {
                        buf[0] = b'0';
                        n = 1;
                    } else {
                        let mut tmp = [0u8; 10];
                        let mut k = 0usize;
                        while v > 0 {
                            tmp[k] = b'0' + (v % 10) as u8;
                            v /= 10;
                            k += 1;
                        }
                        while k > 0 {
                            k -= 1;
                            buf[n] = tmp[k];
                            n += 1;
                        }
                    }
                    if pos + n > out.len() {
                        return None;
                    }
                    out[pos..pos + n].copy_from_slice(&buf[..n]);
                    pos += n;
                }
            }
        }
        Some(pos)
    }

    /// Returns the JSON Pointer length in bytes.
    pub fn pointer_len(&self) -> usize {
        let mut len = 0usize;
        for seg in self.as_slice() {
            len += 1;
            match seg {
                PathSegment::Key(key) => {
                    for &b in *key {
                        len += if b == b'~' || b == b'/' { 2 } else { 1 };
                    }
                }
                PathSegment::Index(i) => {
                    len += if *i == 0 {
                        1
                    } else {
                        (*i).ilog10() as usize + 1
                    };
                }
            }
        }
        len
    }

    /// Allocates an RFC 6901 JSON Pointer string (raw key bytes).
    pub fn to_pointer_string(&self) -> String {
        let mut bytes = vec![0u8; self.pointer_len()];
        let n = self.write_pointer(&mut bytes).unwrap_or(0);
        bytes.truncate(n);
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

impl Default for PathStack<'_> {
    fn default() -> Self {
        PathStack::new()
    }
}

/// Structured, zero-allocation diagnostic view for an operation error.
///
/// The existing `Error` (`Copy`, lightweight) and `Result` APIs are unchanged;
/// `Diagnostic` adds path, expected/actual tags, byte range and optional
/// source-map line/column positions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic<'a> {
    pub code: ErrorCode,
    pub path: PathStack<'a>,
    pub expected: Option<ValueTag>,
    pub actual: Option<ValueTag>,
    pub byte_start: Option<u32>,
    pub byte_end: Option<u32>,
    pub start: Option<LineCol>,
    pub end: Option<LineCol>,
}

/// Compatibility alias for callers using the "ErrorDetail" terminology.
pub type ErrorDetail<'a> = Diagnostic<'a>;

impl<'a> Diagnostic<'a> {
    pub fn new(code: ErrorCode) -> Self {
        Diagnostic {
            code,
            path: PathStack::new(),
            expected: None,
            actual: None,
            byte_start: None,
            byte_end: None,
            start: None,
            end: None,
        }
    }

    pub fn from_error(err: Error) -> Self {
        Diagnostic::new(err.code())
    }

    #[inline]
    pub fn with_path(mut self, path: PathStack<'a>) -> Self {
        self.path = path;
        self
    }

    #[inline]
    pub fn with_types(mut self, expected: Option<ValueTag>, actual: Option<ValueTag>) -> Self {
        self.expected = expected;
        self.actual = actual;
        self
    }

    #[inline]
    pub fn with_byte_range(mut self, start: usize, end: usize) -> Self {
        self.byte_start = u32::try_from(start).ok();
        self.byte_end = u32::try_from(end).ok();
        self
    }

    #[inline]
    pub fn with_line_col(mut self, start: LineCol, end: LineCol) -> Self {
        self.start = Some(start);
        self.end = Some(end);
        self
    }

    /// Writes the diagnostic's JSON Pointer into `out`.
    pub fn write_pointer(&self, out: &mut [u8]) -> Option<usize> {
        self.path.write_pointer(out)
    }

    /// Allocates the diagnostic's JSON Pointer string (for display/tests).
    pub fn pointer(&self) -> String {
        self.path.to_pointer_string()
    }
}

impl fmt::Display for Diagnostic<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.code.name())?;
        if let Some(pos) = self.start {
            write!(f, " at {}:{}", pos.line, pos.column)?;
        }
        if let Some(actual) = self.actual {
            write!(f, " (actual {actual:?}")?;
            if let Some(expected) = self.expected {
                write!(f, ", expected {expected:?}")?;
            }
            write!(f, ")")?;
        } else if let Some(expected) = self.expected {
            write!(f, " (expected {expected:?})")?;
        }
        if !self.path.is_empty() {
            f.write_str(" at ")?;
            for seg in self.path.as_slice() {
                f.write_str("/")?;
                match seg {
                    PathSegment::Key(key) => match core::str::from_utf8(key) {
                        Ok(k) => {
                            for ch in k.chars() {
                                match ch {
                                    '~' => f.write_str("~0")?,
                                    '/' => f.write_str("~1")?,
                                    c => write!(f, "{c}")?,
                                }
                            }
                        }
                        Err(_) => f.write_str("?")?,
                    },
                    PathSegment::Index(i) => write!(f, "{i}")?,
                }
            }
        }
        Ok(())
    }
}

impl Doc<'_> {
    /// Returns the path from the root to `node_id` (borrowing keys from the
    /// document), or `None` when the node id does not exist.
    pub fn path_of<'a>(&'a self, node_id: NodeId) -> Option<PathStack<'a>> {
        self.try_node(node_id)?;
        fn find<'a>(node: NodeView<'a>, target: NodeId, path: &mut PathStack<'a>) -> bool {
            if node.id() == target {
                return true;
            }
            match node.tag() {
                ValueTag::Array => {
                    let mut idx = 0u32;
                    for child in node.iter() {
                        if path.push_index(idx) {
                            if find(child, target, path) {
                                return true;
                            }
                            path.pop();
                        }
                        idx = idx.saturating_add(1);
                    }
                }
                ValueTag::Object => {
                    for (key, child) in node.entries() {
                        if path.push_key(key) {
                            if find(child, target, path) {
                                return true;
                            }
                            path.pop();
                        }
                    }
                }
                _ => {}
            }
            false
        }
        let mut path = PathStack::new();
        if find(self.root(), node_id, &mut path) {
            Some(path)
        } else {
            None
        }
    }

    /// Builds a zero-allocation `Diagnostic` for an `Error` associated with a
    /// node id in this document. If `source_map` is provided, the node's span
    /// supplies byte range and line/column information.
    pub fn diagnose_error<'a>(
        &'a self,
        err: Error,
        source_map: Option<&SourceMap>,
    ) -> Diagnostic<'a> {
        let mut diag = Diagnostic::from_error(err);
        let Some(pos) = err.position() else {
            return diag;
        };
        let Ok(node_id) = u32::try_from(pos) else {
            return diag;
        };
        if self.try_node(node_id).is_some() {
            if let Some(path) = self.path_of(node_id) {
                diag.path = path;
            }
            diag.actual = Some(self.node(node_id).tag());
            if let Some(map) = source_map {
                if let Some(span) = map.span(node_id) {
                    diag.byte_start = Some(span.byte_start);
                    diag.byte_end = Some(span.byte_end);
                    diag.start = Some(span.start());
                    diag.end = Some(span.end());
                }
            }
        }
        diag
    }
}
