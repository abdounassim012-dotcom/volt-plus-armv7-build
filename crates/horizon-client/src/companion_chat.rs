//! The companion's voice: one free text endpoint at a time, on a worker thread.
//!
//! Same contract as his AI app (`ai-bla-quyud`): a POST with a JSON body and no
//! key, `stream:false`, and `choices[0].message.content` for the answer. Three
//! endpoints are tried in order; a 429 or a 5xx moves on to the next one. The
//! game never waits: `ask` starts a thread and `poll` picks up the answer, so a
//! slow or dead provider costs frames nothing.

use std::{
    sync::mpsc::{Receiver, TryRecvError, channel},
    time::Duration,
};

/// The endpoints, in the order his app tries them.
const ENDPOINTS: [&str; 3] = [
    "https://api.apisfreellm.com/v1/chat/completions",
    "https://api.keyapiaifree.com/v1/chat/completions",
    "https://api.aikeyfreeapi.com/v1/chat/completions",
];
/// What his app sends; the free endpoints expect this name.
const MODEL: &str = "free-ai";
/// One answer, kept short: the companion says a line, not a paragraph, unless
/// he asks it something that needs more.
const MAX_TOKENS: u32 = 400;
/// How many exchanges it remembers. Four is a minute of talk, and it keeps the
/// request small on a phone's connection.
const HISTORY_TURNS: usize = 4;

/// One answer from the model.
pub struct Reply {
    pub text: String,
    /// False when every endpoint failed and the caller should use its own line.
    pub online: bool,
}

/// A request in flight, if any.
#[derive(Default)]
pub struct Voice {
    waiting: Option<Receiver<Reply>>,
    /// The last few exchanges, so it remembers what he said a minute ago.
    history: Vec<(String, String)>,
    /// What the request in flight asked, to keep with the answer it gets.
    asked: Option<String>,
}

impl Voice {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether a request is still out. One at a time, so a slow provider cannot
    /// pile up threads or answer out of order.
    pub fn busy(&self) -> bool {
        self.waiting.is_some()
    }

    /// Start asking. Returns false when an answer is already on its way.
    pub fn ask(&mut self, system: String, user: String) -> bool {
        if self.waiting.is_some() {
            return false;
        }
        let history = self.history.clone();
        let (sender, receiver) = channel();
        let asked = user.clone();
        std::thread::spawn(move || {
            let _ = sender.send(request(&system, &history, &user));
        });
        self.asked = Some(asked);
        self.waiting = Some(receiver);
        true
    }

    /// A finished answer, if one arrived. Never blocks.
    pub fn poll(&mut self) -> Option<Reply> {
        let receiver = self.waiting.as_ref()?;
        match receiver.try_recv() {
            Ok(reply) => {
                self.waiting = None;
                match self.asked.take() {
                    // A dead provider's canned line is not something it said:
                    // only a real answer joins what it remembers.
                    Some(asked) if reply.online => {
                        self.history.push((asked, reply.text.clone()));
                        while self.history.len() > HISTORY_TURNS {
                            self.history.remove(0);
                        }
                    }
                    _ => {}
                }
                Some(reply)
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                self.waiting = None;
                None
            }
        }
    }
}

/// The request itself, on the worker thread.
fn request(system: &str, history: &[(String, String)], user: &str) -> Reply {
    let mut messages = vec![serde_json::json!({ "role": "system", "content": system })];
    for (asked, answered) in history {
        messages.push(serde_json::json!({ "role": "user", "content": asked }));
        messages.push(serde_json::json!({ "role": "assistant", "content": answered }));
    }
    messages.push(serde_json::json!({ "role": "user", "content": user }));
    let body = serde_json::json!({
        "model": MODEL,
        "stream": false,
        "temperature": 0.8,
        "max_tokens": MAX_TOKENS,
        "messages": messages,
    });
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(8))
        .timeout_read(Duration::from_secs(20))
        .build();
    for endpoint in ENDPOINTS {
        // One retry per endpoint, then the next: never more than six attempts.
        for attempt in 0..2 {
            let result = agent
                .post(endpoint)
                .set("Content-Type", "application/json")
                .send_json(body.clone());
            match result {
                Ok(response) => {
                    let text = response.into_string().unwrap_or_default();
                    if let Some(answer) = answer_in(&text) {
                        return Reply {
                            text: answer,
                            online: true,
                        };
                    }
                }
                Err(ureq::Error::Status(code, _)) if code == 429 || code >= 500 => {
                    std::thread::sleep(Duration::from_millis(600 * (attempt + 1)));
                }
                // A 4xx that is not 429 will not get better on this endpoint.
                Err(_) => break,
            }
        }
    }
    Reply {
        text: String::new(),
        online: false,
    }
}

/// `choices[0].message.content`, trimmed, or nothing when the answer is unusable.
fn answer_in(body: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    let content = value["choices"][0]["message"]["content"].as_str()?.trim();
    if content.is_empty() {
        return None;
    }
    Some(content.to_owned())
}

#[cfg(test)]
mod tests {
    use super::answer_in;

    #[test]
    fn reads_the_first_choice() {
        let body = r#"{"choices":[{"message":{"content":"  واش نمشي معاك؟  "}}]}"#;
        assert_eq!(answer_in(body).as_deref(), Some("واش نمشي معاك؟"));
    }

    #[test]
    fn an_error_body_is_not_an_answer() {
        assert!(answer_in(r#"{"error":{"message":"rate limited"}}"#).is_none());
        assert!(answer_in(r#"{"choices":[{"message":{"content":"   "}}]}"#).is_none());
        assert!(answer_in("not json").is_none());
    }
}
