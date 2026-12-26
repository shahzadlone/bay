use crate::history::{MAX_ENTRIES, Sessions, Sessions::*};
use crate::{Error, Result, check_cwd, valid_id};
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};
use std::io::Write;

// Reject foreign lineage, prompt-cache identities and extra working roots.
// The borrowed ID identifies the exact field to replace, not other occurrences
// in titles, user messages, tool calls, signed provider payloads, etc.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Header<'a> {
    #[serde(rename = "type")]
    kind: &'a str,
    version: u32,
    id: &'a str,
    cwd: String,
    timestamp: Option<&'a str>,
    title: Option<String>,
    #[serde(rename = "titleSource")]
    title_source: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Title {
    #[serde(rename = "type")]
    kind: String,
    v: u8,
    title: String,
    source: Option<String>,
    updated_at: String,
    pad: String,
}

fn header<'a>(
    lines: &mut impl Iterator<Item = &'a [u8]>,
    sessions: Sessions,
    mut text: Option<&mut Vec<u8>>,
) -> Result<Header<'a>> {
    let mut line = lines.next().ok_or(Error::Header)?;
    if sessions == Omp && line.len() == 256 {
        if let Ok(slot) = serde_json::from_slice::<Title>(line) {
            if slot.kind != "title"
                || slot.v != 1
                || slot.updated_at.is_empty()
                || slot.title.contains('\0')
                || !slot.pad.bytes().all(|b| b == b' ')
                || !matches!(slot.source.as_deref(), None | Some("auto" | "user"))
            {
                return Err(Error::Header);
            }
            if let Some(out) = text.as_deref_mut() {
                if media_uri(&slot.title) || media_uri(&slot.updated_at) {
                    return Err(Error::Attachment);
                }
                out.extend_from_slice(line);
            }
            line = lines.next().ok_or(Error::Header)?;
        }
    }
    if line.len() > 65536 {
        return Err(Error::Header);
    }
    let h: Header = serde_json::from_slice(line).map_err(|_| Error::Header)?;
    if h.kind != "session"
        || h.version != 3
        || !valid_id(h.id)
        || (sessions == Pi && (h.title.is_some() || h.title_source.is_some()))
        || !matches!(h.title_source.as_deref(), None | Some("auto" | "user"))
    {
        return Err(Error::Header);
    }
    check_cwd(&h.cwd)?;
    if let Some(out) = text {
        if h.title.as_deref().is_some_and(media_uri) || h.timestamp.is_some_and(media_uri) {
            return Err(Error::Attachment);
        }
        write_line(out, line)?;
    }
    Ok(h)
}

// A statement from the journal, not proof that a provider completed a
// request or a tool changed files. Never copy arbitrary record strings.
fn recorded_reason(row: &Value, parent: Option<&'static str>) -> Option<&'static str> {
    match row["type"].as_str()? {
        "message" if row["message"]["role"] == "assistant" => {
            match row["message"]["stopReason"].as_str()? {
                "stop" => Some("stop"),
                "error" => Some("error"),
                "aborted" => Some("aborted"),
                "length" => Some("length"),
                "toolUse" => Some("toolUse"),
                _ => None,
            }
        }
        "message" | "reset_boundary" | "compaction" | "branch_summary" | "context_edit" => None,
        _ => parent,
    }
}

pub(super) struct Journal<'a> {
    pub id: &'a str,
    pub bytes: &'a [u8],
    pub hashes: BTreeSet<String>,
    pub recorded_stop_reason: Option<&'static str>,
    timestamp: Option<&'a str>,
}

impl<'a> Journal<'a> {
    pub fn parse(
        bytes: &'a [u8],
        sessions: Sessions,
        cwd: Option<&str>,
        mut text: Option<&mut Vec<u8>>,
    ) -> Result<Self> {
        if !bytes.ends_with(b"\n") {
            return Err(Error::UnsupportedHistory);
        }
        let mut lines = bytes.split_inclusive(|b| *b == b'\n');
        let h = header(&mut lines, sessions, text.as_deref_mut())?;
        if cwd.is_some_and(|expected| expected != h.cwd) {
            return Err(Error::DirectoryChanged);
        }
        let mut hashes = BTreeSet::new();
        // The last appended row selects a lineage. A physical backward scan
        // could report the last assistant on an unrelated sibling branch.
        let mut ids = HashMap::new();
        let mut recorded_stop_reason = None;
        for line in lines {
            if ids.len() >= MAX_ENTRIES {
                return Err(Error::HistoryLimit);
            }
            let mut row: Value =
                serde_json::from_slice(line).map_err(|_| Error::UnsupportedHistory)?;
            let id = row["id"].as_str().ok_or(Error::UnsupportedHistory)?;
            let parent = match row.get("parentId") {
                Some(Value::Null) => None,
                Some(Value::String(parent)) => *ids.get(parent).ok_or(Error::UnsupportedHistory)?,
                _ => return Err(Error::UnsupportedHistory),
            };
            recorded_stop_reason = recorded_reason(&row, parent);
            if id.is_empty()
                || ids.insert(id.to_owned(), recorded_stop_reason).is_some()
                || !supported(&row, sessions)
            {
                return Err(Error::UnsupportedHistory);
            }
            if let Some(out) = text.as_deref_mut() {
                text_only(&mut row, out)?;
            }
            // The native prompt cache contains documentation of local://
            // syntax, not session artifacts. It cannot authorize blob reads.
            if row["type"] != "custom" || row["customType"] != "committed-head" {
                attachments(&row, "", sessions, &mut hashes)?;
            }
        }
        Ok(Self {
            id: h.id,
            timestamp: h.timestamp,
            bytes,
            hashes,
            recorded_stop_reason,
        })
    }

