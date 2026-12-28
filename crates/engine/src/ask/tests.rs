use std::io::{Read, Write};
use std::sync::{Arc, Mutex};

use serde_json::json;

use super::*;

/// A local server standing in for a provider: each request gets the reply `reply(path)` gives,
/// and every request (start line, headers and body) is kept.
struct Stand {
    endpoint: String,
    seen: Arc<Mutex<Vec<String>>>,
}

fn stand(requests: usize, reply: impl Fn(&str) -> String + Send + 'static) -> Stand {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let endpoint = format!("http://127.0.0.1:{}", listener.local_addr().expect("addr").port());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        for _ in 0..requests {
            let Ok((mut s, _)) = listener.accept() else { return };
            let mut got = Vec::new();
            let mut buf = [0u8; 65536];
            while let Ok(n) = s.read(&mut buf) {
                got.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&got).to_string();
                if let Some(end) = text.find("\r\n\r\n") {
                    let length = text
                        .lines()
                        .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length: ").and_then(|v| v.trim().parse::<usize>().ok()))
                        .unwrap_or(0);
                    if got.len() >= end + 4 + length {
                        break;
                    }
                }
                if n == 0 {
                    break;
                }
            }
            let text = String::from_utf8_lossy(&got).to_string();
            let path = text.split_whitespace().nth(1).unwrap_or("").to_string();
            let body = reply(&path);
            let _ =
                s.write_all(format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{body}", body.len()).as_bytes());
            if let Ok(mut l) = log.lock() {
                l.push(text);
            }
        }
    });
    Stand { endpoint, seen }
}

fn pages() -> Vec<String> {
    vec!["Introduction.".into(), "The method converges in ten steps.".into(), "Results: errors fell by half.".into()]
}

fn connection(provider: Provider, endpoint: &str, model: &str) -> Connection {
    Connection { provider, endpoint: endpoint.into(), model: model.into(), key: provider.needs_key().then(|| "test-key".into()) }
}

/// Each provider's answer quotes page 2; the request carries the question, the pages and the key
/// the way that provider takes them, and the quote comes back as a checked citation of page 2.
#[test]
fn every_provider_is_asked_its_own_way_and_its_citation_checked() {
    let cited = "It converges in ten steps [p. 2: \"converges in ten steps\"].";
    for provider in Provider::ALL {
        let reply = match provider {
            Provider::Anthropic => json!({
                "content": [{ "type": "text", "text": "It converges in ten steps.", "citations": [{ "type": "content_block_location", "cited_text": "converges in ten steps", "start_block_index": 1, "end_block_index": 2 }] }],
                "stop_reason": "end_turn", "usage": { "input_tokens": 40, "output_tokens": 8 }
            }),
            Provider::OpenAi => json!({ "choices": [{ "message": { "role": "assistant", "content": cited }, "finish_reason": "stop" }], "usage": { "prompt_tokens": 40, "completion_tokens": 8 } }),
            Provider::Google => json!({ "candidates": [{ "content": { "role": "model", "parts": [{ "text": cited }] }, "finishReason": "STOP" }], "usageMetadata": { "promptTokenCount": 40, "candidatesTokenCount": 8 } }),
            Provider::Ollama => json!({ "message": { "role": "assistant", "content": format!("<think>page two</think>{cited}") }, "done": true, "done_reason": "stop", "prompt_eval_count": 40, "eval_count": 8 }),
        }
        .to_string();
        let show = json!({ "model_info": { "qwen3.context_length": 40960 } }).to_string();
        let requests = if provider == Provider::Ollama { 2 } else { 1 };
        let s = stand(requests, move |path| if path == "/api/show" { show.clone() } else { reply.clone() });
        let conn = connection(provider, &s.endpoint, "some-model");
        let answer = ask(&conn, "paper.pdf", &pages(), &[], "How fast does it converge?").expect("answer");
        let cites: Vec<&Citation> = answer.parts.iter().flat_map(|p| &p.citations).collect();
        assert_eq!(cites.len(), 1, "{provider:?}: {answer:?}");
        assert!(cites[0].page == 1 && cites[0].verified, "{provider:?}: {cites:?}");
        assert!(answer.text().contains("converges in ten steps") && !answer.text().contains("[p."), "{provider:?}: {}", answer.text());
        assert!(!answer.text().contains("think"), "a local model's thinking is left out");
        let seen = s.seen.lock().expect("log").join("\n").to_ascii_lowercase();
        let (path, auth) = match provider {
            Provider::Anthropic => ("post /v1/messages", "x-api-key: test-key"),
            Provider::OpenAi => ("post /v1/chat/completions", "authorization: bearer test-key"),
            Provider::Google => ("post /v1beta/models/some-model:generatecontent", "x-goog-api-key: test-key"),
            Provider::Ollama => ("post /api/chat", "content-type: application/json"),
        };
        assert!(seen.contains(path) && seen.contains(auth), "{provider:?}: {seen}");
        assert!(seen.contains("how fast does it converge?") && seen.contains("errors fell by half"), "{provider:?}: the question and every page go");
        if provider == Provider::Ollama {
            assert!(seen.contains("num_ctx"), "Ollama is asked to read the whole of what is sent");
            assert!(!seen.contains("test-key"));
        }
    }
}

