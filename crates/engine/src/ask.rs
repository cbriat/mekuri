//! Ask about this document: a question about the open document goes to Claude (Anthropic's
//! Messages API) with the document's text, one block per page, and comes back answered with the
//! pages it rests on.
//!
//! Off until the person turns it on and gives a credential: the document's text leaves the
//! computer only when they ask a question. The request uses the person's own API key (or the
//! token of an `ant auth login` sign-in) and is billed to their Anthropic account.
//!
//! Each page is one block of a "custom content" document with citations on, so every citation
//! the answer carries names the block, and so the page, it quotes. The document block is cached,
//! so follow-up questions about the same document cost less. Earlier answers are sent back as
//! they came, unchanged.

use serde_json::{Value, json};

/// The Messages API version this request is written for.
pub const API_VERSION: &str = "2026-10-21";
/// The model asked, unless the person picks another.
pub const DEFAULT_MODEL: &str = "claude-opus-5-5";
pub const DEFAULT_ENDPOINT: &str = "https://api.anthropic.com";
/// Server-side fallback when a safety classifier declines: another model answers instead.
const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";
/// The most text sent for one document, in characters: about 750 000 tokens, inside the
/// model's context with room for the conversation. A longer document is refused, not cut.
pub const MAX_DOCUMENT_CHARS: usize = 3_000_000;

const SYSTEM: &str = "You answer questions about the document the person has open, using only what the document says. \
Cite the passages you rely on. If the document doesn't answer the question, say so plainly rather than guessing. \
Answer in the language of the question, briefly, in plain prose.";

/// How the request is signed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Credential {
    /// An API key (`x-api-key`).
    ApiKey(String),
    /// An access token from `ant auth login` (`Authorization: Bearer`).
    Bearer(String),
}

/// One earlier question and the answer's content as the API returned it.
#[derive(Clone, Debug, PartialEq)]
pub struct Turn {
    pub question: String,
    pub content: Value,
}

/// A passage the answer cites: the page (0-based) and the text quoted from it.
#[derive(Clone, Debug, PartialEq)]
pub struct Citation {
    pub page: usize,
    pub quote: String,
}

/// A piece of the answer and the passages it cites.
#[derive(Clone, Debug, PartialEq)]
pub struct AnswerPart {
    pub text: String,
    pub citations: Vec<Citation>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub parts: Vec<AnswerPart>,
    /// The answer's content as returned, to send back with the next question.
    pub content: Value,
    /// Why the answer ended, when not because it was complete: `max_tokens` (cut short) or
    /// `refusal` (declined).
    pub stopped: Option<String>,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cached_tokens: u64,
}

impl Answer {
    /// The answer as plain text.
    pub fn text(&self) -> String {
        self.parts.iter().map(|p| p.text.as_str()).collect()
    }
}

/// The request body: the document's pages (their text, in order), the earlier turns, and the
/// new question.
pub fn request_body(model: &str, title: &str, pages: &[String], history: &[Turn], question: &str) -> Result<Value, String> {
    let total: usize = pages.iter().map(|p| p.chars().count()).sum();
    if total > MAX_DOCUMENT_CHARS {
        return Err(format!("the document has too much text to send ({total} characters; at most {MAX_DOCUMENT_CHARS})"));
    }
    if total == 0 {
        return Err("the document has no text to ask about (a scan needs Recognize text first)".into());
    }
    // A block may not be empty: a page without text says so, and keeps its place.
    let blocks: Vec<Value> = pages
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let text = if p.trim().is_empty() { format!("[Page {} has no text]", i + 1) } else { p.clone() };
            json!({ "type": "text", "text": text })
        })
        .collect();
    let document = json!({
        "type": "document",
        "source": { "type": "content", "content": blocks },
        "title": title,
        "context": "Each content block is one page of the document, in order: block 0 is page 1.",
        "citations": { "enabled": true },
        "cache_control": { "type": "ephemeral" },
    });
    let mut messages = Vec::new();
    for (i, turn) in history.iter().enumerate() {
        let user = if i == 0 { json!([document.clone(), { "type": "text", "text": turn.question }]) } else { json!(turn.question) };
        messages.push(json!({ "role": "user", "content": user }));
        messages.push(json!({ "role": "assistant", "content": turn.content }));
    }
    let user = if history.is_empty() { json!([document, { "type": "text", "text": question }]) } else { json!(question) };
    messages.push(json!({ "role": "user", "content": user }));
    Ok(json!({
        "model": model,
        "max_tokens": 16000,
        "system": SYSTEM,
        "output_config": { "effort": "medium" },
        "fallbacks": "default",
        "messages": messages,
    }))
}

