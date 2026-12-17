//! Bounded fallback for one explicitly selected, host-verified UTF-8 document.
use crate::{
    Age, DocPath, Error, Grants, Operation, Pin, Request, Result, Review, Target, Uuid,
    VerifiedCaller,
};
use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Exact,
    Token,
    /// Named function and generator declarations, not variable bindings.
    JsFunction,
    /// Direct calls by spelling; not member calls or resolved symbols.
    JsCall,
}

/// The trusted adapter supplies the size and digest from the target revision,
/// never from the query or from an unverified search index.
pub struct Document {
    pub target: Target,
    pub path: DocPath,
    pub size: u64,
    pub digest: Pin,
}

pub struct Query<'a> {
    review: Review,
    method: Method,
    needle: &'a str,
}

pub struct Pending {
    review: Review,
    method: Method,
    ranges: Vec<Range<usize>>,
    truncated: bool,
}

#[derive(Debug)]
pub struct Matches {
    pub target: Target,
    pub path: DocPath,
    pub digest: Pin,
    pub method: Method,
    /// Non-overlapping, zero-based half-open UTF-8 byte ranges in source order.
    pub ranges: Vec<Range<usize>>,
    pub truncated: bool,
}

fn token(c: char) -> bool {
    c == '_' || c.is_alphanumeric()
}

impl Grants {
    /// Obtain permission before fetching the text. Historical access is separate.
    pub fn search<'a>(
        &self,
        caller: &impl VerifiedCaller,
        grant: Uuid,
        document: Document,
        method: Method,
        needle: &'a str,
    ) -> Result<Query<'a>> {
        if needle.is_empty()
            || needle.len() > 256
            || method == Method::Token && !needle.chars().all(token)
        {
            return Err(Error::Invalid);
        }
        let operation = match document.target.age {
            Age::Current => Operation::Read,
            Age::Historical => Operation::ReadHistory,
        };
        let review = self.prepare(
            caller,
            Request {
                grant,
                target: document.target,
                path: document.path,
                operation,
                bytes: document.size,
                input: document.digest,
            },
        )?;
        if matches!(method, Method::JsFunction | Method::JsCall) {
            let path = review.request.path.as_str();
            if ![".js", ".mjs", ".cjs"]
                .iter()
                .any(|suffix| path.ends_with(suffix))
            {
                return Err(Error::Invalid);
            }
            if document.size > 64 << 10 {
                return Err(Error::TooLarge);
            }
        }
        if document.size > 4 << 20 {
            return Err(Error::TooLarge);
        }
        Ok(Query {
            review,
            method,
            needle,
        })
    }
}

impl Query<'_> {
    /// Scan in the trusted host. Neither counts nor offsets leave this object
    /// until the caller's authority is checked again.
    pub fn scan(self, text: &str) -> Result<Pending> {
        let request = &self.review.request;
        if text.len() as u64 != request.bytes || Pin::digest(text.as_bytes()) != request.input {
            return Err(Error::Stale);
        }
        let mut result = Pending {
            review: self.review,
            method: self.method,
            ranges: Vec::new(),
            truncated: false,
        };
        if matches!(self.method, Method::JsFunction | Method::JsCall) {
            result.javascript(text, self.needle)?;
            return Ok(result);
        }
        for (start, matched) in text.match_indices(self.needle) {
            let end = start + matched.len();
            if self.method == Method::Token
                && (text[..start].chars().next_back().is_some_and(token)
                    || text[end..].chars().next().is_some_and(token))
            {
                continue;
            }
            if !result.record(start..end) {
                break;
            }
        }
        Ok(result)
    }
}

impl Pending {
    fn record(&mut self, range: Range<usize>) -> bool {
        if self.ranges.len() == 128 {
            self.truncated = true;
            return false;
        }
        self.ranges.push(range);
        true
    }

    fn javascript(&mut self, text: &str, needle: &str) -> Result<()> {
        use tree_sitter::{ParseOptions, Parser};
        let mut parser = Parser::new();
        parser
            .set_language(&tree_sitter_javascript::LANGUAGE.into())
            .map_err(|_| Error::Unavailable)?;
        let start = std::time::Instant::now();
        let mut over_limit = |_: &tree_sitter::ParseState| start.elapsed().as_millis() >= 250;
        let options = ParseOptions::new().progress_callback(&mut over_limit);
        let tree = parser
            .parse_with_options(
                &mut |offset, _| &text.as_bytes()[offset..],
                None,
                Some(options),
            )
            .ok_or(Error::Unavailable)?;
        if tree.root_node().has_error() {
            return Err(Error::Invalid);
        }
        let mut cursor = tree.walk();
        loop {
            let node = cursor.node();
            let name = match (self.method, node.kind()) {
                (Method::JsFunction, "function_declaration" | "generator_function_declaration") => {
                    node.child_by_field_name("name")
                }
                (Method::JsCall, "call_expression")
                    if node
                        .child_by_field_name("arguments")
                        .is_some_and(|args| args.kind() == "arguments") =>
                {
                    node.child_by_field_name("function")
                }
                _ => None,
            };
            if let Some(id) = name
                .filter(|id| id.kind() == "identifier" && text.get(id.byte_range()) == Some(needle))
            {
                if !self.record(id.byte_range()) {
                    return Ok(());
                }
            }
            if !cursor.goto_first_child() {
                while !cursor.goto_next_sibling() {
                    if !cursor.goto_parent() {
                        return Ok(());
                    }
                }
            }
        }
    }

    pub fn release(self, grants: &Grants, caller: &impl VerifiedCaller) -> Result<Matches> {
        grants.with_recheck(caller, self.review, |request| Matches {
            target: request.target.clone(),
            path: request.path.clone(),
            digest: request.input.clone(),
            method: self.method,
            ranges: self.ranges,
            truncated: self.truncated,
        })
    }
}
