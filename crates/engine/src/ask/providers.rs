//! The four ways a question goes out and its answer comes back: Ollama's chat API on this
//! computer, Anthropic's Messages API (with its own citations), OpenAI's Chat Completions API and
//! Google's Gemini API (with the marked-page citations of [`super::cite`]).

use serde_json::{Value, json};

use super::{Answer, Connection, Provider, Sent, Turn, cite};

/// The Messages API version the Anthropic request is written for.
pub const ANTHROPIC_VERSION: &str = "2026-10-21";
/// Server-side fallback when a safety classifier declines: another Claude model answers instead.
const ANTHROPIC_FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";
/// The longest answer asked for, in tokens.
const MAX_ANSWER_TOKENS: u64 = 8192;

const SYSTEM: &str = "You answer questions about the document the person has open, using only what the document says. \
If the document doesn't answer the question, say so plainly rather than guessing. \
Answer in the language of the question, briefly, in plain prose.";

/// The pages as one text, each marked with its number.
fn marked_document(title: &str, sent: &Sent) -> String {
    let mut s = format!("<document title=\"{}\">\n", title.replace('"', "'"));
    for &i in &sent.pages {
        s.push_str(&format!("<page n=\"{}\">\n{}\n</page>\n", i + 1, sent.texts[i].trim()));
    }
    s.push_str("</document>");
    s
}

fn system(sent: &Sent, marked: bool) -> String {
    let mut s = SYSTEM.to_string();
    if marked {
        s.push(' ');
        s.push_str(cite::HOW_TO_CITE);
    }
    if sent.pages.len() < sent.texts.len() {
        s.push_str(" Only the pages most related to the question are included; if they don't answer it, say that the answer may be on pages that were not included.");
    }
    s
}

/// A conversation as alternating (role, text) turns: the document with the first question, the
/// answers as they came back.
fn turns(title: &str, sent: &Sent, history: &[Turn], question: &str) -> Vec<(&'static str, String)> {
    let doc = marked_document(title, sent);
    let mut out = Vec::new();
    for (i, t) in history.iter().enumerate() {
        out.push(("user", if i == 0 { format!("{doc}\n\n{}", t.question) } else { t.question.clone() }));
        out.push(("assistant", t.answer.raw_text()));
    }
    out.push(("user", if history.is_empty() { format!("{doc}\n\n{question}") } else { question.to_string() }));
    out
}

pub(crate) fn request(conn: &Connection, title: &str, sent: &Sent, history: &[Turn], question: &str) -> (String, Vec<(String, String)>, Value) {
    let base = conn.endpoint.trim_end_matches('/');
    let key = conn.key.clone().unwrap_or_default();
    match conn.provider {
        Provider::Anthropic => (format!("{base}/v1/messages"), anthropic_headers(&key), anthropic_body(conn, title, sent, history, question)),
        Provider::OpenAi => {
            let mut messages = vec![json!({ "role": "system", "content": system(sent, true) })];
            messages.extend(turns(title, sent, history, question).into_iter().map(|(role, text)| json!({ "role": role, "content": text })));
            let body = json!({ "model": conn.model, "messages": messages, "max_completion_tokens": MAX_ANSWER_TOKENS });
            (format!("{base}/v1/chat/completions"), vec![("authorization".into(), format!("Bearer {key}"))], body)
        }
        Provider::Google => {
            let contents: Vec<Value> = turns(title, sent, history, question)
                .into_iter()
                .map(|(role, text)| json!({ "role": if role == "assistant" { "model" } else { "user" }, "parts": [{ "text": text }] }))
                .collect();
            let body = json!({
                "systemInstruction": { "parts": [{ "text": system(sent, true) }] },
                "contents": contents,
                "generationConfig": { "maxOutputTokens": MAX_ANSWER_TOKENS },
            });
            let model = conn.model.trim_start_matches("models/");
            (format!("{base}/v1beta/models/{model}:generateContent"), vec![("x-goog-api-key".into(), key)], body)
        }
        Provider::Ollama => {
            let mut messages = vec![json!({ "role": "system", "content": system(sent, true) })];
            messages.extend(turns(title, sent, history, question).into_iter().map(|(role, text)| json!({ "role": role, "content": text })));
            // Ollama reads only a short stretch unless asked for more: room for what is sent.
            let chars: usize = messages.iter().filter_map(|m| m["content"].as_str()).map(str::len).sum();
            let num_ctx = (chars / 3 + MAX_ANSWER_TOKENS as usize).clamp(8192, sent.context_tokens.max(8192));
            let body = json!({ "model": conn.model, "messages": messages, "stream": false, "options": { "num_ctx": num_ctx } });
            (format!("{base}/api/chat"), Vec::new(), body)
        }
    }
}

