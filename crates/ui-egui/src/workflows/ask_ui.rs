//! View ▸ Side panels ▸ Ask about this document: questions about the open document, answered by a
//! language model from the document's text, each answer with buttons for the pages it cites.
//!
//! Off until turned on here. The provider is chosen in the panel: Ollama on this computer (the
//! default; nothing leaves it), or Anthropic, OpenAI or Google with the person's own key. The
//! panel says where the text goes before anything is sent; answers and model lists come on
//! threads of their own.

use std::collections::HashMap;
use std::sync::mpsc;

use pdfcraft_engine::DocId;
use pdfcraft_engine::ask::{self, Answer, Connection, Provider, Turn};

use crate::PdfCraftApp;
use crate::theme::{self, Tokens};

/// One document's questions and answers so far.
#[derive(Default)]
pub(crate) struct Conversation {
    pub turns: Vec<(String, Answer)>,
}

struct Job {
    doc: DocId,
    question: String,
    receiver: mpsc::Receiver<Result<Answer, String>>,
}

struct ModelsJob {
    provider: Provider,
    receiver: mpsc::Receiver<Result<Vec<String>, String>>,
}

pub(crate) struct AskState {
    /// Turned on in the panel (kept in the preferences).
    pub enabled: bool,
    pub provider: Provider,
    /// The model chosen for each provider (kept in the preferences).
    pub models: HashMap<Provider, String>,
    /// The models each provider offered when last asked.
    pub offered: HashMap<Provider, Vec<String>>,
    /// Ollama's address, when not the usual one on this computer.
    pub ollama_address: String,
    /// A key typed into the panel for the current provider (memory only, unless saved).
    pub key: String,
    pub question: String,
    pub conversations: HashMap<DocId, Conversation>,
    pub error: Option<String>,
    pub note: Option<String>,
    job: Option<Job>,
    models_job: Option<ModelsJob>,
}

