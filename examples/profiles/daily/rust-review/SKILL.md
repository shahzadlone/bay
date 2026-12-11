---
name: rust-review
description: Review Rust fallible I/O and cleanup paths for lost errors or partial writes.
---

For each changed I/O operation, follow both success and failure to the caller. Identify which bytes or files are already visible on failure. Check that `Drop` is not the only place a required flush or close can fail. Report a concrete failing input or interruption point, the visible result, and a narrowly scoped test.
