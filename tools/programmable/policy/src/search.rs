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
        let mut ranges = Vec::new();
        let mut truncated = false;
        for (start, matched) in text.match_indices(self.needle) {
            let end = start + matched.len();
            if self.method == Method::Token
                && (text[..start].chars().next_back().is_some_and(token)
                    || text[end..].chars().next().is_some_and(token))
            {
                continue;
            }
            if ranges.len() == 128 {
                truncated = true;
                break;
            }
            ranges.push(start..end);
        }
        Ok(Pending {
            review: self.review,
            method: self.method,
            ranges,
            truncated,
        })
    }
}

impl Pending {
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