impl Default for AskState {
    fn default() -> Self {
        Self {
            enabled: false,
            provider: Provider::Ollama,
            models: Provider::ALL.iter().filter_map(|p| p.default_model().map(|m| (*p, m.to_string()))).collect(),
            offered: HashMap::new(),
            ollama_address: Provider::Ollama.default_endpoint().into(),
            key: String::new(),
            question: String::new(),
            conversations: HashMap::new(),
            error: None,
            note: None,
            job: None,
            models_job: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum PanelAction {
    Enable,
    Ask,
    GoTo(usize),
    Clear,
    RefreshModels,
    SaveKey,
    ForgetKey,
}

/// Where the provider's text goes, said before anything is sent.
fn where_it_goes(provider: Provider) -> &'static str {
    match provider {
        Provider::Ollama => "Ollama runs the model on this computer: the document's text and your questions don't leave it.",
        Provider::Anthropic => {
            "The document's text and your questions are sent to Anthropic when you ask, with your API key, and billed to your Anthropic account."
        }
        Provider::OpenAi => {
            "The document's text and your questions are sent to OpenAI when you ask, with your API key, and billed to your OpenAI account."
        }
        Provider::Google => {
            "The document's text and your questions are sent to Google when you ask, with your API key, and billed to your Google account."
        }
    }
}

fn provider_label(p: Provider) -> String {
    if p.is_local() { tl!("Ollama (on this computer)").to_string() } else { p.name().to_string() }
}

fn settings(ui: &mut egui::Ui, t: &Tokens, state: &mut AskState, action: &mut Option<PanelAction>) {
    let provider_before = state.provider;
    ui.horizontal(|ui| {
        let label = ui.label(tl!("Provider"));
        craft_ui::ComboBox::from_id_salt("ask-provider")
            .selected_text(provider_label(state.provider))
            .show_ui(ui, |ui| {
                for p in Provider::ALL {
                    ui.selectable_value(&mut state.provider, p, provider_label(p));
                }
            })
            .response
            .labelled_by(label.id);
    });
    if state.provider != provider_before {
        state.key.clear();
        state.error = None;
        state.note = None;
    }
    let provider = state.provider;
    let offered = state.offered.get(&provider).cloned().unwrap_or_default();
    let busy = state.models_job.is_some();
    let model = state.models.entry(provider).or_default();
    ui.horizontal(|ui| {
        let label = ui.label(tl!("Model"));
        let width = (ui.available_width() - 8.0).max(80.0);
        if offered.is_empty() {
            ui.add(egui::TextEdit::singleline(model).desired_width(width).hint_text(tl!("model name"))).labelled_by(label.id);
        } else {
            craft_ui::ComboBox::from_id_salt("ask-model")
                .selected_text(if model.is_empty() { tl!("Choose a model").to_string() } else { model.clone() })
                .width(width)
                .show_ui(ui, |ui| {
                    for m in &offered {
                        ui.selectable_value(model, m.clone(), m);
                    }
                })
                .response
                .labelled_by(label.id);
        }
    });
    ui.horizontal(|ui| {
        if ui.add_enabled(!busy, egui::Button::new(tl!("List models"))).clicked() {
            *action = Some(PanelAction::RefreshModels);
        }
        if busy {
            ui.spinner();
        }
    });
    if provider.is_local() {
        ui.horizontal(|ui| {
            let label = ui.label(tl!("Address"));
            ui.add(egui::TextEdit::singleline(&mut state.ollama_address).desired_width((ui.available_width() - 8.0).max(80.0))).labelled_by(label.id);
        });
        ui.add(
            egui::Label::new(
                egui::RichText::new(tl!(
                    "Install Ollama from ollama.com and download a model with it (in Terminal: ollama pull and the model's name)."
                ))
                .small()
                .color(t.text_faint),
            )
            .wrap(),
        );
    } else {
        ui.horizontal(|ui| {
            let label = ui.label(tl!("API key"));
            ui.add(
                egui::TextEdit::singleline(&mut state.key)
                    .password(true)
                    .desired_width((ui.available_width() - 8.0).max(80.0))
                    .hint_text(tl!("not shown")),
            )
            .labelled_by(label.id);
        });
        if cfg!(target_os = "macos") && ui.add_enabled(!state.key.trim().is_empty(), egui::Button::new(tl!("Save in Keychain"))).clicked() {
            *action = Some(PanelAction::SaveKey);
        }
        let saved = ask::keys::saved(provider).is_some();
        let from_env = ask::keys::from_environment(provider).is_some();
        let status = if !state.key.trim().is_empty() {
            tl!("The key typed here is used, until Mekuri quits unless you save it.").to_string()
        } else if saved {
            tl!("A key saved in the Keychain is used.").to_string()
        } else if from_env {
            crate::i18n::fmt(tl!("The key in {var} is used."), &[("var", provider.key_variables().first().copied().unwrap_or(""))])
        } else {
            crate::i18n::fmt(tl!("No key yet: type one here, or set {var}."), &[("var", &provider.key_variables().join(" or "))])
        };
        ui.add(egui::Label::new(egui::RichText::new(status).small().color(t.text_faint)).wrap());
        if saved && ui.small_button(tl!("Forget saved key")).clicked() {
            *action = Some(PanelAction::ForgetKey);
        }
    }
    ui.add(egui::Label::new(egui::RichText::new(tl!(where_it_goes(provider))).small().color(t.text_muted)).wrap());
}

fn citation_buttons(ui: &mut egui::Ui, citations: &[ask::Citation], pages: usize, action: &mut Option<PanelAction>) {
    ui.horizontal_wrapped(|ui| {
        for c in citations {
            let n = (c.page + 1).to_string();
            let (label, hover) = if c.verified {
                (crate::i18n::fmt(tl!("Page {n}"), &[("n", &n)]), c.quote.clone())
            } else if c.quote.is_empty() {
                (crate::i18n::fmt(tl!("Page {n}"), &[("n", &n)]), tl!("Cited without a quote to check").to_string())
            } else {
                (
                    crate::i18n::fmt(tl!("Page {n} (unchecked)"), &[("n", &n)]),
                    crate::i18n::fmt(tl!("This quote isn't on the page: {quote}"), &[("quote", &c.quote)]),
                )
            };
            if ui.small_button(label).on_hover_text(hover).clicked() && c.page < pages {
                *action = Some(PanelAction::GoTo(c.page));
            }
        }
    });
}

fn answer_view(ui: &mut egui::Ui, t: &Tokens, answer: &Answer, pages: usize, action: &mut Option<PanelAction>) {
    for part in &answer.parts {
        if !part.text.trim().is_empty() {
            ui.label(part.text.trim());
        }
        if !part.citations.is_empty() {
            citation_buttons(ui, &part.citations, pages, action);
        }
    }
    if let Some(read) = &answer.pages_read {
        let list = read.iter().map(|p| (p + 1).to_string()).collect::<Vec<_>>().join(", ");
        ui.label(
            egui::RichText::new(crate::i18n::fmt(
                tl!("The document is longer than this model reads at once: only pages {pages} were sent."),
                &[("pages", &list)],
            ))
            .small()
            .color(t.text_muted),
        );
    }
    match answer.stopped.as_deref() {
        Some("refusal") => {
            ui.label(egui::RichText::new(tl!("The model declined to answer this question.")).color(t.text_muted));
        }
        Some("max_tokens") => {
            ui.label(egui::RichText::new(tl!("The answer was cut short.")).color(t.text_muted));
        }
        _ => {}
    }
    let usage = crate::i18n::fmt(
        tl!("{input} tokens read, {output} written"),
        &[("input", &answer.input_tokens.to_string()), ("output", &answer.output_tokens.to_string())],
    );
    ui.label(egui::RichText::new(usage).small().color(t.text_faint));
}

/// The panel. `pages` is the document's page count.
pub(crate) fn panel(ui: &mut egui::Ui, t: &Tokens, state: &mut AskState, id: DocId, pages: usize) -> Option<PanelAction> {
    let mut action = None;
    if !state.enabled {
        ui.label(tl!("Ask questions about this document and get answers that point to the pages they come from."));
        ui.add_space(6.0);
        ui.label(
            egui::RichText::new(tl!(
                "Answers come from a language model: Ollama on this computer, or Anthropic, OpenAI or Google with your own API key. You choose which after turning this on, and nothing is sent until you ask."
            ))
            .small()
            .color(t.text_muted),
        );
        ui.add_space(8.0);
        if ui.button(tl!("Turn on")).clicked() {
            action = Some(PanelAction::Enable);
        }
        return action;
    }
    egui::CollapsingHeader::new(tl!("Settings")).id_salt("ask-settings").default_open(true).show(ui, |ui| settings(ui, t, state, &mut action));
    if let Some(note) = &state.note {
        ui.add(egui::Label::new(egui::RichText::new(note).small().color(t.text_muted)).wrap());
    }
    ui.add_space(6.0);
    let conversation = state.conversations.get(&id);
    egui::ScrollArea::vertical().max_height((ui.available_height() - 120.0).max(80.0)).stick_to_bottom(true).show(ui, |ui| {
        for (question, answer) in conversation.map(|c| c.turns.as_slice()).unwrap_or_default() {
            ui.label(egui::RichText::new(question).font(theme::semibold(13.0)));
            ui.add_space(2.0);
            answer_view(ui, t, answer, pages, &mut action);
            ui.separator();
        }
        if let Some(e) = &state.error {
            ui.label(crate::i18n::fmt(tl!("Couldn't get an answer: {e}"), &[("e", e)]));
        }
    });
    let busy = state.job.is_some();
    if busy {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(tl!("Reading the document…"));
        });
    }
    let field = ui.add_enabled(
        !busy,
        egui::TextEdit::multiline(&mut state.question)
            .desired_rows(2)
            .desired_width(f32::INFINITY)
            .hint_text(tl!("Ask a question about this document")),
    );
    let field = field.accessible_name(tl!("Question"));
    let enter = field.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);
    ui.horizontal(|ui| {
        if ui.add_enabled(!busy && !state.question.trim().is_empty(), egui::Button::new(tl!("Ask"))).clicked() || (enter && !busy) {
            action = Some(PanelAction::Ask);
        }
        if conversation.is_some_and(|c| !c.turns.is_empty()) && ui.add_enabled(!busy, egui::Button::new(tl!("New conversation"))).clicked() {
            action = Some(PanelAction::Clear);
        }
    });
    action
}