fn anthropic_headers(key: &str) -> Vec<(String, String)> {
    let auth = if let Some(token) = key.strip_prefix("Bearer ") {
        ("authorization".to_string(), format!("Bearer {token}"))
    } else {
        ("x-api-key".to_string(), key.to_string())
    };
    vec![auth, ("anthropic-version".into(), ANTHROPIC_VERSION.into()), ("anthropic-beta".into(), ANTHROPIC_FALLBACK_BETA.into())]
}

/// Anthropic: the pages as one custom-content document with citations on, one block per page sent,
/// cached so follow-up questions cost less; earlier answers go back as they came.
fn anthropic_body(conn: &Connection, title: &str, sent: &Sent, history: &[Turn], question: &str) -> Value {
    let blocks: Vec<Value> = sent
        .pages
        .iter()
        .map(|&i| {
            let text = sent.texts[i].trim();
            json!({ "type": "text", "text": if text.is_empty() { format!("[Page {} has no text]", i + 1) } else { format!("[Page {}]\n{text}", i + 1) } })
        })
        .collect();
    let document = json!({
        "type": "document",
        "source": { "type": "content", "content": blocks },
        "title": title,
        "context": "Each content block is one page of the document; its first line names the page.",
        "citations": { "enabled": true },
        "cache_control": { "type": "ephemeral" },
    });
    let mut messages = Vec::new();
    for (i, turn) in history.iter().enumerate() {
        let user = if i == 0 { json!([document.clone(), { "type": "text", "text": turn.question }]) } else { json!(turn.question) };
        messages.push(json!({ "role": "user", "content": user }));
        messages.push(json!({ "role": "assistant", "content": turn.answer.content }));
    }
    let user = if history.is_empty() { json!([document, { "type": "text", "text": question }]) } else { json!(question) };
    messages.push(json!({ "role": "user", "content": user }));
    json!({
        "model": conn.model,
        "max_tokens": 16000,
        "system": system(sent, false),
        "output_config": { "effort": "medium" },
        "fallbacks": "default",
        "messages": messages,
    })
}

/// The error a provider answered with, worded for the person.
pub(crate) fn error_in(provider: Provider, v: &Value) -> Option<String> {
    let e = v.get("error")?;
    if let Some(s) = e.as_str() {
        return Some(s.to_string());
    }
    let message = e.get("message").and_then(Value::as_str).unwrap_or("");
    let kind = e.get("type").or_else(|| e.get("status")).and_then(Value::as_str).unwrap_or("error");
    Some(format!("{} — {kind}: {message}", provider.name()))
}

/// The answer in a provider's response. `sent` maps Anthropic's blocks back to pages and gives
/// the pages' text for checking the other providers' quotes.
pub(crate) fn answer(provider: Provider, v: &Value, sent: &Sent) -> Result<Answer, String> {
    if let Some(e) = error_in(provider, v) {
        return Err(e);
    }
    let n = |p: &[&str]| p.iter().try_fold(v, |o, k| o.get(*k)).and_then(Value::as_u64).unwrap_or(0);
    let (text, stopped, input, output, cached) = match provider {
        Provider::Anthropic => return anthropic_answer(v, sent),
        Provider::OpenAi => {
            let choice = v.get("choices").and_then(|c| c.get(0)).ok_or("the response has no answer")?;
            let text = choice.pointer("/message/content").and_then(Value::as_str).unwrap_or("").to_string();
            let stop = match choice.get("finish_reason").and_then(Value::as_str) {
                Some("length") => Some("max_tokens".to_string()),
                Some("content_filter") => Some("refusal".to_string()),
                _ => None,
            };
            (text, stop, n(&["usage", "prompt_tokens"]), n(&["usage", "completion_tokens"]), n(&["usage", "prompt_tokens_details", "cached_tokens"]))
        }
        Provider::Google => {
            let cand = v.get("candidates").and_then(|c| c.get(0));
            let text: String = cand
                .and_then(|c| c.pointer("/content/parts"))
                .and_then(Value::as_array)
                .map(|parts| {
                    parts
                        .iter()
                        .filter(|p| p.get("thought").and_then(Value::as_bool) != Some(true))
                        .filter_map(|p| p.get("text").and_then(Value::as_str))
                        .collect()
                })
                .unwrap_or_default();
            let blocked = v.pointer("/promptFeedback/blockReason").is_some();
            let stop = match cand.and_then(|c| c.get("finishReason")).and_then(Value::as_str) {
                _ if blocked => Some("refusal".to_string()),
                Some("MAX_TOKENS") => Some("max_tokens".to_string()),
                Some("SAFETY" | "RECITATION" | "PROHIBITED_CONTENT" | "BLOCKLIST" | "SPII") => Some("refusal".to_string()),
                _ => None,
            };
            (
                text,
                stop,
                n(&["usageMetadata", "promptTokenCount"]),
                n(&["usageMetadata", "candidatesTokenCount"]),
                n(&["usageMetadata", "cachedContentTokenCount"]),
            )
        }
        Provider::Ollama => {
            let text = v.pointer("/message/content").and_then(Value::as_str).unwrap_or("").to_string();
            let stop = (v.get("done_reason").and_then(Value::as_str) == Some("length")).then(|| "max_tokens".to_string());
            (text, stop, n(&["prompt_eval_count"]), n(&["eval_count"]), 0)
        }
    };
    // Some local models think aloud first; only the answer is kept.
    let text = strip_thinking(&text);
    Ok(Answer {
        parts: cite::checked_parts(&text, &sent.texts),
        content: Value::String(text),
        stopped,
        input_tokens: input,
        output_tokens: output,
        cached_tokens: cached,
        pages_read: (sent.pages.len() < sent.texts.len()).then(|| sent.pages.clone()),
    })
}

