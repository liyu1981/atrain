//! `atrain atif`: export atrain archives to ATIF v2.0 (Agent Trajectory
//! Interchange Format).
//!
//! Maps atrain sealed records (session → message → part) onto ATIF
//! `Session` / `Trajectory` / `Step` / `ContentPart` / `Action` records,
//! serialized as NDJSON `.atif.jsonl` lines.
//!
//! Read-only: no cursor advance, no fragment writes, no shard writes.
//! Only the sealed tier (query DB) is read; staged and unstaged sources
//! are not yet included (TODO: extend like `recent` does).

use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashMap;

use crate::config::Repo;
use crate::error::Result;
use crate::model::{self, PartKind, Usage};
use crate::query::QueryDb;
use crate::redact;
use crate::util::epoch_ms_to_rfc3339;

// ┌─────────────────────────────────────────────────────────────────┐
// │ ATIF v2.0 data model                                            │
// └─────────────────────────────────────────────────────────────────┘

/// Line-1 envelope of every ATIF document.
#[derive(Debug, Clone, Serialize)]
pub struct DocumentMeta {
    pub schema_version: String,
    pub document_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub create_time: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub manifest: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extensions: Option<Value>,
}

/// Optional caller/actor attribution shared by Session, Trajectory, Step, Action.
#[derive(Debug, Clone, Serialize)]
pub struct Principal {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identifier: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extensions: Option<Value>,
}

/// Structured error info.
#[derive(Debug, Clone, Serialize)]
pub struct ErrorInfo {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extensions: Option<Value>,
}

/// Agent metadata (required on full trajectory body records).
#[derive(Debug, Clone, Serialize)]
pub struct AgentMetadata {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identifier: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelMetadata>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system_instructions: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skills: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mcp_servers: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subagents: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tools: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extensions: Option<Value>,
}

/// Model metadata.
#[derive(Debug, Clone, Serialize)]
pub struct ModelMetadata {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning_budget: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_window_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supported_modalities: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parameters: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identifier: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extensions: Option<Value>,
}

/// Content-addressed blob reference.
#[derive(Debug, Clone, Serialize)]
pub struct BlobReference {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub digest: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uri: Option<String>,
    pub media_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filename: Option<String>,
}

/// Media source (extends BlobReference with optional duration_sec for audio/video).
#[derive(Debug, Clone, Serialize)]
pub struct MediaSource {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub digest: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uri: Option<String>,
    pub media_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filename: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_sec: Option<f64>,
}

/// Reasoning content.
#[derive(Debug, Clone, Serialize)]
pub struct ReasoningContent {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summarized: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signature: Option<String>,
}

/// Citation.
#[derive(Debug, Clone, Serialize)]
pub struct Citation {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uri: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cited_text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extensions: Option<Value>,
}

/// One content part within a Step.
#[derive(Debug, Clone, Serialize)]
pub struct ContentPart {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub r#type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<ReasoningContent>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<MediaSource>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extensions: Option<Value>,
}

/// One action within a Step.
#[derive(Debug, Clone, Serialize)]
pub struct Action {
    pub action_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event_ids: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub r#type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_action_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub executor: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub environment_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_detached: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub errored: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ErrorInfo>,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uri: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arguments: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approval: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub canonical: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelMetadata>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metrics: Option<StepMetrics>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_time: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_time: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extensions: Option<Value>,
}

/// Per-step metrics (inclusive token accounting).
#[derive(Debug, Clone, Serialize)]
pub struct StepMetrics {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache_read_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache_write_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost_source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retry_count: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time_to_first_token_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub response_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt_token_ids: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub completion_token_ids: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub logprobs: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub granular: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extensions: Option<Value>,
}

/// Aggregate trajectory metrics.
#[derive(Debug, Clone, Serialize)]
pub struct FinalMetrics {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_input_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_output_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_cache_read_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_cache_write_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_reasoning_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_cost_usd: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost_source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_steps: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_llm_calls: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_duration_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub granular: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extensions: Option<Value>,
}

