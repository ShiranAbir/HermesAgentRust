//! The model-facing `clarify` tool: structured questions to the user.
//!
//! Mirrors the pinned upstream `tools/clarify_tool.py`: schema, validation, the
//! `(Recommended)` presentation label, and result JSON. The UI lives behind
//! [`ClarifyPrompt`], which the interactive CLI supplies; other surfaces return
//! upstream's unavailable-context error.

use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{Value, json};

pub const TOOL: &str = "clarify";
const MAX_CHOICES: usize = 4;
const MAX_QUESTIONS: usize = 5;
const MAX_CHOICE_CHARS: usize = 8000;
pub const RECOMMENDED_LABEL: &str = "(Recommended)";
const UNAVAILABLE: &str = "Clarify tool is not available in this execution context.";
const SHAPE: &str =
    "Pass questions=[{question, choices?, multi_select?}]; a single question is a one-entry array.";

/// One normalized question, ready for a surface.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ClarifyQuestion {
    /// Stable wire id (`q<index>`) surfaces key answers by.
    pub qid: String,
    pub question: String,
    /// Decorated display choices (`(Recommended)` on the first).
    pub choices: Option<Vec<String>>,
    /// Bare choices offered, echoed in the result.
    pub choices_offered: Option<Vec<String>>,
    pub multi_select: bool,
}

/// A surface's answer to one clarify request.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ClarifyReply {
    /// `qid -> raw answer`; a present `None`/empty value means skipped.
    pub answers: HashMap<String, Option<String>>,
    /// `submitted`, `cancelled`, `timed_out` or `undelivered`.
    pub outcome: String,
    pub notice: Option<String>,
}

/// Platform-injected UI for a clarify request.
#[async_trait]
pub trait ClarifyPrompt: Sync + Send {
    async fn ask(&self, questions: &[ClarifyQuestion]) -> ClarifyReply;
}

/// The tool instance; without a prompt it returns the unavailable-context error.
pub struct Clarify {
    prompt: Option<Arc<dyn ClarifyPrompt>>,
}

impl Clarify {
    pub fn new(prompt: Option<Arc<dyn ClarifyPrompt>>) -> Self {
        Self { prompt }
    }

    pub fn with_prompt(mut self, prompt: Arc<dyn ClarifyPrompt>) -> Self {
        self.prompt = Some(prompt);
        self
    }

    pub async fn invoke(&self, arguments: &Value) -> String {
        let normalized = match normalize_questions(arguments.get("questions")) {
            Ok(normalized) => normalized,
            Err(error) => return error_result(&error),
        };
        let Some(prompt) = &self.prompt else {
            return error_result(UNAVAILABLE);
        };
        let shown = display_copy(&normalized);
        let reply = prompt.ask(&shown).await;
        result(&normalized, &shown, reply)
    }
}

/// Upstream `CLARIFY_SCHEMA`.
pub fn definition() -> Value {
    json!({
        "name": TOOL,
        "description": (
            "Ask the user one or more questions when you need a decision or feedback. \
             Pass every question in `questions` \u{2014} a single question is a one-entry array, \
             and several INDEPENDENT questions belong in ONE call (one form beats a chain of \
             clarify calls; if one answer would change another question, ask separately). Per \
             question: single-select (put your recommended option FIRST, the UI marks it \
             '(Recommended)' and auto-appends an 'Other' free-text row), multi-select \
             (multi_select=true), or open-ended (omit choices). Options go ONLY in `choices`, \
             never enumerated inside the question text (choices render as pickable rows; \
             options written into the question are dead prose the user can't click). Result: \
             {responses: [...], outcome} in question order. Each response has status answered, \
             skipped or unanswered (user_response is null unless answered); outcome is \
             submitted, cancelled, timed_out or undelivered, with a notice saying why when the \
             wait ended without a submit. Prefer deciding low-stakes questions yourself; don't \
             use this for dangerous-command confirmation (the terminal tool handles that)."
        ),
        "parameters": {
            "type": "object",
            "properties": {
                "questions": {
                    "type": "array",
                    "minItems": 1,
                    "maxItems": MAX_QUESTIONS,
                    "description": (
                        "The question(s). Each: question text (options excluded), optional \
                         choices (recommended first; omit for free-text), optional multi_select. \
                         Responses come back in question order with the question text echoed."
                    ),
                    "items": {
                        "type": "object",
                        "properties": {
                            "question": {"type": "string"},
                            "choices": {
                                "type": "array",
                                "items": {"type": "string"},
                                "maxItems": MAX_CHOICES
                            },
                            "multi_select": {"type": "boolean"}
                        },
                        "required": ["question"]
                    }
                }
            },
            "required": ["questions"]
        }
    })
}