fn strip_thinking(text: &str) -> String {
    match (text.find("<think>"), text.find("</think>")) {
        (Some(a), Some(b)) if a < b => format!("{}{}", &text[..a], &text[b + "</think>".len()..]).trim().to_string(),
        _ => text.trim().to_string(),
    }
}

fn anthropic_answer(v: &Value, sent: &Sent) -> Result<Answer, String> {
    let content = v.get("content").cloned().ok_or("the response has no content")?;
    let stop = v.get("stop_reason").and_then(Value::as_str).unwrap_or("");
    let mut parts = Vec::new();
    for block in content.as_array().map(Vec::as_slice).unwrap_or_default() {
        if block.get("type").and_then(Value::as_str) != Some("text") {
            continue;
        }
        let text = block.get("text").and_then(Value::as_str).unwrap_or("").to_string();
        let citations = block
            .get("citations")
            .and_then(Value::as_array)
            .map(|list| {
                list.iter()
                    .filter_map(|c| {
                        let block = c.get("start_block_index").and_then(Value::as_u64)? as usize;
                        let page = *sent.pages.get(block)?;
                        let quote = c.get("cited_text").and_then(Value::as_str).unwrap_or("").trim().to_string();
                        // The API quotes the block itself: checked by construction.
                        Some(super::Citation { page, quote, verified: true })
                    })
                    .collect()
            })
            .unwrap_or_default();
        parts.push(super::AnswerPart { text, citations });
    }
    let usage = v.get("usage");
    let n = |k: &str| usage.and_then(|u| u.get(k)).and_then(Value::as_u64).unwrap_or(0);
    Ok(Answer {
        parts,
        content,
        stopped: matches!(stop, "max_tokens" | "refusal").then(|| stop.to_string()),
        input_tokens: n("input_tokens") + n("cache_read_input_tokens") + n("cache_creation_input_tokens"),
        output_tokens: n("output_tokens"),
        cached_tokens: n("cache_read_input_tokens"),
        pages_read: (sent.pages.len() < sent.texts.len()).then(|| sent.pages.clone()),
    })
}

/// Where a provider lists its models, and how to read the list.
pub(crate) fn models_request(conn: &Connection) -> (String, Vec<(String, String)>) {
    let base = conn.endpoint.trim_end_matches('/');
    let key = conn.key.clone().unwrap_or_default();
    match conn.provider {
        Provider::Anthropic => (format!("{base}/v1/models?limit=100"), anthropic_headers(&key)),
        Provider::OpenAi => (format!("{base}/v1/models"), vec![("authorization".into(), format!("Bearer {key}"))]),
        Provider::Google => (format!("{base}/v1beta/models?pageSize=200"), vec![("x-goog-api-key".into(), key)]),
        Provider::Ollama => (format!("{base}/api/tags"), Vec::new()),
    }
}

pub(crate) fn models_in(provider: Provider, v: &Value) -> Result<Vec<String>, String> {
    if let Some(e) = error_in(provider, v) {
        return Err(e);
    }
    let list = |key: &str| v.get(key).and_then(Value::as_array).cloned().unwrap_or_default();
    let mut names: Vec<String> = match provider {
        Provider::Anthropic | Provider::OpenAi => list("data").iter().filter_map(|m| m.get("id").and_then(Value::as_str).map(String::from)).collect(),
        Provider::Google => list("models")
            .iter()
            .filter(|m| {
                m.get("supportedGenerationMethods").and_then(Value::as_array).is_some_and(|a| a.iter().any(|x| x.as_str() == Some("generateContent")))
            })
            .filter_map(|m| m.get("name").and_then(Value::as_str).map(|n| n.trim_start_matches("models/").to_string()))
            .collect(),
        Provider::Ollama => list("models").iter().filter_map(|m| m.get("name").and_then(Value::as_str).map(String::from)).collect(),
    };
    // Models that don't chat (speech, images, embeddings, moderation) are left out of OpenAI's list.
    if provider == Provider::OpenAi {
        names.retain(|n| {
            !["embedding", "tts", "whisper", "dall-e", "moderation", "transcribe", "image", "realtime", "audio", "search"]
                .iter()
                .any(|x| n.contains(x))
        });
    }
    names.sort();
    names.dedup();
    Ok(names)
}
