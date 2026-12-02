//! The four providers' tool-calling protocols as pure functions: [`request`] builds the HTTP request
//! of a conversation, [`parse_reply`] reads the answer, and [`send`] does the one blocking call (with
//! short timeouts, so a provider that never answers fails instead of leaving the chat waiting).

use serde_json::{Value, json};
use std::time::Duration;

/// Longest answer body read, in bytes.
const MAX_BODY: u64 = 8 * 1024 * 1024;
/// Time to open the connection.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Time for a whole request; a local model that loads on its first request gets longer.
const CLOUD_TIMEOUT: Duration = Duration::from_secs(90);
const LOCAL_TIMEOUT: Duration = Duration::from_secs(240);

/// Who answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    Anthropic,
    OpenAi,
    Gemini,
    /// A local (loopback HTTP) or remote (HTTPS) Ollama server.
    Ollama,
}

impl Provider {
    pub const ALL: [Provider; 4] = [Provider::Anthropic, Provider::OpenAi, Provider::Gemini, Provider::Ollama];

    pub fn label(self) -> &'static str {
        match self {
            Provider::Anthropic => "Anthropic",
            Provider::OpenAi => "OpenAI",
            Provider::Gemini => "Gemini",
            Provider::Ollama => "Ollama",
        }
    }

    /// The address the provider is served from (cloud providers accept no other).
    pub fn default_endpoint(self) -> &'static str {
        match self {
            Provider::Anthropic => "https://api.anthropic.com",
            Provider::OpenAi => "https://api.openai.com",
            Provider::Gemini => "https://generativelanguage.googleapis.com",
            Provider::Ollama => "http://127.0.0.1:11434",
        }
    }

    pub fn default_model(self) -> &'static str {
        match self {
            Provider::Anthropic => "claude-sonnet-5-5",
            Provider::OpenAi => "gpt-5",
            Provider::Gemini => "gemini-2.5-flash",
            Provider::Ollama => "qwen3",
        }
    }

    /// The environment variable the key is read from when none was typed.
    pub fn key_variable(self) -> Option<&'static str> {
        match self {
            Provider::Anthropic => Some("ANTHROPIC_API_KEY"),
            Provider::OpenAi => Some("OPENAI_API_KEY"),
            Provider::Gemini => Some("GEMINI_API_KEY"),
            Provider::Ollama => None,
        }
    }
}

/// The provider, where it is, who is asking and which model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub provider: Provider,
    pub endpoint: String,
    /// Kept in memory only; never written to a file or the log.
    pub api_key: String,
    pub model: String,
}

impl Settings {
    /// The provider's defaults, with the key from the environment when it is set there.
    pub fn new(provider: Provider) -> Settings {
        let api_key = provider.key_variable().and_then(|v| std::env::var(v).ok()).unwrap_or_default();
        Settings {
            provider,
            endpoint: provider.default_endpoint().to_string(),
            api_key,
            model: provider.default_model().to_string(),
        }
    }

    /// Why a request cannot be made, before any is: credentials go only to the provider's own address.
    pub fn check(&self) -> Result<(), String> {
        let endpoint = self.endpoint.trim().trim_end_matches('/');
        if self.provider == Provider::Ollama {
            let local = endpoint.strip_prefix("http://").is_some_and(|rest| {
                let host = rest.split(['/', ':']).next().unwrap_or_default();
                matches!(host, "127.0.0.1" | "localhost" | "[::1]")
            });
            if !local && !endpoint.starts_with("https://") {
                return Err("Ollama needs a loopback http:// address or an https:// one".into());
            }
        } else if endpoint != self.provider.default_endpoint() {
            return Err(format!("{} is served only from {}", self.provider.label(), self.provider.default_endpoint()));
        }
        if self.provider != Provider::Ollama && self.api_key.trim().is_empty() {
            return Err("an API key is needed".into());
        }
        if self.model.trim().is_empty() {
            return Err("a model is needed".into());
        }
        Ok(())
    }
}

/// A tool the model offers to call.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    /// JSON Schema of the arguments object.
    pub schema: Value,
}

/// One call the model asked for.
#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    pub id: String,
    pub name: String,
    pub args: Value,
}

/// The outcome of one call: the text the model reads, and whether it failed.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    pub call: Call,
    pub text: String,
    pub failed: bool,
}

/// One step of the conversation, independent of the provider.
#[derive(Debug, Clone, PartialEq)]
pub enum Turn {
    User(String),
    Assistant { text: String, calls: Vec<Call> },
    Results(Vec<Outcome>),
}

