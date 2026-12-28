//! Ask about this document: a question about the open document goes to a language model with the
//! document's text, page by page, and comes back answered with the pages it rests on.
//!
//! Four providers, each through its own API: Ollama, running models on this computer (nothing
//! leaves it), and Anthropic, OpenAI and Google, with the person's own key and billed to their
//! account. Off until the person turns it on; a cloud provider gets the document's text only when
//! a question is asked.
//!
//! Anthropic's citations come from its own citation feature. The others are asked to cite each
//! page they rely on with a short quote, and each quote is looked for in the page's text
//! ([`cite`]): a quote the page doesn't have is shown as unchecked. A document longer than the
//! model reads at once goes as the pages most about the question ([`pick`]).

use serde_json::Value;

mod cite;
pub mod keys;
mod pick;
mod providers;

pub use providers::ANTHROPIC_VERSION as API_VERSION;

/// Where questions go.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Provider {
    /// Models run by Ollama on this computer.
    Ollama,
    Anthropic,
    OpenAi,
    Google,
}

impl Provider {
    pub const ALL: [Provider; 4] = [Provider::Ollama, Provider::Anthropic, Provider::OpenAi, Provider::Google];

    /// A stable name for settings and the automation interface.
    pub fn id(self) -> &'static str {
        match self {
            Provider::Ollama => "ollama",
            Provider::Anthropic => "anthropic",
            Provider::OpenAi => "openai",
            Provider::Google => "google",
        }
    }

    pub fn from_id(id: &str) -> Option<Provider> {
        Provider::ALL.into_iter().find(|p| p.id() == id.trim().to_ascii_lowercase())
    }

    /// The name people know it by.
    pub fn name(self) -> &'static str {
        match self {
            Provider::Ollama => "Ollama",
            Provider::Anthropic => "Anthropic",
            Provider::OpenAi => "OpenAI",
            Provider::Google => "Google",
        }
    }

    pub fn default_endpoint(self) -> &'static str {
        match self {
            Provider::Ollama => "http://127.0.0.1:11434",
            Provider::Anthropic => "https://api.anthropic.com",
            Provider::OpenAi => "https://api.openai.com",
            Provider::Google => "https://generativelanguage.googleapis.com",
        }
    }

    /// Whether the model runs on this computer, so nothing is sent away.
    pub fn is_local(self) -> bool {
        self == Provider::Ollama
    }

    pub fn needs_key(self) -> bool {
        !self.is_local()
    }

    /// The environment variables a key is read from, in order.
    pub fn key_variables(self) -> &'static [&'static str] {
        match self {
            Provider::Ollama => &[],
            Provider::Anthropic => &["ANTHROPIC_API_KEY"],
            Provider::OpenAi => &["OPENAI_API_KEY"],
            Provider::Google => &["GEMINI_API_KEY", "GOOGLE_API_KEY"],
        }
    }

    /// The model used when none is chosen: only Anthropic's is named here; the others are picked
    /// from the provider's own list, which changes too often to name one.
    pub fn default_model(self) -> Option<&'static str> {
        (self == Provider::Anthropic).then_some("claude-opus-5-5")
    }

    /// How much of the document goes at once, in characters, before the pages are chosen.
    fn budget(self, context_tokens: usize) -> usize {
        match self {
            Provider::Anthropic => 3_000_000,
            Provider::Google => 2_000_000,
            Provider::OpenAi => 300_000,
            // Three characters a token, less room for the question and the answer.
            Provider::Ollama => context_tokens.saturating_sub(12_000).max(4_000) * 3,
        }
    }
}

/// Where and how a question is sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Connection {
    pub provider: Provider,
    pub endpoint: String,
    pub model: String,
    /// The API key (`Bearer <token>` for an `ant auth login` token); `None` for Ollama.
    pub key: Option<String>,
}

impl Connection {
    pub fn new(provider: Provider, model: &str) -> Self {
        Self { provider, endpoint: provider.default_endpoint().into(), model: model.into(), key: None }
    }
}

