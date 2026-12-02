//! AI Integrate: a chat whose model works on the open project through the engine's command catalog,
//! the same commands the GUI, `ccad` and the MCP server use. No model logic lives here: every change
//! is a command run on the caller's [`cc_engine::Session`], one undo step each.

pub mod chat;
pub mod provider;
pub mod tools;

pub use chat::{Chat, Event};
pub use provider::{Provider, Settings};