impl PdfCraftApp {
    /// Whether a question is waiting for its answer.
    pub fn asking(&self) -> bool {
        self.ask.job.is_some()
    }

    /// The API key Ask signs with, as if typed into its settings (tests, automation).
    pub fn set_ask_key(&mut self, key: &str) {
        self.ask.key = key.to_string();
    }

    /// The provider and model Ask uses (tests, automation).
    pub fn set_ask_provider(&mut self, provider: Provider, model: &str) {
        self.ask.provider = provider;
        self.ask.models.insert(provider, model.to_string());
    }

    /// Where the current provider is reached: its usual address, Ollama's from the settings, or the
    /// tests' stand-in.
    fn ask_connection(&self) -> Connection {
        let provider = self.ask.provider;
        let mut conn = Connection::new(provider, self.ask.models.get(&provider).map(|m| m.trim()).unwrap_or(""));
        if provider.is_local() && !self.ask.ollama_address.trim().is_empty() {
            conn.endpoint = self.ask.ollama_address.trim().to_string();
        }
        if let Some(e) = &self.ask_endpoint {
            conn.endpoint = e.clone();
        }
        conn
    }

    pub(crate) fn ask_action(&mut self, index: usize, action: PanelAction) {
        let Some(id) = self.views.get(index).map(|v| v.id) else { return };
        match action {
            PanelAction::Enable => self.ask.enabled = true,
            PanelAction::GoTo(page) => self.views[index].go_to_page(page),
            PanelAction::Clear => {
                self.ask.conversations.remove(&id);
                self.ask.error = None;
            }
            PanelAction::Ask => self.start_asking(id),
            PanelAction::RefreshModels => self.list_models(),
            PanelAction::SaveKey => {
                let provider = self.ask.provider;
                self.ask.note = Some(match ask::keys::save(provider, &self.ask.key) {
                    Ok(()) => {
                        self.ask.key.clear();
                        crate::i18n::fmt(tl!("The {provider} key is saved in the Keychain."), &[("provider", provider.name())])
                    }
                    Err(e) => crate::i18n::fmt(tl!("Couldn't save the key: {e}"), &[("e", &e)]),
                });
            }
            PanelAction::ForgetKey => {
                ask::keys::forget(self.ask.provider);
                self.ask.note = Some(tl!("The saved key is forgotten.").into());
            }
        }
    }