/// What the model answered.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Reply {
    pub text: String,
    pub calls: Vec<Call>,
}

/// An HTTP request, built but not sent.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Value,
}

fn arguments_text(args: &Value) -> String {
    serde_json::to_string(args).unwrap_or_else(|_| "{}".into())
}

/// The provider's request for the conversation `turns`.
pub fn request(settings: &Settings, system: &str, turns: &[Turn], tools: &[ToolSpec]) -> Request {
    let base = settings.endpoint.trim().trim_end_matches('/');
    let model = settings.model.trim();
    let key = settings.api_key.trim();
    match settings.provider {
        Provider::Anthropic => {
            let messages: Vec<Value> = turns
                .iter()
                .map(|turn| match turn {
                    Turn::User(text) => json!({ "role": "user", "content": text }),
                    Turn::Assistant { text, calls } => {
                        let mut blocks = Vec::new();
                        if !text.is_empty() {
                            blocks.push(json!({ "type": "text", "text": text }));
                        }
                        for c in calls {
                            blocks.push(json!({ "type": "tool_use", "id": c.id, "name": c.name, "input": c.args }));
                        }
                        json!({ "role": "assistant", "content": blocks })
                    }
                    Turn::Results(results) => {
                        let blocks: Vec<Value> = results
                            .iter()
                            .map(|r| {
                                json!({ "type": "tool_result", "tool_use_id": r.call.id, "content": r.text, "is_error": r.failed })
                            })
                            .collect();
                        json!({ "role": "user", "content": blocks })
                    }
                })
                .collect();
            let tools: Vec<Value> = tools
                .iter()
                .map(|t| json!({ "name": t.name, "description": t.description, "input_schema": t.schema }))
                .collect();
            Request {
                url: format!("{base}/v1/messages"),
                headers: vec![("x-api-key".into(), key.into()), ("anthropic-version".into(), "2023-06-01".into())],
                body: json!({ "model": model, "max_tokens": 4096, "system": system, "messages": messages, "tools": tools }),
            }
        }
        Provider::OpenAi | Provider::Gemini => {
            let mut messages = vec![json!({ "role": "system", "content": system })];
            for turn in turns {
                match turn {
                    Turn::User(text) => messages.push(json!({ "role": "user", "content": text })),
                    Turn::Assistant { text, calls } => {
                        let mut m = json!({ "role": "assistant", "content": text });
                        if !calls.is_empty() {
                            let calls: Vec<Value> = calls
                                .iter()
                                .map(|c| {
                                    json!({ "id": c.id, "type": "function",
                                        "function": { "name": c.name, "arguments": arguments_text(&c.args) } })
                                })
                                .collect();
                            m["tool_calls"] = Value::Array(calls);
                        }
                        messages.push(m);
                    }
                    Turn::Results(results) => {
                        for r in results {
                            messages.push(json!({ "role": "tool", "tool_call_id": r.call.id, "content": r.text }));
                        }
                    }
                }
            }
            let tools: Vec<Value> = tools
                .iter()
                .map(|t| {
                    json!({ "type": "function",
                        "function": { "name": t.name, "description": t.description, "parameters": t.schema } })
                })
                .collect();
            let path = if settings.provider == Provider::Gemini {
                "v1beta/openai/chat/completions"
            } else {
                "v1/chat/completions"
            };
            Request {
                url: format!("{base}/{path}"),
                headers: vec![("Authorization".into(), format!("Bearer {key}"))],
                body: json!({ "model": model, "messages": messages, "tools": tools }),
            }
        }
        Provider::Ollama => {
            let mut messages = vec![json!({ "role": "system", "content": system })];
            for turn in turns {
                match turn {
                    Turn::User(text) => messages.push(json!({ "role": "user", "content": text })),
                    Turn::Assistant { text, calls } => {
                        let mut m = json!({ "role": "assistant", "content": text });
                        if !calls.is_empty() {
                            let calls: Vec<Value> = calls
                                .iter()
                                .map(|c| json!({ "function": { "name": c.name, "arguments": c.args } }))
                                .collect();
                            m["tool_calls"] = Value::Array(calls);
                        }
                        messages.push(m);
                    }
                    Turn::Results(results) => {
                        for r in results {
                            messages.push(json!({ "role": "tool", "tool_name": r.call.name, "content": r.text }));
                        }
                    }
                }
            }
            let tools: Vec<Value> = tools
                .iter()
                .map(|t| {
                    json!({ "type": "function",
                        "function": { "name": t.name, "description": t.description, "parameters": t.schema } })
                })
                .collect();
            Request {
                url: format!("{base}/api/chat"),
                headers: Vec::new(),
                body: json!({ "model": model, "messages": messages, "tools": tools, "stream": false }),
            }
        }
    }
}