/// One earlier question and its answer.
#[derive(Clone, Debug, PartialEq)]
pub struct Turn {
    pub question: String,
    pub answer: Answer,
}

/// A passage the answer cites: the page (0-based), the text quoted from it, and whether that text
/// was found on the page.
#[derive(Clone, Debug, PartialEq)]
pub struct Citation {
    pub page: usize,
    pub quote: String,
    pub verified: bool,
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
    /// The answer as the provider returned it, to send back with the next question.
    pub content: Value,
    /// Why the answer ended, when not because it was complete: `max_tokens` (cut short) or
    /// `refusal` (declined).
    pub stopped: Option<String>,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cached_tokens: u64,
    /// When the document was too long to send whole: the pages that were sent (0-based).
    pub pages_read: Option<Vec<usize>>,
}

impl Answer {
    /// The answer as plain text, without its citations.
    pub fn text(&self) -> String {
        self.parts.iter().map(|p| p.text.as_str()).collect()
    }

    /// The answer as the model wrote it (citation marks included), for the next question.
    fn raw_text(&self) -> String {
        match &self.content {
            Value::String(s) => s.clone(),
            other => other.as_array().map(|blocks| blocks.iter().filter_map(|b| b.get("text").and_then(Value::as_str)).collect()).unwrap_or_default(),
        }
    }
}

/// What goes out: every page's text (by page index) and which pages are sent.
pub(crate) struct Sent {
    texts: Vec<String>,
    pages: Vec<usize>,
    /// The model's context length (Ollama), in tokens.
    context_tokens: usize,
}

/// The pages to send. Fails when the document has no text.
fn prepare(conn: &Connection, pages: &[String], question: &str, context_tokens: usize) -> Result<Sent, String> {
    if pages.iter().all(|p| p.trim().is_empty()) {
        return Err("the document has no text to ask about (a scan needs Recognize text first)".into());
    }
    let chosen = pick::pages_for(question, pages, conn.provider.budget(context_tokens));
    let pages_sent = chosen.unwrap_or_else(|| (0..pages.len()).collect());
    if pages_sent.is_empty() {
        return Err("no page of the document fits what this model reads at once".into());
    }
    Ok(Sent { texts: pages.to_vec(), pages: pages_sent, context_tokens })
}

/// The request [`ask`] would send (URL and body), for checking without a network.
pub fn request(conn: &Connection, title: &str, pages: &[String], history: &[Turn], question: &str) -> Result<(String, Value), String> {
    let sent = prepare(conn, pages, question, 32_768)?;
    let (url, _, body) = providers::request(conn, title, &sent, history, question);
    Ok((url, body))
}

/// The key to use for `provider`: `typed` (in the app), else the saved one, else the provider's
/// environment variable, else (Anthropic) the token of an `ant auth login` sign-in.
#[cfg(not(target_arch = "wasm32"))]
pub fn find_key(provider: Provider, typed: Option<&str>) -> Option<String> {
    if !provider.needs_key() {
        return None;
    }
    if let Some(k) = typed.map(str::trim).filter(|k| !k.is_empty()) {
        return Some(k.to_string());
    }
    if let Some(k) = keys::saved(provider).or_else(|| keys::from_environment(provider)) {
        return Some(k);
    }
    if provider == Provider::Anthropic {
        let out = std::process::Command::new("ant").args(["auth", "print-credentials", "--access-token"]).output().ok()?;
        let token = String::from_utf8(out.stdout).ok()?.trim().to_string();
        return (out.status.success() && !token.is_empty()).then(|| format!("Bearer {token}"));
    }
    None
}

#[cfg(not(target_arch = "wasm32"))]
fn agent() -> ureq::Agent {
    // The operating system checks the certificate chain, as craft-update's agents do.
    let tls = ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .http_status_as_error(false)
        .timeout_global(Some(std::time::Duration::from_secs(900)))
        .user_agent(concat!("Mekuri/", env!("CARGO_PKG_VERSION")))
        .build()
        .new_agent()
}

