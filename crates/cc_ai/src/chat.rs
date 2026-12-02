//! The conversation. The network call runs on a worker thread, one request per round; the tool calls
//! the model asks for run on the caller's thread (the one that owns the [`Session`]) in [`Chat::poll`],
//! which the app calls every frame. A round that fails, times out or is stopped ends the turn at once.

use crate::provider::{self, Call, Outcome, Reply, Settings, Turn};
use crate::tools;
use cc_engine::Session;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Instant;

/// Most requests one message may take.
const MAX_ROUNDS: usize = 30;
/// A call repeated this many times with the same arguments, failing every time, ends the turn.
const IDENTICAL_FAILURES: u8 = 3;

/// What happened, for the window to show.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// What the model said (a step of the work, or the final answer).
    Assistant(String),
    /// A tool ran: its name, a short detail and whether it worked.
    Tool { name: String, detail: String, ok: bool },
    /// The turn ended without a failure.
    Done,
    /// The turn ended with an error.
    Failed(String),
}

type Answer = (u64, Result<Reply, String>);

/// A conversation with the model.
#[derive(Default)]
pub struct Chat {
    turns: Vec<Turn>,
    settings: Option<Settings>,
    repaint: Option<Arc<dyn Fn() + Send + Sync>>,
    waiting: Option<Receiver<Answer>>,
    /// Tells a late answer of a stopped request from the current one.
    generation: u64,
    rounds: usize,
    failures: HashMap<String, u8>,
    since: Option<Instant>,
}

impl Chat {
    /// A request is out, or tools are about to run.
    pub fn busy(&self) -> bool {
        self.waiting.is_some()
    }

    /// Seconds since the current message was sent, while busy.
    pub fn elapsed(&self) -> Option<u64> {
        self.waiting.as_ref().and(self.since).map(|t| t.elapsed().as_secs())
    }

    /// Forget the conversation.
    pub fn reset(&mut self) {
        self.stop();
        self.turns.clear();
    }

    /// Give up on the current request; its late answer is ignored.
    pub fn stop(&mut self) {
        self.generation += 1;
        self.waiting = None;
        self.since = None;
        // A call left without its result would make the next request invalid.
        if matches!(self.turns.last(), Some(Turn::Assistant { calls, .. }) if !calls.is_empty()) {
            self.turns.pop();
        }
    }