/// The reply in a provider's answer.
pub fn parse_reply(provider: Provider, answer: &Value) -> Result<Reply, String> {
    let mut reply = Reply::default();
    match provider {
        Provider::Anthropic => {
            let blocks = answer.get("content").and_then(Value::as_array).ok_or("the answer has no content")?;
            for block in blocks {
                match block.get("type").and_then(Value::as_str) {
                    Some("text") => {
                        if let Some(text) = block.get("text").and_then(Value::as_str) {
                            reply.text.push_str(text);
                        }
                    }
                    Some("tool_use") => reply.calls.push(Call {
                        id: block.get("id").and_then(Value::as_str).unwrap_or_default().to_string(),
                        name: block.get("name").and_then(Value::as_str).unwrap_or_default().to_string(),
                        args: block.get("input").cloned().unwrap_or_else(|| json!({})),
                    }),
                    _ => {}
                }
            }
        }
        Provider::OpenAi | Provider::Gemini => {
            let message = answer.pointer("/choices/0/message").ok_or("the answer has no message")?;
            reply.text = message.get("content").and_then(Value::as_str).unwrap_or_default().to_string();
            for (n, call) in message.get("tool_calls").and_then(Value::as_array).into_iter().flatten().enumerate() {
                let function = call.get("function").unwrap_or(&Value::Null);
                let args = match function.get("arguments") {
                    Some(Value::String(text)) if text.trim().is_empty() => json!({}),
                    Some(Value::String(text)) => {
                        serde_json::from_str(text).map_err(|e| format!("tool arguments are not JSON: {e}"))?
                    }
                    Some(other) => other.clone(),
                    None => json!({}),
                };
                reply.calls.push(Call {
                    id: call.get("id").and_then(Value::as_str).map_or_else(|| format!("call_{n}"), str::to_string),
                    name: function.get("name").and_then(Value::as_str).unwrap_or_default().to_string(),
                    args,
                });
            }
        }
        Provider::Ollama => {
            let message = answer.get("message").ok_or("the answer has no message")?;
            reply.text = message.get("content").and_then(Value::as_str).unwrap_or_default().to_string();
            for (n, call) in message.get("tool_calls").and_then(Value::as_array).into_iter().flatten().enumerate() {
                let function = call.get("function").unwrap_or(&Value::Null);
                let args = match function.get("arguments") {
                    Some(Value::String(text)) => serde_json::from_str(text).unwrap_or_else(|_| json!({})),
                    Some(other) => other.clone(),
                    None => json!({}),
                };
                reply.calls.push(Call {
                    id: format!("call_{n}"),
                    name: function.get("name").and_then(Value::as_str).unwrap_or_default().to_string(),
                    args,
                });
            }
        }
    }
    Ok(reply)
}

/// The provider's own words for an error body, short.
fn error_summary(body: &str) -> String {
    let parsed: Option<Value> = serde_json::from_str(body).ok();
    let found = parsed.as_ref().and_then(|v| {
        v.pointer("/error/message")
            .or_else(|| v.get("error"))
            .or_else(|| v.get("message"))
            .and_then(Value::as_str)
            .map(str::to_string)
    });
    let text = found.unwrap_or_else(|| body.trim().to_string());
    text.chars().take(300).collect()
}