/// The answer in a Messages API response.
pub fn parse_answer(response: &Value) -> Result<Answer, String> {
    if let Some(e) = response.get("error") {
        let kind = e.get("type").and_then(Value::as_str).unwrap_or("error");
        let message = e.get("message").and_then(Value::as_str).unwrap_or("");
        return Err(format!("{kind}: {message}"));
    }
    let content = response.get("content").cloned().ok_or("the response has no content")?;
    let stop = response.get("stop_reason").and_then(Value::as_str).unwrap_or("");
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
                        let page = c.get("start_block_index").and_then(Value::as_u64)?;
                        let quote = c.get("cited_text").and_then(Value::as_str).unwrap_or("").trim().to_string();
                        Some(Citation { page: page as usize, quote })
                    })
                    .collect()
            })
            .unwrap_or_default();
        parts.push(AnswerPart { text, citations });
    }
    let usage = response.get("usage");
    let n = |k: &str| usage.and_then(|u| u.get(k)).and_then(Value::as_u64).unwrap_or(0);
    Ok(Answer {
        parts,
        content,
        stopped: matches!(stop, "max_tokens" | "refusal").then(|| stop.to_string()),
        input_tokens: n("input_tokens") + n("cache_read_input_tokens") + n("cache_creation_input_tokens"),
        output_tokens: n("output_tokens"),
        cached_tokens: n("cache_read_input_tokens"),
    })
}

/// The credential to sign with: `stored` (typed into the app), else `ANTHROPIC_API_KEY`, else
/// the access token of an `ant auth login` sign-in.
#[cfg(not(target_arch = "wasm32"))]
pub fn find_credential(stored: Option<&str>) -> Option<Credential> {
    if let Some(key) = stored.map(str::trim).filter(|k| !k.is_empty()) {
        return Some(Credential::ApiKey(key.to_string()));
    }
    if let Some(key) = std::env::var("ANTHROPIC_API_KEY").ok().filter(|k| !k.trim().is_empty()) {
        return Some(Credential::ApiKey(key.trim().to_string()));
    }
    let out = std::process::Command::new("ant").args(["auth", "print-credentials", "--access-token"]).output().ok()?;
    let token = String::from_utf8(out.stdout).ok()?.trim().to_string();
    (out.status.success() && !token.is_empty()).then_some(Credential::Bearer(token))
}

/// Send `body` to the Messages API at `endpoint` and read the answer. Blocks until it comes
/// (a long document can take a minute): call it off the interface's thread.
#[cfg(not(target_arch = "wasm32"))]
pub fn ask(endpoint: &str, credential: &Credential, body: &Value) -> Result<Answer, String> {
    // The operating system checks the certificate chain, as craft-update's agents do.
    let tls = ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build();
    let agent = ureq::Agent::config_builder()
        .tls_config(tls)
        .http_status_as_error(false)
        .timeout_global(Some(std::time::Duration::from_secs(600)))
        .user_agent(concat!("Mekuri/", env!("CARGO_PKG_VERSION")))
        .build()
        .new_agent();
    let url = format!("{}/v1/messages", endpoint.trim_end_matches('/'));
    let request =
        agent.post(&url).header("content-type", "application/json").header("anthropic-version", API_VERSION).header("anthropic-beta", FALLBACK_BETA);
    let request = match credential {
        Credential::ApiKey(k) => request.header("x-api-key", k),
        Credential::Bearer(t) => request.header("authorization", &format!("Bearer {t}")),
    };
    let mut response = request.send(body.to_string()).map_err(|e| format!("couldn't reach {endpoint}: {e}"))?;
    let status = response.status().as_u16();
    let text = response.body_mut().with_config().limit(64 * 1024 * 1024).read_to_string().map_err(|e| e.to_string())?;
    let value: Value = serde_json::from_str(&text).map_err(|_| format!("the answer couldn't be read (HTTP {status})"))?;
    if !(200..300).contains(&status) && value.get("error").is_none() {
        return Err(format!("HTTP {status}"));
    }
    parse_answer(&value)
}