    pub fn filename(&self, id: &str) -> String {
        // Only native ISO timestamps may contribute to a filename.
        let stamp = self.timestamp.filter(|s| {
            s.len() == 24
                && s.bytes().zip(b"0000-00-00T00:00:00.000Z").all(|(b, &c)| {
                    if c == b'0' {
                        b.is_ascii_digit()
                    } else {
                        b == c
                    }
                })
        });
        let prefix = stamp.unwrap_or("import").replace([':', '.'], "-");
        format!("{prefix}_{id}.jsonl")
    }

    pub fn write_as(&self, mut writer: impl Write, id: &str) -> Result<()> {
        // Header::id is borrowed directly from serde_json's input slice.
        let start = self.id.as_ptr() as usize - self.bytes.as_ptr() as usize;
        writer.write_all(&self.bytes[..start])?;
        writer.write_all(id.as_bytes())?;
        writer.write_all(&self.bytes[start + self.id.len()..])?;
        Ok(())
    }
}

fn write_line(out: &mut Vec<u8>, line: &[u8]) -> Result<()> {
    if out.len() + line.len() + 32 > super::LIMIT {
        return Err(Error::SnapshotLimit);
    }
    out.extend_from_slice(line);
    Ok(())
}

fn media_mime(value: &[u8]) -> bool {
    value
        .get(..6)
        .is_some_and(|s| s.eq_ignore_ascii_case(b"image/") || s.eq_ignore_ascii_case(b"audio/"))
}

fn media_uri(s: &str) -> bool {
    s.starts_with("blob:")
        || s.match_indices(':').any(|(i, _)| {
            i >= 4
                && s.as_bytes()[i - 4..i].eq_ignore_ascii_case(b"data")
                && media_mime(&s.as_bytes()[i + 1..])
        })
}

// Only native content blocks have a well-defined text equivalent. Refuse
// media elsewhere, including in previews or the normally opaque prompt cache.
fn has_media(value: &Value) -> bool {
    match value {
        Value::Array(items) => items.iter().any(has_media),
        Value::Object(fields) => {
            matches!(value["type"].as_str(), Some("image" | "audio"))
                || fields.iter().any(|(key, child)| {
                    matches!(key.as_str(), "image_url" | "audio_url")
                        || (matches!(key.as_str(), "mimeType" | "mime_type")
                            && child.as_str().is_some_and(|s| media_mime(s.as_bytes())))
                        || (matches!(key.as_str(), "images" | "audios" | "frames")
                            && child.as_array().is_none_or(|items| !items.is_empty()))
                        || has_media(child)
                })
        }
        Value::String(s) => media_uri(s),
        _ => false,
    }
}

fn text_only(row: &mut Value, out: &mut Vec<u8>) -> Result<()> {
    let content = match row["type"].as_str() {
        Some("message") => row["message"].get_mut("content"),
        Some("context_edit") => row.get_mut("replacement"),
        _ => None,
    };
    if let Some(blocks) = content.and_then(Value::as_array_mut) {
        for block in blocks {
            let marker = match block["type"].as_str() {
                Some("image") => "[Image omitted from checkpoint]",
                Some("audio") => "[Audio omitted from checkpoint]",
                _ => continue,
            };
            *block = serde_json::json!({"type":"text","text":marker});
        }
    }
    if has_media(row) {
        return Err(Error::Attachment);
    }
    // Serialize the inspected values, not the source bytes: duplicate keys
    // otherwise let discarded media survive in an apparently text-only row.
    serde_json::to_writer(&mut *out, row).map_err(std::io::Error::other)?;
    write_line(out, b"\n")
}