    /// Send a message: the settings are checked first, so a missing key is told at once.
    pub fn send(
        &mut self,
        prompt: &str,
        settings: &Settings,
        repaint: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<(), String> {
        settings.check()?;
        if self.busy() {
            return Err("still working on the last message".into());
        }
        self.settings = Some(settings.clone());
        self.repaint = Some(repaint);
        self.rounds = 0;
        self.failures.clear();
        self.since = Some(Instant::now());
        self.turns.push(Turn::User(prompt.to_string()));
        self.request();
        Ok(())
    }

    fn request(&mut self) {
        let (Some(settings), Some(repaint)) = (self.settings.clone(), self.repaint.clone()) else { return };
        self.rounds += 1;
        self.generation += 1;
        let generation = self.generation;
        let turns = self.turns.clone();
        let (tx, rx) = channel();
        let started = std::thread::Builder::new().name("ai-request".into()).spawn(move || {
            let request = provider::request(&settings, tools::SYSTEM, &turns, &tools::specs());
            let answer = provider::send(&settings, &request).and_then(|v| provider::parse_reply(settings.provider, &v));
            let _ = tx.send((generation, answer));
            repaint();
        });
        match started {
            Ok(_) => self.waiting = Some(rx),
            Err(e) => {
                let (tx, rx) = channel();
                let _ = tx.send((generation, Err(format!("could not start the request: {e}"))));
                self.waiting = Some(rx);
            }
        }
    }

    /// Take an answer that arrived and run the tools it asked for; call every frame.
    pub fn poll(&mut self, session: &mut Session) -> Vec<Event> {
        let Some(rx) = &self.waiting else { return Vec::new() };
        let (generation, answer) = match rx.try_recv() {
            Ok(answer) => answer,
            Err(TryRecvError::Empty) => return Vec::new(),
            Err(TryRecvError::Disconnected) => (self.generation, Err("the request ended without an answer".into())),
        };
        if generation != self.generation {
            return Vec::new();
        }
        self.waiting = None;
        let reply = match answer {
            Ok(reply) => reply,
            Err(e) => {
                self.since = None;
                return vec![Event::Failed(e)];
            }
        };
        let mut events = Vec::new();
        if !reply.text.trim().is_empty() {
            events.push(Event::Assistant(reply.text.clone()));
        }
        if reply.calls.is_empty() {
            self.turns.push(Turn::Assistant { text: reply.text, calls: Vec::new() });
            self.since = None;
            events.push(Event::Done);
            return events;
        }
        let results: Vec<Outcome> = reply.calls.iter().map(|c| self.run(session, c, &mut events)).collect();
        self.turns.push(Turn::Assistant { text: reply.text, calls: reply.calls });
        self.turns.push(Turn::Results(results));
        if let Some(stuck) = self.stuck() {
            self.since = None;
            events.push(Event::Failed(stuck));
        } else if self.rounds >= MAX_ROUNDS {
            self.since = None;
            events.push(Event::Failed(format!(
                "stopped after {MAX_ROUNDS} rounds without finishing; the changes made stay and can be undone. \
                 Ask for the rest in a new message."
            )));
        } else {
            self.request();
        }
        events
    }

    fn run(&mut self, session: &mut Session, call: &Call, events: &mut Vec<Event>) -> Outcome {
        let result = tools::execute(session, &call.name, &call.args);
        let (text, failed) = match result {
            Ok(text) => (text, false),
            Err(text) => (text, true),
        };
        let target = call.args.get("name").and_then(|v| v.as_str()).unwrap_or_default();
        let detail = if target.is_empty() { call.name.clone() } else { format!("{}: {target}", call.name) };
        events.push(Event::Tool { name: call.name.clone(), detail, ok: !failed });
        let signature = format!("{}|{}", call.name, call.args);
        if failed {
            *self.failures.entry(signature).or_insert(0) += 1;
        } else {
            self.failures.remove(&signature);
        }
        Outcome { call: call.clone(), text, failed }
    }

    fn stuck(&self) -> Option<String> {
        self.failures.iter().find(|(_, n)| **n >= IDENTICAL_FAILURES).map(|(signature, _)| {
            let name = signature.split('|').next().unwrap_or_default();
            format!("{name} failed {IDENTICAL_FAILURES} times with the same arguments; stopping so the request can be corrected")
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::Provider;
    use serde_json::json;

    fn call(name: &str, args: serde_json::Value) -> Call {
        Call { id: "c".into(), name: name.into(), args }
    }

    #[test]
    fn a_missing_key_is_told_before_any_request() {
        let mut chat = Chat::default();
        let mut s = Settings::new(Provider::OpenAi);
        s.api_key.clear();
        assert!(chat.send("hi", &s, Arc::new(|| {})).is_err());
        assert!(!chat.busy());
    }

    #[test]
    fn identical_failures_stop_the_turn_and_a_stop_drops_unanswered_calls() {
        let mut chat = Chat::default();
        let mut session = Session::default();
        let bad = call("run_command", json!({ "name": "nope" }));
        let mut events = Vec::new();
        for _ in 0..IDENTICAL_FAILURES {
            chat.run(&mut session, &bad, &mut events);
        }
        assert!(chat.stuck().is_some());
        assert_eq!(events.len(), IDENTICAL_FAILURES as usize);

        chat.turns.push(Turn::Assistant { text: String::new(), calls: vec![bad] });
        chat.stop();
        assert!(chat.turns.is_empty(), "an unanswered call would make the next request invalid");
    }
}