    fn list_models(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut conn = self.ask_connection();
            conn.key = ask::find_key(conn.provider, Some(&self.ask.key));
            let (sender, receiver) = mpsc::channel();
            let ctx = self.ctx.clone();
            std::thread::spawn(move || {
                let _ = sender.send(ask::models(&conn));
                if let Some(ctx) = ctx {
                    ctx.request_repaint();
                }
            });
            self.ask.models_job = Some(ModelsJob { provider: self.ask.provider, receiver });
        }
    }

    fn start_asking(&mut self, id: DocId) {
        let question = self.ask.question.trim().to_string();
        if question.is_empty() || self.ask.job.is_some() {
            return;
        }
        self.ask.error = None;
        let Some(doc) = self.session.get(id) else { return };
        if let Err(e) = doc.check_copying() {
            self.ask.error = Some(e.to_string());
            return;
        }
        let history: Vec<Turn> = self
            .ask
            .conversations
            .get(&id)
            .map(|c| c.turns.iter().map(|(q, a)| Turn { question: q.clone(), answer: a.clone() }).collect())
            .unwrap_or_default();
        let pages = ask::page_texts(doc);
        let title = doc.name.clone();
        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut conn = self.ask_connection();
            conn.key = ask::find_key(conn.provider, Some(&self.ask.key));
            let (sender, receiver) = mpsc::channel();
            let ctx = self.ctx.clone();
            let asked = question.clone();
            std::thread::spawn(move || {
                let _ = sender.send(ask::ask(&conn, &title, &pages, &history, &asked));
                if let Some(ctx) = ctx {
                    ctx.request_repaint();
                }
            });
            self.ask.job = Some(Job { doc: id, question, receiver });
            self.ask.question.clear();
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (pages, title, history);
            self.ask.error = Some(tl!("Asking isn't available in the browser").into());
        }
    }

    fn take_models(&mut self) {
        let Some(job) = &self.ask.models_job else { return };
        let result = match job.receiver.try_recv() {
            Ok(r) => r,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err(tl!("the request stopped unexpectedly").into()),
        };
        let provider = job.provider;
        self.ask.models_job = None;
        match result {
            Ok(list) if list.is_empty() => self.ask.note = Some(tl!("No models are available yet.").into()),
            Ok(list) => {
                let chosen = self.ask.models.entry(provider).or_default();
                if !list.contains(chosen) {
                    *chosen = list.first().cloned().unwrap_or_default();
                }
                self.ask.offered.insert(provider, list);
                self.ask.note = None;
            }
            Err(e) => self.ask.note = Some(e),
        }
    }

    /// Take an answer or a list of models that has come.
    pub(crate) fn poll_ask(&mut self) {
        self.take_models();
        let Some(job) = &self.ask.job else { return };
        let result = match job.receiver.try_recv() {
            Ok(r) => r,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err(tl!("the request stopped unexpectedly").into()),
        };
        let Some(job) = self.ask.job.take() else { return };
        match result {
            Ok(answer) => self.ask.conversations.entry(job.doc).or_default().turns.push((job.question, answer)),
            Err(e) => {
                self.ask.error = Some(e);
                // The question stays to be asked again.
                self.ask.question = job.question;
            }
        }
    }
}