// Only known transcript entries. In particular, no credential pins, subagent
// revival contracts, scheduled prompts, mode changes or opaque plugin state.
fn supported(row: &Value, sessions: Sessions) -> bool {
    match row["type"].as_str() {
        Some("message") => {
            let message = &row["message"];
            match message["role"].as_str() {
                Some("user" | "assistant" | "toolResult") => content(&message["content"]),
                Some("system") if sessions == Pi => content(&message["content"]),
                Some("developer") if sessions == Omp => content(&message["content"]),
                Some("bashExecution") => {
                    message["command"].is_string() && message["output"].is_string()
                }
                _ => false,
            }
        }
        Some("model_change") => match sessions {
            Pi => row["modelId"].is_string() && row["provider"].is_string(),
            Omp => row["model"].is_string(),
        },
        Some("thinking_level_change") => row.get("thinkingLevel").is_some(),
        Some("compaction") => row["summary"].is_string() && row["firstKeptEntryId"].is_string(),
        Some("branch_summary") => row["summary"].is_string() && row["fromId"].is_string(),
        Some("label") => row["targetId"].is_string(),
        Some("session_info" | "usage") => sessions == Pi,
        Some("context_edit") if sessions == Pi => {
            row["targetId"].is_string()
                && row
                    .get("replacement")
                    .is_some_and(|v| v.is_null() || content(v))
        }
        Some("custom") if sessions == Omp => match row["customType"].as_str() {
            Some("committed-head") => {
                row["data"]["systemPrompt"]
                    .as_array()
                    .is_some_and(|lines| lines.iter().all(Value::is_string))
                    && row["data"]["wire"].is_object()
                    && row["data"]["modelKey"].is_string()
            }
            Some(
                "date-cwd-reminder"
                | "session_activation"
                | "session_exit"
                | "tool_execution_start"
                | "system-prompt-digest",
            ) => true,
            _ => false,
        },
        Some(
            "model_usage"
            | "service_tier_change"
            | "reset_boundary"
            | "title_change"
            | "ttsr_injection",
        ) => sessions == Omp,
        _ => false,
    }
}

fn content(value: &Value) -> bool {
    value.is_string()
        || value.as_array().is_some_and(|blocks| {
            blocks.iter().all(|b| match b["type"].as_str() {
                Some("text") => b["text"].is_string(),
                Some("thinking") => b["thinking"].is_string(),
                Some("toolCall") => {
                    b["id"].is_string() && b["name"].is_string() && b["arguments"].is_object()
                }
                Some("image" | "audio") => b["data"].is_string(),
                _ => false,
            })
        })
}

fn media(data: &str, sessions: Sessions, hashes: &mut BTreeSet<String>) -> Result<()> {
    if let Some(hash) = data.strip_prefix("blob:sha256:") {
        if sessions != Omp
            || hash.len() != 64
            || !hash
                .bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
        {
            return Err(Error::Attachment);
        }
        if !hashes.contains(hash) {
            if hashes.len() >= 4096 {
                return Err(Error::HistoryLimit);
            }
            hashes.insert(hash.to_owned());
        }
        return Ok(());
    }
    let raw = data.trim_end_matches('=');
    if raw.is_empty()
        || data.len() % 4 != 0
        || data.len() - raw.len() > 2
        || !raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/'))
    {
        return Err(Error::Attachment);
    }
    Ok(())
}

// Walk decoded JSON, not regex matches in transcript text. A quoted digest in
// a prompt must never authorize reading an unrelated blob from the guest home.
fn attachments(
    value: &Value,
    key: &str,
    sessions: Sessions,
    hashes: &mut BTreeSet<String>,
) -> Result<()> {
    match value {
        Value::Array(items) => {
            for item in items {
                if matches!(key, "images" | "audios" | "frames") && !item.is_object() {
                    return Err(Error::Attachment);
                }
                attachments(item, key, sessions, hashes)?;
            }
        }
        Value::Object(fields) => {
            let block = matches!(value["type"].as_str(), Some("image" | "audio"));
            let payload = block || matches!(key, "images" | "audios" | "frames");
            if payload
                && (!value["data"].is_string()
                    || !matches!(
                        key,
                        "content" | "replacement" | "preview" | "images" | "audios" | "frames"
                    ))
            {
                return Err(Error::Attachment);
            }
            for (field, child) in fields {
                match field.as_str() {
                    "data" if payload => {
                        media(child.as_str().ok_or(Error::Attachment)?, sessions, hashes)?
                    }
                    "image_url" | "audio_url" => {
                        let url = child.as_str().ok_or(Error::Attachment)?;
                        let data = match url.split_once(";base64,") {
                            Some((mime, data))
                                if mime.starts_with("data:image/")
                                    || mime.starts_with("data:audio/") =>
                            {
                                data
                            }
                            _ if url.starts_with("blob:") => url,
                            _ => return Err(Error::Attachment),
                        };
                        media(data, sessions, hashes)?;
                    }
                    "path" | "url" | "uri" | "source" if payload => return Err(Error::Attachment),
                    "images" | "audios" | "frames" if !child.is_array() => {
                        return Err(Error::Attachment);
                    }
                    "attachment" | "attachments" | "artifactId" | "artifactPath"
                    | "fullOutputPath" | "file_id" | "file_url"
                        if !child.is_null() =>
                    {
                        return Err(Error::Attachment);
                    }
                    _ => attachments(child, field, sessions, hashes)?,
                }
            }
        }
        Value::String(s)
            if s.starts_with("blob:") || s.contains("local://") || s.starts_with("file://") =>
        {
            return Err(Error::Attachment);
        }
        _ => (),
    }
    Ok(())
}