/// Send `request` and read the JSON answer. Fails after the timeouts rather than waiting on.
pub fn send(settings: &Settings, request: &Request) -> Result<Value, String> {
    let timeout = if settings.provider == Provider::Ollama { LOCAL_TIMEOUT } else { CLOUD_TIMEOUT };
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(CONNECT_TIMEOUT))
        .timeout_global(Some(timeout))
        .http_status_as_error(false)
        .user_agent(format!("ConstructCraft/{}", env!("CARGO_PKG_VERSION")))
        .build()
        .into();
    let mut builder = agent.post(&request.url).header("Content-Type", "application/json");
    for (name, value) in &request.headers {
        builder = builder.header(name.as_str(), value.as_str());
    }
    let mut response = builder.send(request.body.to_string()).map_err(|e| match e {
        ureq::Error::Timeout(_) => format!("the provider did not answer in {} s", timeout.as_secs()),
        other => format!("could not reach the provider: {other}"),
    })?;
    let status = response.status().as_u16();
    let body = response
        .body_mut()
        .with_config()
        .limit(MAX_BODY)
        .read_to_string()
        .map_err(|e| format!("could not read the answer: {e}"))?;
    if !(200..300).contains(&status) {
        return Err(format!("provider HTTP {status}: {}", error_summary(&body)));
    }
    serde_json::from_str(&body).map_err(|e| format!("the answer is not JSON: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(id: &str) -> Call {
        Call { id: id.into(), name: "run_command".into(), args: json!({ "name": "elements_list" }) }
    }

    fn history() -> Vec<Turn> {
        vec![
            Turn::User("hi".into()),
            Turn::Assistant { text: "ok".into(), calls: vec![call("c1")] },
            Turn::Results(vec![Outcome { call: call("c1"), text: "[]".into(), failed: false }]),
        ]
    }

    #[test]
    fn requests_follow_each_providers_protocol() {
        let tools =
            [ToolSpec { name: "run_command".into(), description: "d".into(), schema: json!({"type": "object"}) }];
        let mut s = Settings::new(Provider::Anthropic);
        s.api_key = "k".into();
        let r = request(&s, "sys", &history(), &tools);
        assert!(r.url.ends_with("/v1/messages"));
        assert_eq!(r.body["messages"][2]["content"][0]["type"], "tool_result");
        assert_eq!(r.body["messages"][1]["content"][1]["type"], "tool_use");
        assert_eq!(r.body["system"], "sys");

        s.provider = Provider::OpenAi;
        s.endpoint = Provider::OpenAi.default_endpoint().into();
        let r = request(&s, "sys", &history(), &tools);
        assert!(r.url.ends_with("/v1/chat/completions"));
        assert_eq!(r.body["messages"][0]["role"], "system");
        assert_eq!(r.body["messages"][3]["role"], "tool");
        assert!(r.body["messages"][2]["tool_calls"][0]["function"]["arguments"].is_string());

        s.provider = Provider::Ollama;
        s.endpoint = Provider::Ollama.default_endpoint().into();
        let r = request(&s, "sys", &history(), &tools);
        assert!(r.url.ends_with("/api/chat"));
        assert_eq!(r.body["stream"], false);
        assert!(r.body["messages"][2]["tool_calls"][0]["function"]["arguments"].is_object());
    }

    #[test]
    fn replies_are_read_for_each_provider() {
        let a = json!({ "content": [
            { "type": "text", "text": "hello" },
            { "type": "tool_use", "id": "t1", "name": "run_command", "input": { "name": "x" } } ] });
        let r = parse_reply(Provider::Anthropic, &a).unwrap();
        assert_eq!((r.text.as_str(), r.calls.len(), r.calls[0].args["name"].as_str()), ("hello", 1, Some("x")));

        let o = json!({ "choices": [{ "message": { "content": null, "tool_calls": [
            { "id": "x", "function": { "name": "run_command", "arguments": "{\"name\":\"y\"}" } } ] } }] });
        let r = parse_reply(Provider::OpenAi, &o).unwrap();
        assert_eq!((r.calls[0].id.as_str(), r.calls[0].args["name"].as_str()), ("x", Some("y")));
        let bad = json!({ "choices": [{ "message": { "tool_calls": [
            { "function": { "name": "n", "arguments": "{oops" } } ] } }] });
        assert!(parse_reply(Provider::Gemini, &bad).is_err());

        let l = json!({ "message": { "content": "", "tool_calls": [
            { "function": { "name": "run_command", "arguments": { "name": "z" } } } ] } });
        let r = parse_reply(Provider::Ollama, &l).unwrap();
        assert_eq!((r.calls[0].id.as_str(), r.calls[0].args["name"].as_str()), ("call_0", Some("z")));
        assert!(parse_reply(Provider::Ollama, &json!({})).is_err());
    }

    #[test]
    fn credentials_only_go_to_the_providers_own_address() {
        let mut s = Settings::new(Provider::Anthropic);
        s.api_key = "k".into();
        assert!(s.check().is_ok());
        s.endpoint = "https://evil.example".into();
        assert!(s.check().is_err());
        let mut o = Settings::new(Provider::Ollama);
        assert!(o.check().is_ok());
        o.endpoint = "http://192.168.1.5:11434".into();
        assert!(o.check().is_err(), "plain http only on loopback");
        o.endpoint = "https://ollama.example".into();
        assert!(o.check().is_ok());
        let mut open = Settings::new(Provider::OpenAi);
        open.api_key.clear();
        assert!(open.check().is_err(), "a cloud provider needs a key");
    }
}