/// Validate `questions` into normalized entries, or an upstream error string.
pub fn normalize_questions(questions: Option<&Value>) -> Result<Vec<ClarifyQuestion>, String> {
    let Some(questions) = questions else {
        return Err(format!("questions must be a non-empty array. {SHAPE}"));
    };
    let Some(questions) = questions.as_array() else {
        return Err(format!("questions must be a non-empty array. {SHAPE}"));
    };
    if questions.is_empty() {
        return Err(format!("questions must be a non-empty array. {SHAPE}"));
    }
    if questions.len() > MAX_QUESTIONS {
        return Err(format!("questions supports at most {MAX_QUESTIONS} items."));
    }
    let mut normalized = Vec::with_capacity(questions.len());
    for (index, item) in questions.iter().enumerate() {
        let Some(item) = item.as_object() else {
            return Err(format!("questions[{index}] must be an object. {SHAPE}"));
        };
        let text = item
            .get("question")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        if text.is_empty() {
            return Err(format!(
                "questions[{index}].question must be non-empty text."
            ));
        }
        let choices = match item.get("choices") {
            None | Some(Value::Null) => None,
            Some(value) => {
                let Some(array) = value.as_array() else {
                    return Err(format!(
                        "questions[{index}].choices must be a list of strings."
                    ));
                };
                let mut cleaned = Vec::new();
                for (position, choice) in array.iter().enumerate() {
                    let Some(choice) = choice.as_str() else {
                        return Err(format!(
                            "questions[{index}].choices must be a list of strings."
                        ));
                    };
                    let choice = choice.trim();
                    if choice.chars().count() > MAX_CHOICE_CHARS {
                        return Err(format!(
                            "questions[{index}].choices[{position}] is {} characters; the limit is {MAX_CHOICE_CHARS}. Move detail into the question text and resend.",
                            choice.chars().count()
                        ));
                    }
                    if !choice.is_empty() {
                        cleaned.push(choice.to_owned());
                    }
                }
                if !array.is_empty() && cleaned.is_empty() {
                    return Err(format!(
                        "questions[{index}].choices has {} entries but all are blank. Send real labels, or omit choices to ask open-ended.",
                        array.len()
                    ));
                }
                cleaned.truncate(MAX_CHOICES);
                if cleaned.is_empty() {
                    None
                } else {
                    Some(cleaned)
                }
            }
        };
        let choices_offered = choices.clone();
        let choices = choices.map(mark_recommended);
        let multi_select = item
            .get("multi_select")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            && choices_offered.is_some();
        normalized.push(ClarifyQuestion {
            qid: format!("q{index}"),
            question: text.to_owned(),
            choices,
            choices_offered,
            multi_select,
        });
    }
    Ok(normalized)
}

/// Suffix the first choice with `(Recommended)`; idempotent, and a lone choice is untouched.
fn mark_recommended(mut choices: Vec<String>) -> Vec<String> {
    if choices.len() < 2 {
        return choices;
    }
    let first = choices[0].trim().to_owned();
    if first != strip_recommended(&first) {
        return choices;
    }
    choices[0] = format!("{first} {RECOMMENDED_LABEL}");
    choices
}

/// Remove the recommendation label so presentation never leaks into `user_response`.
fn strip_recommended(text: &str) -> String {
    let stripped = text.trim();
    if stripped
        .to_lowercase()
        .ends_with(&RECOMMENDED_LABEL.to_lowercase())
    {
        return stripped[..stripped.len() - RECOMMENDED_LABEL.len()]
            .trim()
            .to_owned();
    }
    stripped.to_owned()
}