/// Compaction info.
#[derive(Debug, Clone, Serialize)]
pub struct CompactionInfo {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trigger: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub boundary: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event_id_start: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event_id_end: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step_id_start: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step_id_end: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tokens_before: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tokens_after: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compaction_trajectory_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extensions: Option<Value>,
}

/// A Session groups one or more related trajectories under a shared session_id.
#[derive(Debug, Clone, Serialize)]
pub struct Session {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub principal: Option<Principal>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_time: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_time: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub final_metrics: Option<FinalMetrics>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extensions: Option<Value>,
}

/// One linear execution path.
#[derive(Debug, Clone, Serialize)]
pub struct Trajectory {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_trajectory_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_event_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_action_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_step_id: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_steps_excluded: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ancestor_trajectory_ids: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub child_trajectory_ids: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trajectory_depth: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub principal: Option<Principal>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ErrorInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_time: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_time: Option<String>,
    pub agent: AgentMetadata,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub environments: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step_count: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_step_id: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub final_metrics: Option<FinalMetrics>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modified_fields: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extensions: Option<Value>,
}

/// One logical turn: user/system/agent.
#[derive(Debug, Clone, Serialize)]
pub struct Step {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step_id: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event_ids: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original_trajectory_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original_trajectory_reason: Option<String>,
    pub source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_time: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_time: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelMetadata>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compaction: Option<CompactionInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actions: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub citations: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ErrorInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop_reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metrics: Option<StepMetrics>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modified_fields: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extensions: Option<Value>,
}

// ┌─────────────────────────────────────────────────────────────────┐
// │ Request / Report                                                │
// └─────────────────────────────────────────────────────────────────┘

/// Filters and cap for [`run_atif_export`].
#[derive(Debug, Clone, Default)]
pub struct AtifRequest {
    /// Maximum sessions/trajectories to export (0 means default 50).
    pub limit: u64,
    /// Exact source kind.
    pub source_kind: Option<String>,
    /// Inclusive lower bound on session start time (epoch ms).
    pub since: Option<i64>,
    /// Inclusive upper bound on session start time (epoch ms).
    pub until: Option<i64>,
    /// Session id prefix.
    pub session: Option<String>,
}

pub struct AtifReport {
    pub sessions: usize,
    pub trajectories: usize,
    pub steps: usize,
    pub warnings: Vec<String>,
}

const DEFAULT_LIMIT: u64 = 50;

// ┌─────────────────────────────────────────────────────────────────┐
// │ Helpers                                                         │
// └─────────────────────────────────────────────────────────────────┘

