//! Wire protocols, one per [`crate::ApiMode`]. To add one, create a module exporting a
//! `Transport` and list it in [`ALL`].

use crate::registry::Transport;

mod anthropic_messages;
mod chat_completions;
mod codex_responses;

pub static ALL: [&dyn Transport; 3] = [
    &chat_completions::ChatCompletions,
    &anthropic_messages::AnthropicMessages,
    &codex_responses::CodexResponses,
];