fn display_copy(questions: &[ClarifyQuestion]) -> Vec<ClarifyQuestion> {
    questions
        .iter()
        .map(|question| {
            let mut copy = question.clone();
            copy.question = redact(&question.question);
            if let Some(offered) = &question.choices_offered {
                let mut shown = Vec::with_capacity(offered.len());
                for choice in offered {
                    let mut label = redact(choice);
                    let mut suffix = 1;
                    while shown.contains(&label) {
                        suffix += 1;
                        label = format!("{} ({suffix})", redact(choice));
                    }
                    shown.push(label);
                }
                copy.choices = Some(mark_recommended(shown.clone()));
                copy.choices_offered = Some(shown);
            }
            copy
        })
        .collect()
}

fn redact(text: &str) -> String {
    crate::redact::file_line(text).into_owned()
}

fn error_result(message: &str) -> String {
    json!({"error": message}).to_string()
}

/// Build the upstream result JSON from the raw questions, the shown copy and a reply.
fn result(questions: &[ClarifyQuestion], shown: &[ClarifyQuestion], reply: ClarifyReply) -> String {
    let mut responses = Vec::with_capacity(questions.len());
    for (question, seen) in questions.iter().zip(shown) {
        let raw = reply.answers.get(&question.qid);
        let cleaned = raw
            .filter(|value| {
                value
                    .as_deref()
                    .is_some_and(|value| !value.trim().is_empty())
            })
            .map(|value| clean_answer(value.as_deref().unwrap_or(""), question.multi_select));
        let status = if cleaned.as_ref().is_some_and(|value| !value.is_empty()) {
            "answered"
        } else if raw.is_some() {
            "skipped"
        } else {
            "unanswered"
        };
        let mut user_response = cleaned.unwrap_or_default();
        if let (Some(offered), Some(displayed)) = (&question.choices_offered, &seen.choices_offered)
            && !user_response.is_empty()
        {
            user_response = user_response
                .into_iter()
                .map(|answer| {
                    displayed
                        .iter()
                        .position(|choice| strip_recommended(choice) == strip_recommended(&answer))
                        .and_then(|position| offered.get(position).cloned())
                        .unwrap_or(answer)
                })
                .collect();
        }
        let value = if status == "answered" {
            if question.multi_select {
                Value::Array(user_response.into_iter().map(Value::String).collect())
            } else {
                Value::String(user_response.join(" "))
            }
        } else {
            Value::Null
        };
        responses.push(json!({
            "question": question.question,
            "choices_offered": question.choices_offered,
            "status": status,
            "user_response": value
        }));
    }
    let mut result = json!({"responses": responses, "outcome": reply.outcome});
    if let Some(notice) = reply.notice {
        result["notice"] = Value::String(notice);
    }
    result.to_string()
}

