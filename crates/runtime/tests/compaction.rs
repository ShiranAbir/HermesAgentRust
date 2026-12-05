#![forbid(unsafe_code)]

use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use hermes_contracts::{Message, ModelReply, SessionId, ToolCall};
use hermes_runtime::compaction::{self, Compaction, CompactionPolicy};
use hermes_runtime::{
    AdapterError, Model, Session, TextOutput, ToolDispatcher, ToolPreparation, TurnInput,
    TurnLimits, run_turn,
};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

#[derive(Default)]
struct State {
    rows: Vec<Message>,
    compaction: Option<Compaction>,
}

struct Store(SessionId, Arc<Mutex<State>>);

#[async_trait]
impl Session for Store {
    fn id(&self) -> &SessionId {
        &self.0
    }

    async fn load(&self) -> Result<Vec<Message>, AdapterError> {
        Ok(self.1.lock().unwrap().rows.clone())
    }

    async fn append(&mut self, messages: &[Message]) -> Result<(), AdapterError> {
        self.1.lock().unwrap().rows.extend_from_slice(messages);
        Ok(())
    }

    async fn compaction(&self) -> Result<Option<Compaction>, AdapterError> {
        Ok(self.1.lock().unwrap().compaction.clone())
    }

    async fn save_compaction(&mut self, compaction: &Compaction) -> Result<(), AdapterError> {
        self.1.lock().unwrap().compaction = Some(compaction.clone());
        Ok(())
    }

    async fn started_tool(&self) -> Result<Option<String>, AdapterError> {
        Ok(None)
    }

    async fn start_tool(&mut self, _: &str) -> Result<(), AdapterError> {
        Ok(())
    }

    async fn finish_tool(&mut self, result: &Message) -> Result<(), AdapterError> {
        self.1.lock().unwrap().rows.push(result.clone());
        Ok(())
    }
}

/// Scripted model: records every request and returns the queued summary or reply.
struct Script {
    summary: Option<Result<String, String>>,
    reply: Option<ModelReply>,
    requests: Vec<Vec<Value>>,
    views: Vec<Vec<Message>>,
}

impl Script {
    fn new(summary: Option<Result<String, String>>, reply: ModelReply) -> Self {
        Self {
            summary,
            reply: Some(reply),
            requests: Vec::new(),
            views: Vec::new(),
        }
    }
}

#[async_trait]
impl Model for Script {
    async fn reply(
        &mut self,
        messages: &[Message],
        _: &mut TextOutput<'_>,
    ) -> Result<ModelReply, AdapterError> {
        self.views.push(messages.to_vec());
        Ok(self.reply.take().expect("unexpected model request"))
    }

    async fn summarize(&mut self, messages: &[Value]) -> Result<String, AdapterError> {
        self.requests.push(messages.to_vec());
        self.summary
            .take()
            .expect("unexpected summary request")
            .map_err(|error| io::Error::other(error).into())
    }
}

struct NoTools;

#[async_trait]
impl ToolDispatcher for NoTools {
    fn prepare(&self, _: &ToolCall) -> Result<ToolPreparation, AdapterError> {
        Ok(ToolPreparation::Blocked("no tools".into()))
    }

    async fn invoke(&self, _: &ToolCall, _: &[Message]) -> Result<String, AdapterError> {
        unreachable!()
    }
}

fn policy() -> CompactionPolicy {
    // Trigger at 3,400 tokens, about 13,600 characters.
    CompactionPolicy {
        context_length: 4_000,
        ..CompactionPolicy::default()
    }
}

fn text(reply: &str) -> ModelReply {
    ModelReply::Text {
        chunks: vec![reply.to_owned()],
        reasoning: Vec::new(),
    }
}

fn long(label: &str) -> String {
    format!("{label}: {}", "lorem ipsum dolor sit amet ".repeat(80))
}

fn tool_call(id: &str) -> ToolCall {
    ToolCall {
        id: id.to_owned(),
        name: "lookup".to_owned(),
        arguments: json!({"query": id}),
    }
}