#[test]
fn a_provider_error_is_told_and_a_missing_key_is_asked_for() {
    let s = stand(1, |_| json!({ "error": { "message": "Incorrect API key provided", "type": "invalid_request_error" } }).to_string());
    let err = ask(&connection(Provider::OpenAi, &s.endpoint, "m"), "x", &pages(), &[], "q").expect_err("refused");
    assert!(err.contains("OpenAI") && err.contains("Incorrect API key"), "{err}");
    let keyless = Connection { key: None, ..connection(Provider::Google, "http://127.0.0.1:9", "m") };
    assert!(ask(&keyless, "x", &pages(), &[], "q").expect_err("no key").contains("GEMINI_API_KEY"));
    assert!(ask(&connection(Provider::Ollama, "http://127.0.0.1:9", ""), "x", &pages(), &[], "q").is_err(), "no model chosen");
}

#[test]
fn each_provider_lists_the_models_it_has() {
    let cases = [
        (Provider::Ollama, json!({ "models": [{ "name": "qwen3:30b" }, { "name": "gemma3:12b" }] }), vec!["gemma3:12b", "qwen3:30b"]),
        (Provider::Anthropic, json!({ "data": [{ "id": "claude-opus-5-5" }] }), vec!["claude-opus-5-5"]),
        (Provider::OpenAi, json!({ "data": [{ "id": "gpt-x" }, { "id": "text-embedding-3-small" }, { "id": "whisper-1" }] }), vec!["gpt-x"]),
        (
            Provider::Google,
            json!({ "models": [{ "name": "models/gemini-x", "supportedGenerationMethods": ["generateContent"] }, { "name": "models/embedding-001", "supportedGenerationMethods": ["embedContent"] }] }),
            vec!["gemini-x"],
        ),
    ];
    for (provider, reply, want) in cases {
        let body = reply.to_string();
        let s = stand(1, move |_| body.clone());
        assert_eq!(models(&connection(provider, &s.endpoint, "")).expect("models"), want, "{provider:?}");
    }
}

/// Follow-up questions: the earlier question and answer go back first, and the document only with
/// the first question.
#[test]
fn a_follow_up_sends_the_conversation_so_far() {
    let first = Answer {
        parts: vec![AnswerPart { text: "Ten steps.".into(), citations: Vec::new() }],
        content: Value::String("Ten steps [p. 2: \"ten steps\"].".into()),
        stopped: None,
        input_tokens: 0,
        output_tokens: 0,
        cached_tokens: 0,
        pages_read: None,
    };
    let history = [Turn { question: "How fast?".into(), answer: first }];
    let (_, body) = request(&connection(Provider::OpenAi, "http://x", "m"), "paper.pdf", &pages(), &history, "Why?").expect("body");
    let messages = body["messages"].as_array().expect("messages");
    assert_eq!(messages.iter().map(|m| m["role"].as_str().unwrap_or("")).collect::<Vec<_>>(), ["system", "user", "assistant", "user"]);
    assert!(messages[1]["content"].as_str().is_some_and(|c| c.contains("<page n=\"2\">") && c.ends_with("How fast?")));
    assert_eq!(messages[2]["content"], "Ten steps [p. 2: \"ten steps\"].");
    assert_eq!(messages[3]["content"], "Why?");
}

/// A document longer than the model reads: Anthropic's blocks are the chosen pages, and a
/// citation of a block names the page it holds.
#[test]
fn citations_of_chosen_pages_name_the_pages_they_came_from() {
    let mut long: Vec<String> = (0..40).map(|i| format!("Page {i} filler text. ").repeat(5000)).collect();
    long[30] = "The theorem is proved by induction.".into();
    let sent = prepare(&connection(Provider::OpenAi, "http://x", "m"), &long, "How is the theorem proved?", 0).expect("pages");
    assert!(sent.pages.len() < long.len() && sent.pages.contains(&30));
    let block = sent.pages.iter().position(|p| *p == 30).expect("sent") as u64;
    let reply = json!({ "content": [{ "type": "text", "text": "By induction.", "citations": [{ "cited_text": "proved by induction", "start_block_index": block }] }], "stop_reason": "end_turn" });
    let a = providers::answer(Provider::Anthropic, &reply, &sent).expect("answer");
    assert_eq!(a.parts[0].citations[0].page, 30);
    assert_eq!(a.pages_read.as_deref(), Some(sent.pages.as_slice()));
}