/// Strip presentation from a locked answer: a multi-select answer is a JSON array, a
/// comma/space-separated list, or one typed answer.
fn clean_answer(raw: &str, multi: bool) -> Vec<String> {
    if !multi {
        let stripped = strip_recommended(raw);
        return if stripped.is_empty() {
            Vec::new()
        } else {
            vec![stripped]
        };
    }
    let values: Vec<String> = match serde_json::from_str::<Value>(raw) {
        Ok(Value::Array(values)) => values
            .into_iter()
            .filter_map(|value| value.as_str().map(str::to_owned))
            .collect(),
        _ => raw.split([',', '\n']).map(str::to_owned).collect(),
    };
    values
        .into_iter()
        .map(|value| strip_recommended(&value))
        .filter(|value| !value.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn questions(value: Value) -> Vec<ClarifyQuestion> {
        normalize_questions(Some(&value)).unwrap()
    }

    #[test]
    fn schema_matches_upstream_limits() {
        let definition = definition();
        assert_eq!(definition["name"], TOOL);
        assert_eq!(
            definition["parameters"]["properties"]["questions"]["maxItems"],
            5
        );
        assert_eq!(
            definition["parameters"]["properties"]["questions"]["items"]["properties"]["choices"]["maxItems"],
            4
        );
    }

    #[test]
    fn validation_rejects_upstream_shapes() {
        assert!(
            normalize_questions(None)
                .unwrap_err()
                .contains("non-empty array")
        );
        assert!(
            normalize_questions(Some(&json!([])))
                .unwrap_err()
                .contains("non-empty array")
        );
        let too_many = Value::Array(vec![json!({"question": "x"}); 6]);
        assert!(
            normalize_questions(Some(&too_many))
                .unwrap_err()
                .contains("at most 5")
        );
        assert!(
            normalize_questions(Some(&json!([{"question": " "}])))
                .unwrap_err()
                .contains("non-empty text")
        );
        assert!(
            normalize_questions(Some(&json!([{"question": "x", "choices": "no"}])))
                .unwrap_err()
                .contains("list of strings")
        );
        assert!(
            normalize_questions(Some(&json!([{"question": "x", "choices": [" "]}])))
                .unwrap_err()
                .contains("all are blank")
        );
    }

    #[test]
    fn recommended_label_is_added_and_stripped() {
        let normalized = questions(json!([{
            "question": "Which?",
            "choices": ["first", "second"]
        }]));
        assert_eq!(
            normalized[0].choices.as_deref().unwrap(),
            ["first (Recommended)", "second"]
        );
        assert_eq!(strip_recommended("first (Recommended)"), "first");
        let single = questions(json!([{"question": "Which?", "choices": ["only"]}]));
        assert_eq!(single[0].choices.as_deref().unwrap(), ["only"]);
    }

    #[test]
    fn result_reports_answered_skipped_and_unanswered() {
        let raw = questions(json!([
            {"question": "Pick", "choices": ["a", "b"]},
            {"question": "Open"},
            {"question": "Multi", "choices": ["x", "y"], "multi_select": true}
        ]));
        let shown = display_copy(&raw);
        let mut answers = HashMap::new();
        answers.insert("q0".to_owned(), Some("a (Recommended)".to_owned()));
        answers.insert("q1".to_owned(), None);
        answers.insert("q2".to_owned(), Some("[\"x\", \"y\"]".to_owned()));
        let reply = ClarifyReply {
            answers,
            outcome: "submitted".to_owned(),
            notice: None,
        };
        let value: Value = serde_json::from_str(&result(&raw, &shown, reply)).unwrap();
        assert_eq!(value["outcome"], "submitted");
        assert_eq!(value["responses"][0]["status"], "answered");
        assert_eq!(value["responses"][0]["user_response"], "a");
        assert_eq!(value["responses"][1]["status"], "skipped");
        assert_eq!(value["responses"][1]["user_response"], Value::Null);
        assert_eq!(value["responses"][2]["status"], "answered");
        assert_eq!(value["responses"][2]["user_response"], json!(["x", "y"]));
        assert_eq!(value["responses"][2]["choices_offered"], json!(["x", "y"]));
    }

    #[test]
    fn unanswered_and_notice_are_reported() {
        let raw = questions(json!([{"question": "Pick", "choices": ["a", "b"]}]));
        let shown = display_copy(&raw);
        let reply = ClarifyReply {
            answers: HashMap::new(),
            outcome: "timed_out".to_owned(),
            notice: Some("no answer".to_owned()),
        };
        let value: Value = serde_json::from_str(&result(&raw, &shown, reply)).unwrap();
        assert_eq!(value["responses"][0]["status"], "unanswered");
        assert_eq!(value["notice"], "no answer");
    }

    #[tokio::test]
    async fn missing_prompt_returns_the_unavailable_error() {
        let tool = Clarify::new(None);
        let value: Value = serde_json::from_str(
            &tool
                .invoke(&json!({"questions": [{"question": "x"}]}))
                .await,
        )
        .unwrap();
        assert_eq!(value["error"], UNAVAILABLE);
    }

    #[tokio::test]
    async fn prompt_answers_are_used() {
        struct Fake;
        #[async_trait]
        impl ClarifyPrompt for Fake {
            async fn ask(&self, questions: &[ClarifyQuestion]) -> ClarifyReply {
                let mut answers = HashMap::new();
                answers.insert(questions[0].qid.clone(), Some("second".to_owned()));
                ClarifyReply {
                    answers,
                    outcome: "submitted".to_owned(),
                    notice: None,
                }
            }
        }
        let tool = Clarify::new(Some(Arc::new(Fake)));
        let value: Value = serde_json::from_str(
            &tool
                .invoke(&json!({
                    "questions": [{"question": "Pick", "choices": ["first", "second"]}]
                }))
                .await,
        )
        .unwrap();
        assert_eq!(value["responses"][0]["status"], "answered");
        assert_eq!(value["responses"][0]["user_response"], "second");
    }
}
