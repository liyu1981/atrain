//! Session diff (Phase 4, P4-6).
//!
//! Compares two sessions by turn/tool structure: message roles, tool names,
//! part kinds, and text similarity. The output is a readable structured
//! diff (JSON for machines, aligned text lines for humans). Diffs run on
//! canonical records streamed from shards — no query DB needed.

use serde_json::{Value, json};

use crate::error::Result;
use crate::model::{PartKind, Record};

/// One aligned turn in the diff.
#[derive(Debug, Clone, PartialEq)]
pub struct TurnDiff {
    /// 1-based turn index in session A (None when only B has it).
    pub a_seq: Option<u64>,
    /// 1-based turn index in session B.
    pub b_seq: Option<u64>,
    pub relation: TurnRelation,
    pub detail: TurnDetail,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TurnRelation {
    /// Structurally identical turns.
    Same,
    /// Same role, different content.
    Changed,
    /// Only in session A.
    OnlyInA,
    /// Only in session B.
    OnlyInB,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TurnDetail {
    pub role: Option<String>,
    /// Tool names used, in order (empty for plain text turns).
    pub tools: Vec<String>,
    /// Part kind summary, e.g. `text=1,tool_call=1`.
    pub parts: String,
    /// 0.0..=1.0 text similarity for Changed turns.
    pub similarity: Option<f64>,
}

/// A structural summary of one turn (message + its parts).
#[derive(Debug, Clone)]
struct Turn {
    seq: u64,
    role: String,
    tools: Vec<String>,
    part_kinds: Vec<PartKind>,
    text: String,
}

/// Diff two sessions' record streams.
pub fn diff_sessions(a: &[Record], b: &[Record]) -> Result<Vec<TurnDiff>> {
    let turns_a = group_turns(a);
    let turns_b = group_turns(b);
    let mut out = Vec::new();

    let mut i = 0usize;
    let mut j = 0usize;
    while i < turns_a.len() && j < turns_b.len() {
        let ta = &turns_a[i];
        let tb = &turns_b[j];
        if ta.role == tb.role && ta.tools == tb.tools {
            // Same structure: compare text.
            let sim = similarity(&ta.text, &tb.text);
            let relation = if (sim * 1000.0).round() == 1000.0 {
                TurnRelation::Same
            } else {
                TurnRelation::Changed
            };
            out.push(TurnDiff {
                a_seq: Some(ta.seq),
                b_seq: Some(tb.seq),
                relation,
                detail: TurnDetail {
                    role: Some(ta.role.clone()),
                    tools: ta.tools.clone(),
                    parts: part_summary(&ta.part_kinds),
                    similarity: Some(sim),
                },
            });
            i += 1;
            j += 1;
        } else if ta.seq <= tb.seq {
            out.push(TurnDiff {
                a_seq: Some(ta.seq),
                b_seq: None,
                relation: TurnRelation::OnlyInA,
                detail: TurnDetail {
                    role: Some(ta.role.clone()),
                    tools: ta.tools.clone(),
                    parts: part_summary(&ta.part_kinds),
                    similarity: None,
                },
            });
            i += 1;
        } else {
            out.push(TurnDiff {
                a_seq: None,
                b_seq: Some(tb.seq),
                relation: TurnRelation::OnlyInB,
                detail: TurnDetail {
                    role: Some(tb.role.clone()),
                    tools: tb.tools.clone(),
                    parts: part_summary(&tb.part_kinds),
                    similarity: None,
                },
            });
            j += 1;
        }
    }
    for ta in &turns_a[i..] {
        out.push(TurnDiff {
            a_seq: Some(ta.seq),
            b_seq: None,
            relation: TurnRelation::OnlyInA,
            detail: TurnDetail {
                role: Some(ta.role.clone()),
                tools: ta.tools.clone(),
                parts: part_summary(&ta.part_kinds),
                similarity: None,
            },
        });
    }
    for tb in &turns_b[j..] {
        out.push(TurnDiff {
            a_seq: None,
            b_seq: Some(tb.seq),
            relation: TurnRelation::OnlyInB,
            detail: TurnDetail {
                role: Some(tb.role.clone()),
                tools: tb.tools.clone(),
                parts: part_summary(&tb.part_kinds),
                similarity: None,
            },
        });
    }
    Ok(out)
}

/// Group a record stream into turns (one per message, with its parts).
fn group_turns(records: &[Record]) -> Vec<Turn> {
    let mut turns: Vec<Turn> = Vec::new();
    let mut current: Option<Turn> = None;
    for r in records {
        match r {
            Record::Message(m) => {
                if let Some(t) = current.take() {
                    turns.push(t);
                }
                current = Some(Turn {
                    seq: m.seq + 1, // 1-based
                    role: m.role.clone(),
                    tools: Vec::new(),
                    part_kinds: Vec::new(),
                    text: String::new(),
                });
            }
            Record::Part(p) => {
                if current.is_none() {
                    // Parts before any message: attach to a synthetic turn.
                    turns.push(Turn {
                        seq: 0,
                        role: "(orphan)".into(),
                        tools: Vec::new(),
                        part_kinds: Vec::new(),
                        text: String::new(),
                    });
                    current = Some(Turn {
                        seq: 0,
                        role: "(orphan)".into(),
                        tools: Vec::new(),
                        part_kinds: Vec::new(),
                        text: String::new(),
                    });
                }
                let Some(t) = current.as_mut() else {
                    unreachable!()
                };
                t.part_kinds.push(p.kind);
                if p.kind == PartKind::ToolCall
                    && let Some(name) = &p.tool_name
                {
                    t.tools.push(name.clone());
                }
                if let Some(text) = &p.text {
                    if !t.text.is_empty() {
                        t.text.push('\n');
                    }
                    t.text.push_str(text);
                }
            }
            _ => {}
        }
    }
    if let Some(t) = current {
        turns.push(t);
    }
    turns
}

fn part_summary(kinds: &[PartKind]) -> String {
    let mut counts: std::collections::BTreeMap<&str, u64> = Default::default();
    for k in kinds {
        *counts.entry(k.as_str()).or_default() += 1;
    }
    counts
        .into_iter()
        .map(|(k, n)| format!("{k}={n}"))
        .collect::<Vec<_>>()
        .join(",")
}

/// Token-level Jaccard similarity in 0.0..=1.0.
fn similarity(a: &str, b: &str) -> f64 {
    if a == b {
        return 1.0;
    }
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    let ta: std::collections::HashSet<&str> = a.split_whitespace().collect();
    let tb: std::collections::HashSet<&str> = b.split_whitespace().collect();
    if ta.is_empty() && tb.is_empty() {
        return 1.0;
    }
    let inter = ta.intersection(&tb).count() as f64;
    let union = ta.union(&tb).count() as f64;
    inter / union
}

/// Render a diff as JSON (stable shape for `--json`).
pub fn diff_json(diffs: &[TurnDiff]) -> Value {
    let rows: Vec<Value> = diffs
        .iter()
        .map(|d| {
            json!({
                "a_seq": d.a_seq,
                "b_seq": d.b_seq,
                "relation": format!("{:?}", d.relation).to_lowercase(),
                "role": d.detail.role,
                "tools": d.detail.tools,
                "parts": d.detail.parts,
                "similarity": d.detail.similarity,
            })
        })
        .collect();
    json!({ "turns": rows, "count": rows.len() })
}

/// Render a diff as aligned human-readable text.
pub fn diff_text(diffs: &[TurnDiff]) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "{:<6} {:<6} {:<10} {:<10} DETAIL\n",
        "A#", "B#", "RELATION", "ROLE"
    ));
    for d in diffs {
        let a = d.a_seq.map(|s| s.to_string()).unwrap_or_else(|| "-".into());
        let b = d.b_seq.map(|s| s.to_string()).unwrap_or_else(|| "-".into());
        let relation = match d.relation {
            TurnRelation::Same => "same",
            TurnRelation::Changed => "changed",
            TurnRelation::OnlyInA => "only-A",
            TurnRelation::OnlyInB => "only-B",
        };
        let sim = d
            .detail
            .similarity
            .map(|s| format!(" sim={s:.2}"))
            .unwrap_or_default();
        let tools = if d.detail.tools.is_empty() {
            String::new()
        } else {
            format!(" tools=[{}]", d.detail.tools.join(","))
        };
        out.push_str(&format!(
            "{a:<6} {b:<6} {relation:<10} {:<10} {}{tools}{sim}\n",
            d.detail.role.as_deref().unwrap_or("-"),
            d.detail.parts
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{MessageRecord, PartRecord, RECORD_VERSION};
    use serde_json::Map;

    fn message(id: &str, seq: u64, role: &str) -> Record {
        Record::Message(MessageRecord {
            v: RECORD_VERSION,
            id: id.into(),
            session_id: "s".into(),
            external_id: None,
            seq,
            parent_id: None,
            role: role.into(),
            timestamp: 0,
            model_provider: None,
            model_id: None,
            stop_reason: None,
            duration_ms: None,
            tokens: None,
            cost: None,
            response_id: None,
            metadata: Map::new(),
            extra: Map::new(),
        })
    }

    fn part(
        msg_id: &str,
        seq: u64,
        kind: PartKind,
        text: Option<&str>,
        tool: Option<&str>,
    ) -> Record {
        Record::Part(PartRecord {
            v: RECORD_VERSION,
            id: format!("{msg_id}-p{seq}"),
            message_id: msg_id.into(),
            session_id: "s".into(),
            seq,
            kind,
            text: text.map(str::to_string),
            media_id: None,
            tool_call_id: tool.map(|t| format!("c-{t}")),
            tool_name: tool.map(str::to_string),
            arguments: None,
            is_error: None,
            duration_ms: None,
            metadata: Map::new(),
            extra: Map::new(),
        })
    }

    fn session_a() -> Vec<Record> {
        vec![
            message("m0", 0, "user"),
            part("m0", 0, PartKind::Text, Some("fix the parser bug"), None),
            message("m1", 1, "assistant"),
            part("m1", 0, PartKind::ToolCall, None, Some("bash")),
            part("m1", 1, PartKind::Text, Some("done"), None),
        ]
    }

    fn session_b_changed() -> Vec<Record> {
        vec![
            message("m0", 0, "user"),
            part(
                "m0",
                0,
                PartKind::Text,
                Some("fix the parser bug now"),
                None,
            ),
            message("m1", 1, "assistant"),
            part("m1", 0, PartKind::ToolCall, None, Some("bash")),
            part("m1", 1, PartKind::Text, Some("done"), None),
        ]
    }

    fn session_b_extra() -> Vec<Record> {
        let mut v = session_a();
        v.push(message("m2", 2, "user"));
        v.push(part("m2", 0, PartKind::Text, Some("thanks"), None));
        v
    }

    #[test]
    fn identical_sessions_diff_clean() {
        let diffs = diff_sessions(&session_a(), &session_a()).unwrap();
        assert_eq!(diffs.len(), 2);
        assert!(diffs.iter().all(|d| d.relation == TurnRelation::Same));
    }

    #[test]
    fn changed_text_is_detected_with_similarity() {
        let diffs = diff_sessions(&session_a(), &session_b_changed()).unwrap();
        assert_eq!(diffs.len(), 2);
        assert_eq!(diffs[0].relation, TurnRelation::Changed);
        let sim = diffs[0].detail.similarity.unwrap();
        assert!(sim > 0.5 && sim < 1.0, "sim={sim}");
        assert_eq!(diffs[1].relation, TurnRelation::Same);
    }

    #[test]
    fn extra_turn_in_b_is_only_in_b() {
        let diffs = diff_sessions(&session_a(), &session_b_extra()).unwrap();
        assert_eq!(diffs.len(), 3);
        assert_eq!(diffs[2].relation, TurnRelation::OnlyInB);
        assert_eq!(diffs[2].b_seq, Some(3));
        assert_eq!(diffs[2].a_seq, None);
    }

    #[test]
    fn tool_structure_mismatch_forces_split() {
        // A: user -> assistant(bash). B: user -> assistant(read).
        let a = session_a();
        let b = vec![
            message("m0", 0, "user"),
            part("m0", 0, PartKind::Text, Some("fix the parser bug"), None),
            message("m1", 1, "assistant"),
            part("m1", 0, PartKind::ToolCall, None, Some("read")),
        ];
        let diffs = diff_sessions(&a, &b).unwrap();
        // The assistant turns differ in tools, so they cannot align.
        assert!(diffs.iter().any(|d| d.relation == TurnRelation::OnlyInA));
        assert!(diffs.iter().any(|d| d.relation == TurnRelation::OnlyInB));
    }

    #[test]
    fn renders_json_and_text() {
        let diffs = diff_sessions(&session_a(), &session_b_extra()).unwrap();
        let j = diff_json(&diffs);
        assert_eq!(j["count"], serde_json::json!(3));
        let t = diff_text(&diffs);
        assert!(t.contains("RELATION"));
        assert!(t.contains("only-B"));
    }

    #[test]
    fn empty_sessions() {
        let diffs = diff_sessions(&[], &[]).unwrap();
        assert!(diffs.is_empty());
        let a = diff_sessions(&session_a(), &[]).unwrap();
        assert_eq!(a.len(), 2);
        assert!(a.iter().all(|d| d.relation == TurnRelation::OnlyInA));
    }
}
