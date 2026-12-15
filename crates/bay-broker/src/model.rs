use crate::{Error, Result};
use hyper::body::Bytes;
use serde_json::Value;

// Check every object level that the provider interprets. Function parameter
// schemas are data, but must not ask a resolver to load another document.
fn local_schema(value: &Value) -> bool {
    match value {
        Value::Array(items) => items.iter().all(local_schema),
        Value::Object(fields) => fields.iter().all(|(key, value)| match key.as_str() {
            "$ref" | "$dynamicRef" | "$recursiveRef" | "$id" => {
                value.as_str().is_some_and(|s| s.starts_with('#'))
            }
            _ => local_schema(value),
        }),
        _ => true,
    }
}

fn function_tool(tool: &Value) -> bool {
    let Some(fields) = tool.as_object() else {
        return false;
    };
    let Some(function) = tool["function"].as_object() else {
        return false;
    };
    fields.len() == 2
        && tool["type"] == "function"
        && tool["function"]["name"].is_string()
        && function.iter().all(|(k, v)| match k.as_str() {
            "name" | "description" => v.is_string(),
            "strict" => v.is_boolean(),
            "parameters" => v.is_object() && local_schema(v),
            _ => false,
        })
}

fn function_call(call: &Value) -> bool {
    let Some(fields) = call.as_object() else {
        return false;
    };
    let f = &call["function"];
    fields.len() == 3
        && call["type"] == "function"
        && call["id"].is_string()
        && f.as_object().is_some_and(|obj| obj.len() == 2)
        && f["name"].is_string()
        && f["arguments"].is_string()
}

fn message(value: &Value) -> bool {
    let Some(fields) = value.as_object() else {
        return false;
    };
    matches!(
        value["role"].as_str(),
        Some("system" | "developer" | "user" | "assistant" | "tool")
    ) && (fields.contains_key("content") || fields.contains_key("tool_calls"))
        && fields.iter().all(|(key, v)| match key.as_str() {
            "role" | "name" | "tool_call_id" | "reasoning_content" => v.is_string(),
            "tool_calls" => v
                .as_array()
                .is_some_and(|calls| calls.iter().all(function_call)),
            "content" => {
                v.is_null()
                    || v.is_string()
                    || v.as_array().is_some_and(|parts| {
                        parts.iter().all(|p| {
                            p.as_object().is_some_and(|part| part.len() == 2)
                                && p["type"] == "text"
                                && p["text"].is_string()
                        })
                    })
            }
            _ => false,
        })
}

fn allowed(key: &str, value: &Value) -> bool {
    match key {
        "model" | "messages" => true,
        "tools" => value
            .as_array()
            .is_some_and(|tools| tools.iter().all(function_tool)),
        "stream_options" => {
            value.as_object().is_some_and(|o| o.len() == 1) && value["include_usage"].is_boolean()
        }
        "chat_template_kwargs" => {
            value.as_object().is_some_and(|o| o.len() == 1)
                && value["preserve_thinking"].is_boolean()
        }
        "stream" | "parallel_tool_calls" | "store" | "preserve_thinking" => value.is_boolean(),
        "max_tokens"
        | "max_completion_tokens"
        | "temperature"
        | "top_p"
        | "seed"
        | "frequency_penalty"
        | "presence_penalty"
        | "n" => value.is_number(),
        "tool_choice" | "reasoning_effort" | "user" => value.is_string(),
        "stop" => {
            value.is_string()
                || value
                    .as_array()
                    .is_some_and(|list| list.iter().all(Value::is_string))
        }
        _ => false,
    }
}

pub(crate) fn checked(body: &[u8], model: &str) -> Result<Bytes> {
    let value: Value = serde_json::from_slice(body).map_err(|_| Error::Denied)?;
    if value["model"] != model
        || !value["messages"]
            .as_array()
            .is_some_and(|m| !m.is_empty() && m.iter().all(message))
        || !value
            .as_object()
            .is_some_and(|m| m.iter().all(|(k, v)| allowed(k, v)))
    {
        return Err(Error::Denied);
    }
    // Never forward the original JSON: duplicate keys could be interpreted
    // differently by another parser.
    Ok(Bytes::from(
        serde_json::to_vec(&value).map_err(|_| Error::Denied)?,
    ))
}