/// A finished conversation of paired turns, with one tool batch in the middle.
fn history() -> Vec<Message> {
    let mut rows = Vec::new();
    for index in 0..4 {
        rows.push(Message::User {
            content: long(&format!("question {index}")),
        });
        rows.push(Message::Assistant {
            content: long(&format!("answer {index}")),
            reasoning: Vec::new(),
        });
    }
    rows.push(Message::User {
        content: long("question 4"),
    });
    rows.push(Message::AssistantToolCalls {
        calls: vec![tool_call("call_a"), tool_call("call_b")],
        content: Some("checking".into()),
        reasoning: Vec::new(),
    });
    for id in ["call_a", "call_b"] {
        rows.push(Message::Tool {
            tool_call_id: id.to_owned(),
            content: format!("result for {id}"),
            effect_disposition: None,
        });
    }
    rows.push(Message::Assistant {
        content: long("answer 4"),
        reasoning: Vec::new(),
    });
    rows
}

async fn turn(
    store: &mut Store,
    model: &mut Script,
    input: &str,
    policy: Option<CompactionPolicy>,
) -> Result<String, hermes_runtime::TurnError> {
    let (sender, mut receiver) = mpsc::channel(32);
    let drain = tokio::spawn(async move { while receiver.recv().await.is_some() {} });
    let result = run_turn(
        store,
        model,
        &NoTools,
        TurnInput::New(input.to_owned()),
        sender,
        CancellationToken::new(),
        TurnLimits {
            max_model_calls: 4,
            timeout: Duration::from_secs(5),
            compaction: policy,
        },
    )
    .await
    .map(|committed| committed.response);
    drain.await.unwrap();
    result
}

fn store(rows: Vec<Message>) -> (Store, Arc<Mutex<State>>) {
    let state = Arc::new(Mutex::new(State {
        rows,
        compaction: None,
    }));
    (
        Store(SessionId::new_interactive(), Arc::clone(&state)),
        state,
    )
}

fn carries_summary(message: &Message) -> bool {
    match message {
        Message::User { content }
        | Message::Assistant { content, .. }
        | Message::Tool { content, .. } => content.contains("BODY"),
        Message::AssistantToolCalls { content, .. } => content
            .as_deref()
            .is_some_and(|content| content.contains("BODY")),
    }
}

fn assert_paired(view: &[Message]) {
    for (index, message) in view.iter().enumerate() {
        if let Message::Tool { tool_call_id, .. } = message {
            let call = view[..index]
                .iter()
                .rev()
                .find_map(|earlier| match earlier {
                    Message::AssistantToolCalls { calls, .. } => Some(calls),
                    _ => None,
                });
            assert!(
                call.is_some_and(|calls| calls.iter().any(|call| &call.id == tool_call_id)),
                "tool result {tool_call_id} lost its call"
            );
        }
        if let Message::AssistantToolCalls { calls, .. } = message {
            let answered = calls.iter().all(|call| {
                view[index + 1..].iter().any(
                    |later| matches!(later, Message::Tool { tool_call_id, .. } if tool_call_id == &call.id),
                )
            });
            // Only the last assistant row may still await results.
            assert!(answered || index + 1 == view.len() - 1, "unanswered call");
        }
    }
}

#[tokio::test]
async fn long_history_is_summarized_before_the_model_call_and_rows_stay_stored() {
    let rows = history();
    let (mut session, state) = store(rows.clone());
    let mut model = Script::new(Some(Ok("SUMMARY BODY".into())), text("fine"));
    let reply = turn(&mut session, &mut model, "next question", Some(policy()))
        .await
        .unwrap();
    assert_eq!(reply, "fine");

    assert_eq!(model.requests.len(), 1);
    let request = &model.requests[0];
    assert_eq!(request[0]["role"], "system");
    assert!(
        request[0]["content"]
            .as_str()
            .unwrap()
            .contains("## Historical Task Snapshot")
    );
    assert_eq!(request.last().unwrap()["role"], "user");
    assert!(
        request.last().unwrap()["content"]
            .as_str()
            .unwrap()
            .starts_with("TURNS TO SUMMARIZE:")
    );

    let view = &model.views[0];
    assert!(view.len() < rows.len() + 1, "history must shrink");
    let summaries: Vec<_> = view
        .iter()
        .filter(|message| carries_summary(message))
        .collect();
    assert_eq!(summaries.len(), 1, "exactly one handoff row");
    let carrier = format!("{:?}", summaries[0]);
    assert!(carrier.contains("REFERENCE ONLY") && carrier.contains("END OF CONTEXT SUMMARY"));
    // Head is protected; the active request and its reply stay at the end.
    assert_eq!(view[0], rows[0]);
    assert!(matches!(view.last(), Some(Message::User { content }) if content == "next question"));
    assert_paired(view);

    let stored = state.lock().unwrap();
    assert_eq!(
        stored.rows.len(),
        rows.len() + 2,
        "no stored row is removed"
    );
    assert_eq!(&stored.rows[..rows.len()], &rows[..]);
    let saved = stored.compaction.as_ref().expect("compaction is saved");
    assert_eq!(saved.covered, rows.len() + 1);
}

