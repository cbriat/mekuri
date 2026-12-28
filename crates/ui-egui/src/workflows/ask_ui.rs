//! View ▸ Side panels ▸ Ask about this document: questions about the open document, answered by
//! Claude from the document's text, each answer with buttons for the pages it cites.
//!
//! Off until turned on here: the panel says what is sent where before anything is, and nothing
//! leaves the computer until a question is asked. The answer comes on a thread of its own.

use std::collections::HashMap;
use std::sync::mpsc;

use pdfcraft_engine::DocId;
use pdfcraft_engine::ask::{self, Answer, Turn};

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

pub(crate) struct AskState {
    /// Turned on in the panel (kept in the preferences).
    pub enabled: bool,
    pub model: String,
    /// An API key typed into the panel, for this run only; the key itself is never saved.
    pub key: String,
    pub question: String,
    pub conversations: HashMap<DocId, Conversation>,
    pub error: Option<String>,
    job: Option<Job>,
}

impl Default for AskState {
    fn default() -> Self {
        Self {
            enabled: false,
            model: ask::DEFAULT_MODEL.into(),
            key: String::new(),
            question: String::new(),
            conversations: HashMap::new(),
            error: None,
            job: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum PanelAction {
    Enable,
    Ask,
    GoTo(usize),
    Clear,
}

/// The panel. `pages` is the document's page count.
pub(crate) fn panel(ui: &mut egui::Ui, t: &Tokens, state: &mut AskState, id: DocId, pages: usize) -> Option<PanelAction> {
    let mut action = None;
    if !state.enabled {
        ui.label(tl!("Ask questions about this document and get answers that point to the pages they come from."));
        ui.add_space(6.0);
        ui.label(
            egui::RichText::new(tl!(
                "When you ask, the document's text and your question are sent to Anthropic, whose Claude model answers. It uses your own API key (or an ant auth login sign-in) and is billed to your Anthropic account. Nothing is sent until you ask."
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
    egui::CollapsingHeader::new(tl!("Settings")).id_salt("ask-settings").show(ui, |ui| {
        ui.horizontal(|ui| {
            let label = ui.label(tl!("Model"));
            ui.add(egui::TextEdit::singleline(&mut state.model).desired_width(180.0)).labelled_by(label.id);
        });
        ui.horizontal(|ui| {
            let label = ui.label(tl!("API key"));
            ui.add(egui::TextEdit::singleline(&mut state.key).password(true).desired_width(180.0).hint_text(tl!("from the environment")))
                .labelled_by(label.id);
        });
        ui.label(
            egui::RichText::new(tl!(
                "Without a key here, ANTHROPIC_API_KEY or an ant auth login sign-in is used. A key typed here is kept only until Mekuri quits."
            ))
            .small()
            .color(t.text_faint),
        );
    });
    ui.add_space(6.0);
    let conversation = state.conversations.get(&id);
    egui::ScrollArea::vertical().max_height(ui.available_height() - 120.0).stick_to_bottom(true).show(ui, |ui| {
        for (question, answer) in conversation.map(|c| c.turns.as_slice()).unwrap_or_default() {
            ui.label(egui::RichText::new(question).font(theme::semibold(13.0)));
            ui.add_space(2.0);
            for part in &answer.parts {
                ui.label(&part.text);
                if !part.citations.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        for c in &part.citations {
                            let label = crate::i18n::fmt(tl!("Page {n}"), &[("n", &(c.page + 1).to_string())]);
                            if ui.small_button(label).on_hover_text(&c.quote).clicked() && c.page < pages {
                                action = Some(PanelAction::GoTo(c.page));
                            }
                        }
                    });
                }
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
                tl!("{input} tokens read ({cached} from cache), {output} written"),
                &[
                    ("input", &answer.input_tokens.to_string()),
                    ("cached", &answer.cached_tokens.to_string()),
                    ("output", &answer.output_tokens.to_string()),
                ],
            );
            ui.label(egui::RichText::new(usage).small().color(t.text_faint));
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
        }
    }

    fn start_asking(&mut self, id: DocId) {
        let question = self.ask.question.trim().trim_end_matches('\n').to_string();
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
            .map(|c| c.turns.iter().map(|(q, a)| Turn { question: q.clone(), content: a.content.clone() }).collect())
            .unwrap_or_default();
        let pages = ask::page_texts(doc);
        let model = if self.ask.model.trim().is_empty() { ask::DEFAULT_MODEL.to_string() } else { self.ask.model.trim().to_string() };
        let body = match ask::request_body(&model, &doc.name, &pages, &history, &question) {
            Ok(b) => b,
            Err(e) => {
                self.ask.error = Some(e);
                return;
            }
        };
        #[cfg(not(target_arch = "wasm32"))]
        {
            let stored = (!self.ask.key.trim().is_empty()).then(|| self.ask.key.clone());
            let endpoint = self.ask_endpoint.clone().unwrap_or_else(|| ask::DEFAULT_ENDPOINT.to_string());
            let (sender, receiver) = mpsc::channel();
            let ctx = self.ctx.clone();
            std::thread::spawn(move || {
                let result = match ask::find_credential(stored.as_deref()) {
                    Some(credential) => ask::ask(&endpoint, &credential, &body),
                    None => Err("no API key: type one in Settings, set ANTHROPIC_API_KEY, or sign in with ant auth login".to_string()),
                };
                let _ = sender.send(result);
                if let Some(ctx) = ctx {
                    ctx.request_repaint();
                }
            });
            self.ask.job = Some(Job { doc: id, question, receiver });
            self.ask.question.clear();
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = body;
            self.ask.error = Some(tl!("Asking isn't available in the browser").into());
        }
    }

    /// Take an answer that has come.
    pub(crate) fn poll_ask(&mut self) {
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