/// The text of every page of `doc`, in order, for [`request_body`].
pub fn page_texts(doc: &crate::Document) -> Vec<String> {
    let mut r = pdfcraft_render::PageRenderer::new(doc.bytes.clone(), doc.config.clone());
    (0..doc.info.pages.len())
        .map(|page| {
            let out = r.render(pdfcraft_render::RenderRequest { page, kind: pdfcraft_render::RequestKind::Text, scale: 1.0, ..Default::default() });
            out.text.map(|t| t.plain_text()).unwrap_or_default()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_page_is_a_block_and_the_document_goes_only_with_the_first_question() {
        let pages = vec!["Intro".to_string(), String::new(), "Results".to_string()];
        let first = request_body(DEFAULT_MODEL, "paper.pdf", &pages, &[], "What is shown?").expect("body");
        let doc = &first["messages"][0]["content"][0];
        assert_eq!(doc["source"]["content"].as_array().map(Vec::len), Some(3));
        assert!(doc["source"]["content"][1]["text"].as_str().is_some_and(|t| !t.is_empty()), "an empty page keeps a block");
        assert_eq!(doc["citations"]["enabled"], true);
        let turn = Turn { question: "What is shown?".into(), content: json!([{ "type": "text", "text": "Results." }]) };
        let second = request_body(DEFAULT_MODEL, "paper.pdf", &pages, std::slice::from_ref(&turn), "And then?").expect("body");
        let messages = second["messages"].as_array().expect("messages");
        assert_eq!(messages.len(), 3);
        assert_eq!(messages[0]["content"][0], *doc, "the same document block, so its cache is used");
        assert_eq!(messages[1]["content"], turn.content, "the earlier answer goes back as it came");
        assert!(request_body(DEFAULT_MODEL, "x", &[String::new()], &[], "q").is_err(), "no text: nothing to ask about");
    }

    #[test]
    fn citations_name_the_page_they_quote() {
        let response = json!({
            "content": [
                { "type": "thinking", "thinking": "" },
                { "type": "text", "text": "The method works " },
                { "type": "text", "text": "on page three", "citations": [{ "type": "content_block_location", "cited_text": "It works.", "document_index": 0, "start_block_index": 2, "end_block_index": 3 }] }
            ],
            "stop_reason": "end_turn",
            "usage": { "input_tokens": 10, "cache_read_input_tokens": 90, "output_tokens": 5 }
        });
        let a = parse_answer(&response).expect("answer");
        assert_eq!(a.text(), "The method works on page three");
        assert_eq!(a.parts[1].citations, vec![Citation { page: 2, quote: "It works.".into() }]);
        assert!(a.stopped.is_none() && a.cached_tokens < a.input_tokens);
        let refused = parse_answer(&json!({ "content": [], "stop_reason": "refusal" })).expect("answer");
        assert_eq!(refused.stopped.as_deref(), Some("refusal"));
        assert!(parse_answer(&json!({ "type": "error", "error": { "type": "authentication_error", "message": "invalid x-api-key" } })).is_err());
    }

    /// A request goes out signed and versioned, and the answer is read back, against a local
    /// server that stands in for the API.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_question_is_sent_signed_and_its_answer_read() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().expect("accept");
            let mut seen = Vec::new();
            let mut buf = [0u8; 65536];
            // Read the headers and the body the length says.
            loop {
                let n = s.read(&mut buf).expect("read");
                seen.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&seen).to_string();
                if let Some(end) = text.find("\r\n\r\n") {
                    let length = text
                        .lines()
                        .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length: ").and_then(|v| v.trim().parse::<usize>().ok()));
                    if seen.len() >= end + 4 + length.unwrap_or(0) {
                        break;
                    }
                }
                if n == 0 {
                    break;
                }
            }
            let body = r#"{"content":[{"type":"text","text":"Yes.","citations":[{"type":"content_block_location","cited_text":"Results","start_block_index":0,"end_block_index":1}]}],"stop_reason":"end_turn","usage":{"input_tokens":3,"output_tokens":1}}"#;
            let reply = format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{body}", body.len());
            s.write_all(reply.as_bytes()).expect("write");
            String::from_utf8_lossy(&seen).to_string()
        });
        let body = request_body(DEFAULT_MODEL, "paper.pdf", &["Results".into()], &[], "Any results?").expect("body");
        let answer = ask(&format!("http://127.0.0.1:{port}"), &Credential::ApiKey("test-key".into()), &body).expect("answer");
        let request = server.join().expect("server").to_ascii_lowercase();
        assert!(request.starts_with("post /v1/messages"));
        assert!(request.contains("x-api-key: test-key") && request.contains(&format!("anthropic-version: {API_VERSION}")));
        assert_eq!(answer.parts[0].citations[0].page, 0);
    }
}