#[tokio::test]
async fn resume_reads_the_compacted_history_without_summarizing_again() {
    let (mut session, state) = store(history());
    let mut first = Script::new(Some(Ok("SUMMARY BODY".into())), text("one"));
    turn(&mut session, &mut first, "next question", Some(policy()))
        .await
        .unwrap();
    let saved = state.lock().unwrap().compaction.clone().unwrap();

    let mut second = Script::new(None, text("two"));
    turn(&mut session, &mut second, "short follow-up", Some(policy()))
        .await
        .unwrap();
    assert!(second.requests.is_empty());
    let mut expected = saved.messages.clone();
    expected.push(Message::Assistant {
        content: "one".into(),
        reasoning: Vec::new(),
    });
    expected.push(Message::User {
        content: "short follow-up".into(),
    });
    assert_eq!(second.views[0], expected);
    // The stored transcript still holds every row.
    assert_eq!(state.lock().unwrap().rows.len(), history().len() + 4);
}

#[tokio::test]
async fn unsummarizable_history_is_sent_unchanged_and_not_retried() {
    let (mut session, state) = store(history());
    let mut model = Script::new(Some(Err("model refused".into())), text("fine"));
    turn(&mut session, &mut model, "next question", Some(policy()))
        .await
        .unwrap();
    assert_eq!(model.requests.len(), 1);
    assert_eq!(model.views[0].len(), history().len() + 1);
    assert!(state.lock().unwrap().compaction.is_none());
}

#[tokio::test]
async fn short_history_and_missing_policy_never_summarize() {
    let (mut session, _) = store(history()[..4].to_vec());
    let mut model = Script::new(None, text("fine"));
    turn(&mut session, &mut model, "hello", Some(policy()))
        .await
        .unwrap();
    let (mut session, _) = store(history());
    let mut model = Script::new(None, text("fine"));
    turn(&mut session, &mut model, "hello", None).await.unwrap();
    let disabled = CompactionPolicy {
        enabled: false,
        ..policy()
    };
    let (mut session, _) = store(history());
    let mut model = Script::new(None, text("fine"));
    turn(&mut session, &mut model, "hello", Some(disabled))
        .await
        .unwrap();
}

#[test]
fn trigger_uses_the_pinned_threshold_arithmetic() {
    let with = |context_length, threshold_percent, max_tokens, cap| CompactionPolicy {
        context_length,
        threshold_percent,
        max_tokens,
        threshold_tokens_cap: cap,
        ..CompactionPolicy::default()
    };
    // Small windows floor the ratio at 0.75, then the 64K minimum is capped at 85% of the window.
    assert_eq!(with(20_000, 0.50, None, None).threshold_tokens(), 17_000);
    assert_eq!(with(128_000, 0.50, None, None).threshold_tokens(), 96_000);
    assert_eq!(
        with(1_000_000, 0.50, None, None).threshold_tokens(),
        500_000
    );
    assert_eq!(
        with(32_000, 0.50, Some(8_000), None).threshold_tokens(),
        20_400
    );
    assert_eq!(
        with(128_000, 0.50, None, Some(9_000)).threshold_tokens(),
        9_000
    );
    assert_eq!(compaction::estimate_tokens_rough("abcde"), 2);
    assert_eq!(compaction::estimate_tokens_rough("你好"), 2);
    assert_eq!(compaction::estimate_tokens_rough("é"), 1);
}

#[test]
fn protected_tool_group_is_never_split() {
    let mut rows = history();
    // Make the tail budget land inside the tool batch.
    rows.push(Message::User {
        content: long("question 5"),
    });
    let window = compaction::plan_window(&rows, &policy()).expect("window");
    let compacted = compaction::assemble(&rows, &window, "BODY");
    assert_paired(&compacted);
    assert!(compacted.iter().any(carries_summary));
}