#[cfg(not(target_arch = "wasm32"))]
fn read(provider: Provider, endpoint: &str, response: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<Value, String> {
    let mut response = response.map_err(|e| match (provider, &e) {
        (Provider::Ollama, ureq::Error::Io(_) | ureq::Error::ConnectionFailed | ureq::Error::HostNotFound) => {
            format!("Ollama isn't running at {endpoint}. Open the Ollama app (or install it from ollama.com) and try again.")
        }
        (Provider::Ollama, _) => format!("couldn't reach Ollama at {endpoint}: {e}"),
        _ => format!("couldn't reach {}: {e}", provider.name()),
    })?;
    let status = response.status().as_u16();
    let text = response.body_mut().with_config().limit(64 * 1024 * 1024).read_to_string().map_err(|e| e.to_string())?;
    let value: Value = serde_json::from_str(&text).map_err(|_| format!("{} answered something that isn't JSON (HTTP {status})", provider.name()))?;
    if !(200..300).contains(&status) && providers::error_in(provider, &value).is_none() {
        return Err(format!("{}: HTTP {status}", provider.name()));
    }
    Ok(value)
}

/// How many tokens the Ollama model reads at once, from its own description.
#[cfg(not(target_arch = "wasm32"))]
fn ollama_context(conn: &Connection) -> usize {
    let url = format!("{}/api/show", conn.endpoint.trim_end_matches('/'));
    let body = serde_json::json!({ "model": conn.model }).to_string();
    let shown = read(conn.provider, &conn.endpoint, agent().post(&url).header("content-type", "application/json").send(body));
    shown
        .ok()
        .and_then(|v| {
            v.get("model_info")
                .and_then(Value::as_object)
                .and_then(|m| m.iter().find(|(k, _)| k.ends_with(".context_length")).and_then(|(_, n)| n.as_u64()))
        })
        .map_or(8192, |n| n as usize)
}

/// Ask `question` about the document whose pages' text is `pages` and wait for the answer (a
/// minute or more for a long document or a local model): call it off the interface's thread.
#[cfg(not(target_arch = "wasm32"))]
pub fn ask(conn: &Connection, title: &str, pages: &[String], history: &[Turn], question: &str) -> Result<Answer, String> {
    if conn.model.trim().is_empty() {
        return Err("choose a model first".into());
    }
    if conn.provider.needs_key() && conn.key.as_deref().is_none_or(|k| k.trim().is_empty()) {
        return Err(format!(
            "no {} API key: add one in the panel's settings or set {}",
            conn.provider.name(),
            conn.provider.key_variables().join(" or ")
        ));
    }
    let context = if conn.provider == Provider::Ollama { ollama_context(conn) } else { 0 };
    let sent = prepare(conn, pages, question, context)?;
    let (url, headers, body) = providers::request(conn, title, &sent, history, question);
    let mut request = agent().post(&url).header("content-type", "application/json");
    for (k, v) in &headers {
        request = request.header(k.as_str(), v.as_str());
    }
    let value = read(conn.provider, &conn.endpoint, request.send(body.to_string()))?;
    providers::answer(conn.provider, &value, &sent)
}

/// The models `conn`'s provider offers (for Ollama, those installed on this computer).
#[cfg(not(target_arch = "wasm32"))]
pub fn models(conn: &Connection) -> Result<Vec<String>, String> {
    if conn.provider.needs_key() && conn.key.as_deref().is_none_or(|k| k.trim().is_empty()) {
        return Err(format!("no {} API key", conn.provider.name()));
    }
    let (url, headers) = providers::models_request(conn);
    let mut request = agent().get(&url);
    for (k, v) in &headers {
        request = request.header(k.as_str(), v.as_str());
    }
    let value = read(conn.provider, &conn.endpoint, request.call())?;
    providers::models_in(conn.provider, &value)
}

/// The text of every page of `doc`, in order.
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
mod tests;