fn escape_like(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

fn rfc3339(ts: i64) -> String {
    epoch_ms_to_rfc3339(ts).unwrap_or_else(|_| "?".into())
}

fn clean_text(text: &str, redact: bool, _store_home_paths: bool) -> String {
    if !redact {
        return text.to_string();
    }
    let (t, _) = redact::redact_text(text);
    t
}

fn trajectory_id_for_session(session_id: &str) -> String {
    format!("atrain:{}", session_id)
}

// ┌─────────────────────────────────────────────────────────────────┐
// │ Mapping: atrain records → ATIF                                  │
// └─────────────────────────────────────────────────────────────────┘

/// Map one atrain session (with its messages and parts) into ATIF
/// `Session`, `Trajectory`, and `Step` records.
fn session_to_atif(
    session: &model::SessionRecord,
    messages: &[model::MessageRecord],
    parts_by_msg: &HashMap<String, Vec<model::PartRecord>>,
    redact: bool,
    store_home_paths: bool,
) -> Result<(Session, Trajectory, Vec<Step>)> {
    let _session_id = session.id.clone();

    let start_time = rfc3339(session.started_at);
    let end_time = session
        .ended_at
        .map(rfc3339)
        .or_else(|| messages.last().map(|m| rfc3339(m.timestamp)));

    let agent = AgentMetadata {
        name: session
            .agent
            .clone()
            .unwrap_or_else(|| session.source_kind.clone()),
        version: None,
        role: None,
        identifier: None,
        model: Some(ModelMetadata {
            name: session.model_id.clone(),
            provider: session.model_provider.clone(),
            version: None,
            reasoning_effort: None,
            reasoning_budget: None,
            context_window_tokens: None,
            supported_modalities: None,
            parameters: None,
            identifier: None,
            extensions: None,
        }),
        system_instructions: None,
        skills: None,
        mcp_servers: None,
        subagents: None,
        tools: None,
        extensions: None,
    };

    let session_atif = Session {
        title: session.title.clone(),
        principal: None,
        start_time: Some(start_time.clone()),
        end_time: end_time.clone(),
        final_metrics: None,
        tags: None,
        extensions: None,
    };

    let status = messages
        .last()
        .and_then(|m| m.stop_reason.as_deref())
        .map(|sr| match sr {
            "completed" => "completed".to_string(),
            "cancelled" => "cancelled".to_string(),
            "context_limit" => "context_limit".to_string(),
            "max_tokens" | "errored" | "timed_out" | "refused" => "failed".to_string(),
            _ => "running".to_string(),
        })
        .unwrap_or_else(|| "running".to_string());

    let trajectory = Trajectory {
        parent_trajectory_id: None,
        parent_reason: None,
        parent_event_id: None,
        parent_action_id: None,
        parent_step_id: None,
        parent_steps_excluded: None,
        ancestor_trajectory_ids: Some(Value::Array(vec![])),
        child_trajectory_ids: None,
        trajectory_depth: Some(0),
        version: None,
        title: session.title.clone(),
        principal: None,
        status: Some(status),
        error: None,
        start_time: Some(start_time),
        end_time,
        agent,
        environments: None,
        step_count: Some(messages.len() as u64),
        first_step_id: Some(1),
        final_metrics: None,
        tags: None,
        notes: None,
        modified_fields: None,
        extensions: None,
    };

    let mut steps = Vec::new();
    for (idx, msg) in messages.iter().enumerate() {
        let step_id = (idx + 1) as u64;
        let msg_parts = parts_by_msg.get(&msg.id).cloned().unwrap_or_default();

        let mut content_parts: Vec<ContentPart> = Vec::new();
        let mut actions: Vec<Action> = Vec::new();

        for p in &msg_parts {
            match p.kind.as_str() {
                "text" => {
                    if let Some(t) = &p.text {
                        content_parts.push(ContentPart {
                            r#type: Some("text".to_string()),
                            text: Some(clean_text(t, redact, store_home_paths)),
                            reasoning: None,
                            data: None,
                            source: None,
                            action_id: None,
                            extensions: None,
                        });
                    }
                }
                "thinking" => {
                    if let Some(t) = &p.text {
                        content_parts.push(ContentPart {
                            r#type: Some("reasoning".to_string()),
                            text: None,
                            reasoning: Some(ReasoningContent {
                                text: Some(clean_text(t, redact, store_home_paths)),
                                summarized: None,
                                signature: None,
                            }),
                            data: None,
                            source: None,
                            action_id: None,
                            extensions: None,
                        });
                    }
                }
                "tool_call" => {
                    let action_id = p
                        .tool_call_id
                        .clone()
                        .unwrap_or_else(|| format!("action-{}", p.id));
                    content_parts.push(ContentPart {
                        r#type: Some("action".to_string()),
                        text: None,
                        reasoning: None,
                        data: None,
                        source: None,
                        action_id: Some(action_id.clone()),
                        extensions: None,
                    });
                    actions.push(Action {
                        action_id,
                        event_ids: None,
                        r#type: Some("tool".to_string()),
                        parent_action_id: None,
                        executor: None,
                        environment_name: None,
                        task_id: None,
                        task_detached: None,
                        errored: p.is_error,
                        error: p.is_error.map(|e| ErrorInfo {
                            code: None,
                            message: if e {
                                Some("tool error".to_string())
                            } else {
                                None
                            },
                            extensions: None,
                        }),
                        name: p.tool_name.clone().unwrap_or_default(),
                        uri: None,
                        arguments: p.arguments.clone(),
                        approval: None,
                        output: None,
                        canonical: None,
                        model: None,
                        metrics: None,
                        start_time: p.duration_ms.map(|_| rfc3339(msg.timestamp)),
                        end_time: p.duration_ms.map(|_| rfc3339(msg.timestamp)),
                        extensions: None,
                    });
                }
                "tool_result" => {
                    let matched = actions.iter_mut().find(|a| {
                        p.tool_call_id
                            .as_ref()
                            .is_some_and(|tcid| a.action_id == *tcid)
                    });
                    if let Some(action) = matched {
                        let output_text = p.text.clone();
                        action.output = Some(json!([{
                            "type": "text",
                            "text": output_text.map(|t| clean_text(&t, redact, store_home_paths))
                        }]));
                        action.errored = p.is_error.or(action.errored);
                        if p.is_error == Some(true) {
                            action.error = Some(ErrorInfo {
                                code: None,
                                message: Some("tool result error".to_string()),
                                extensions: None,
                            });
                        }
                        action.end_time = Some(rfc3339(msg.timestamp));
                    } else {
                        let action_id = format!("action-{}", p.id);
                        actions.push(Action {
                            action_id,
                            event_ids: None,
                            r#type: Some("tool".to_string()),
                            parent_action_id: None,
                            executor: None,
                            environment_name: None,
                            task_id: None,
                            task_detached: None,
                            errored: p.is_error,
                            error: p.is_error.map(|e| ErrorInfo {
                                code: None,
                                message: if e {
                                    Some("tool result error".to_string())
                                } else {
                                    None
                                },
                                extensions: None,
                            }),
                            name: p.tool_name.clone().unwrap_or_default(),
                            uri: None,
                            arguments: None,
                            approval: None,
                            output: Some(json!([{
                                "type": "text",
                                "text": p.text.clone().map(|t| clean_text(&t, redact, store_home_paths))
                            }])),
                            canonical: None,
                            model: None,
                            metrics: None,
                            start_time: Some(rfc3339(msg.timestamp)),
                            end_time: Some(rfc3339(msg.timestamp)),
                            extensions: None,
                        });
                    }
                }
                "image" => {
                    content_parts.push(ContentPart {
                        r#type: Some("image".to_string()),
                        text: None,
                        reasoning: None,
                        data: None,
                        source: Some(MediaSource {
                            digest: p.media_id.clone().map(|m| format!("urn:sha256:{}", m)),
                            uri: None,
                            media_type: "image/png".to_string(),
                            size_bytes: None,
                            filename: None,
                            duration_sec: None,
                        }),
                        action_id: None,
                        extensions: None,
                    });
                }
                _ => {
                    if let Some(t) = &p.text {
                        content_parts.push(ContentPart {
                            r#type: Some("text".to_string()),
                            text: Some(clean_text(t, redact, store_home_paths)),
                            reasoning: None,
                            data: None,
                            source: None,
                            action_id: None,
                            extensions: None,
                        });
                    }
                }
            }
        }

        let step_metrics = msg.tokens.as_ref().map(|t| StepMetrics {
            input_tokens: t.input,
            output_tokens: t.output,
            cache_read_tokens: t.cache_read,
            cache_write_tokens: t.cache_write,
            reasoning_tokens: t.reasoning,
            cost_usd: msg.cost.as_ref().and_then(|c| c.parse::<f64>().ok()),
            cost_source: msg.cost.as_ref().map(|_| "reported".to_string()),
            retry_count: None,
            time_to_first_token_ms: None,
            duration_ms: msg.duration_ms.map(|d| d as u64),
            response_id: msg.response_id.clone(),
            prompt_token_ids: None,
            completion_token_ids: None,
            logprobs: None,
            granular: None,
            extensions: None,
        });

        steps.push(Step {
            step_id: Some(step_id),
            event_ids: None,
            original_trajectory_id: None,
            original_trajectory_reason: None,
            source: msg.role.clone(),
            agent_name: None,
            start_time: Some(rfc3339(msg.timestamp)),
            end_time: Some(rfc3339(msg.timestamp)),
            model: Some(ModelMetadata {
                name: msg.model_id.clone(),
                provider: msg.model_provider.clone(),
                version: None,
                reasoning_effort: None,
                reasoning_budget: None,
                context_window_tokens: None,
                supported_modalities: None,
                parameters: None,
                identifier: None,
                extensions: None,
            }),
            compaction: None,
            content: if content_parts.is_empty() {
                None
            } else {
                Some(json!(content_parts))
            },
            actions: if actions.is_empty() {
                None
            } else {
                Some(json!(actions))
            },
            citations: None,
            error: None,
            stop_reason: msg.stop_reason.clone(),
            metrics: step_metrics,
            modified_fields: None,
            extensions: None,
        });
    }

    Ok((session_atif, trajectory, steps))
}

// ┌─────────────────────────────────────────────────────────────────┐
// │ Main export                                                     │
// └─────────────────────────────────────────────────────────────────┘

/// Export atrain sessions as ATIF v2.0 `trajectories` NDJSON.
///
/// Read-only: reads the sealed tier (query DB) only. No cursor advance,
/// no fragment writes, no shard writes.
pub fn run_atif_export(repo: &Repo, author_hash: &str, req: &AtifRequest) -> Result<AtifReport> {
    let limit = if req.limit == 0 {
        DEFAULT_LIMIT
    } else {
        req.limit
    };
    let warnings: Vec<String> = Vec::new();

    // Do not materialize a query DB on a repo that has nothing to project.
    if !repo.query_db_path().exists() && !repo.shard_dir().is_dir() {
        return Ok(AtifReport {
            sessions: 0,
            trajectories: 0,
            steps: 0,
            warnings,
        });
    }

    let conn = QueryDb::connect(repo)?;

    // Query sessions, newest first, capped at the limit.
    // Sessions table columns (see query.rs):
    //   id, shard_id, source_kind, ..., tokens_json, cost_usd, ...
    let mut sql = String::from(
        "SELECT id, source_kind, project_id, external_id, parent_session_id,
                root_session_id, title, cwd, agent, model_provider, model_id,
                started_at, ended_at, tokens_json, cost_usd, raw_path, raw_hash
         FROM sessions WHERE 1=1",
    );
    let mut args: Vec<Box<dyn rusqlite::types::ToSql>> = Vec::new();
    if let Some(kind) = &req.source_kind {
        sql.push_str(" AND source_kind = ?");
        args.push(Box::new(kind.clone()));
    }
    if let Some(prefix) = &req.session {
        sql.push_str(" AND id LIKE ? ESCAPE '\\'");
        args.push(Box::new(format!("{}%", escape_like(prefix))));
    }
    if let Some(since) = req.since {
        sql.push_str(" AND started_at >= ?");
        args.push(Box::new(since));
    }
    if let Some(until) = req.until {
        sql.push_str(" AND started_at <= ?");
        args.push(Box::new(until));
    }
    // Restrict to the acting committer's shards (path: atrain/shards/<hash>/...).
    sql.push_str(
        " AND id IN (SELECT s2.id FROM sessions s2 \
         JOIN shards sh ON sh.shard_id = s2.shard_id \
         WHERE substr(sh.path, 15, instr(substr(sh.path, 15), '/') - 1) = ?)",
    );
    args.push(Box::new(author_hash.to_string()));
    sql.push_str(" ORDER BY started_at DESC, id ASC LIMIT ?");
    args.push(Box::new(limit as i64));

    let mut stmt = conn.prepare(&sql).map_err(crate::query::rusqlite_err)?;
    let session_rows = stmt
        .query_map(
            rusqlite::params_from_iter(args.iter().map(|a| a.as_ref())),
            |r| {
                let tokens_json: Option<String> = r.get(13)?;
                Ok(model::SessionRecord {
                    v: model::RECORD_VERSION,
                    id: r.get(0)?,
                    source_id: r.get(0)?,
                    source_kind: r.get(1)?,
                    project_id: r.get(2)?,
                    external_id: r.get(3)?,
                    parent_session_id: r.get(4)?,
                    root_session_id: r.get(5)?,
                    title: r.get(6)?,
                    cwd: r.get(7)?,
                    agent: r.get(8)?,
                    model_provider: r.get(9)?,
                    model_id: r.get(10)?,
                    started_at: r.get(11)?,
                    ended_at: r.get(12)?,
                    tokens: tokens_json.and_then(|s| serde_json::from_str(&s).ok()),
                    cost: r.get(13)?,
                    raw_path: r.get(14)?,
                    raw_hash: r.get(15)?,
                    metadata: serde_json::Map::new(),
                    extra: serde_json::Map::new(),
                })
            },
        )
        .map_err(crate::query::rusqlite_err)?;

    let sessions: Vec<model::SessionRecord> = session_rows
        .collect::<rusqlite::Result<Vec<_>, _>>()
        .map_err(crate::query::rusqlite_err)?;

    let mut total_steps = 0u64;

    // Output line 1: meta.
    let create_time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|d| epoch_ms_to_rfc3339(d.as_millis() as i64))
        .transpose()
        .ok()
        .flatten();
    let meta = DocumentMeta {
        schema_version: "ATIF-v2.0".to_string(),
        document_type: "trajectories".to_string(),
        create_time,
        manifest: None,
        extensions: None,
    };
    println!(
        "{}",
        serde_json::to_string(&json!({ "type": "meta", "meta": &meta }))?
    );

    for session in &sessions {
        // Query messages for this session, ordered by seq.
        // Messages table uses individual token columns (input_tokens, ...).
        let msg_sql = String::from(
            "SELECT id, session_id, external_id, seq, parent_id, role, timestamp,
                    model_provider, model_id, stop_reason, duration_ms,
                    input_tokens, output_tokens, cache_read_tokens, cache_write_tokens,
                    reasoning_tokens, total_tokens, cost_usd, response_id
             FROM messages WHERE session_id = ? ORDER BY seq",
        );
        let msg_args: Vec<Box<dyn rusqlite::types::ToSql>> = vec![Box::new(session.id.clone())];
        let mut msg_stmt = conn.prepare(&msg_sql).map_err(crate::query::rusqlite_err)?;
        let msg_rows = msg_stmt
            .query_map(
                rusqlite::params_from_iter(msg_args.iter().map(|a| a.as_ref())),
                |r| {
                    Ok(model::MessageRecord {
                        v: model::RECORD_VERSION,
                        id: r.get(0)?,
                        session_id: r.get(1)?,
                        external_id: r.get(2)?,
                        seq: r.get::<_, i64>(3)? as u64,
                        parent_id: r.get(4)?,
                        role: r.get(5)?,
                        timestamp: r.get(6)?,
                        model_provider: r.get(7)?,
                        model_id: r.get(8)?,
                        stop_reason: r.get(9)?,
                        duration_ms: r.get(10)?,
                        tokens: Some(Usage {
                            input: r.get::<_, Option<i64>>(11)?.map(|v| v as u64),
                            output: r.get::<_, Option<i64>>(12)?.map(|v| v as u64),
                            cache_read: r.get::<_, Option<i64>>(13)?.map(|v| v as u64),
                            cache_write: r.get::<_, Option<i64>>(14)?.map(|v| v as u64),
                            reasoning: r.get::<_, Option<i64>>(15)?.map(|v| v as u64),
                            total: r.get::<_, Option<i64>>(16)?.map(|v| v as u64),
                        }),
                        cost: r.get(17)?,
                        response_id: r.get(18)?,
                        metadata: serde_json::Map::new(),
                        extra: serde_json::Map::new(),
                    })
                },
            )
            .map_err(crate::query::rusqlite_err)?;
        let messages: Vec<model::MessageRecord> = msg_rows
            .collect::<rusqlite::Result<Vec<_>, _>>()
            .map_err(crate::query::rusqlite_err)?;

        // Query parts for all messages in this session.
        // Parts table uses tool_args_json and metadata_json.
        let part_sql = String::from(
            "SELECT id, message_id, session_id, seq, kind, text, media_id,
                    tool_call_id, tool_name, tool_args_json, is_error, duration_ms
             FROM parts WHERE session_id = ? ORDER BY message_id, seq",
        );
        let part_args: Vec<Box<dyn rusqlite::types::ToSql>> = vec![Box::new(session.id.clone())];
        let mut part_stmt = conn
            .prepare(&part_sql)
            .map_err(crate::query::rusqlite_err)?;
        let part_rows = part_stmt
            .query_map(
                rusqlite::params_from_iter(part_args.iter().map(|a| a.as_ref())),
                |r| {
                    let args_json: Option<String> = r.get(9)?;
                    let arguments = args_json
                        .as_deref()
                        .and_then(|s| serde_json::from_str::<Value>(s).ok());
                    Ok(model::PartRecord {
                        v: model::RECORD_VERSION,
                        id: r.get(0)?,
                        message_id: r.get(1)?,
                        session_id: r.get(2)?,
                        seq: r.get::<_, i64>(3)? as u64,
                        kind: r.get::<_, String>(4)?.into(),
                        text: r.get(5)?,
                        media_id: r.get(6)?,
                        tool_call_id: r.get(7)?,
                        tool_name: r.get(8)?,
                        arguments,
                        is_error: r.get::<_, Option<i64>>(10)?.map(|v| v != 0),
                        duration_ms: r.get(11)?,
                        metadata: serde_json::Map::new(),
                        extra: serde_json::Map::new(),
                    })
                },
            )
            .map_err(crate::query::rusqlite_err)?;
        let parts: Vec<model::PartRecord> = part_rows
            .collect::<rusqlite::Result<Vec<_>, _>>()
            .map_err(crate::query::rusqlite_err)?;

        let mut parts_by_msg: HashMap<String, Vec<model::PartRecord>> = HashMap::new();
        for p in &parts {
            parts_by_msg
                .entry(p.message_id.clone())
                .or_default()
                .push(p.clone());
        }

        let store_home_paths = repo.manifest.privacy.store_home_paths;
        let (session_atif, trajectory, steps) = session_to_atif(
            session,
            &messages,
            &parts_by_msg,
            true, // redact
            store_home_paths,
        )?;

        total_steps += steps.len() as u64;

        // Emit session record.
        println!(
            "{}",
            serde_json::to_string(&json!({
                "type": "session",
                "session_id": session.id,
                "session": &session_atif
            }))?
        );

        // Emit trajectory record.
        println!(
            "{}",
            serde_json::to_string(&json!({
                "type": "trajectory",
                "trajectory_id": trajectory_id_for_session(&session.id),
                "trajectory": &trajectory
            }))?
        );

        // Emit step records.
        for step in &steps {
            println!(
                "{}",
                serde_json::to_string(&json!({
                    "type": "step",
                    "session_id": session.id,
                    "trajectory_id": trajectory_id_for_session(&session.id),
                    "step": &step
                }))?
            );
        }
    }

    Ok(AtifReport {
        sessions: sessions.len(),
        trajectories: sessions.len(),
        steps: total_steps as usize,
        warnings,
    })
}

impl From<String> for PartKind {
    fn from(s: String) -> Self {
        match s.as_str() {
            "text" => PartKind::Text,
            "thinking" => PartKind::Thinking,
            "tool_call" => PartKind::ToolCall,
            "tool_result" => PartKind::ToolResult,
            "image" => PartKind::Image,
            _ => PartKind::Other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_like_handles_metacharacters() {
        assert_eq!(escape_like("a%b_c\\d"), r"a\%b\_c\\d");
    }

    #[test]
    fn rfc3339_conversion() {
        let s = rfc3339(1793109792701);
        assert!(!s.is_empty());
        assert!(s.contains('T'));
    }

    #[test]
    fn trajectory_id_is_namespaced() {
        let tid = trajectory_id_for_session("abc123");
        assert_eq!(tid, "atrain:abc123");
    }
}
