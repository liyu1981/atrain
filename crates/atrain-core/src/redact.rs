//! Secret redaction using Kingfisher (mongodb/kingfisher).
//!
//! Default-on, applied to record text before storage. Uses Kingfisher's
//! 607 built-in rules at low confidence for broad coverage. Replacement is
//! stable and typed (`«redacted:<rule_id>»`) so queries can count redactions
//! without exposing values.

use std::sync::{Arc, OnceLock};

use kingfisher_rules::RuleCacheConfig;
use kingfisher_scanner::{Confidence, RulesDatabase, Scanner, get_builtin_rules};
use regex::Regex;
use serde_json::Value;

/// Secret scanner built on Kingfisher's embedded rule catalog.
///
/// Compiles the rules once at construction; scans are cheap single-pass
/// operations over the input bytes.
pub struct SecretScanner {
    scanner: Scanner,
}

impl Default for SecretScanner {
    fn default() -> Self {
        let rules =
            get_builtin_rules(Some(Confidence::Low)).expect("kingfisher builtin rules should load");
        // Compiling 607 rules into a Vectorscan database takes several
        // seconds. Reuse Kingfisher's native rule cache (keyed by rules,
        // binding/runtime version, target and cache format) so only the
        // first run pays the compile cost. Unsafe, unavailable or corrupt
        // cache locations are ignored by Kingfisher and fall back to compiling.
        let cache = RuleCacheConfig::from_dir_or_env(None);
        let database = RulesDatabase::from_rule_collection_with_cache(rules, &cache)
            .expect("kingfisher rules database should compile");
        let scanner = Scanner::new(Arc::new(database));
        Self { scanner }
    }
}

impl SecretScanner {
    /// Scan `text` for secrets. Returns findings from visible rules only.
    pub fn scan_text(&self, text: &str) -> Vec<kingfisher_scanner::Finding> {
        self.scanner
            .scan_bytes(text.as_bytes())
            .unwrap_or_default()
            .into_iter()
            .filter(|f| f.rule().visible())
            .collect()
    }

    /// Redact secrets from `text`. Returns the redacted text and the number
    /// of redactions performed.
    ///
    /// Matched spans are replaced with `«redacted:<rule_id>»`.
    /// Only visible rules are used for redaction.
    pub fn redact_text(&self, text: &str) -> (String, usize) {
        let findings = self.scan_text(text);
        if findings.is_empty() {
            return (text.to_string(), 0);
        }

        // Sort by start_offset ascending for sequential output building.
        let mut findings: Vec<_> = findings;
        findings.sort_by_key(|f| f.location.start_offset);

        let mut out = String::with_capacity(text.len());
        let mut last_end = 0;
        let mut count = 0usize;
        for f in findings {
            let start = f.location.start_offset;
            let end = f.location.end_offset;
            // Skip overlapping or out-of-range findings.
            if start < last_end || start >= end || end > text.len() {
                continue;
            }
            // Push unchanged text before this finding.
            out.push_str(&text[last_end..start]);
            // Push redacted marker.
            out.push_str(&format!("«redacted:{}»", f.rule_id));
            last_end = end;
            count += 1;
        }
        // Push remaining text after the last finding.
        out.push_str(&text[last_end..]);
        (out, count)
    }
}

/// One scanner shared by all threads: the compiled rules database is
/// immutable and Kingfisher's `Scanner` is thread-safe, so there is no need
/// to compile (or load the cache) once per thread.
static SCANNER: OnceLock<SecretScanner> = OnceLock::new();

/// Redact secrets from `text`. Returns the redacted text and the number of
/// redactions performed.
pub fn redact_text(text: &str) -> (String, usize) {
    SCANNER
        .get_or_init(SecretScanner::default)
        .redact_text(text)
}

/// Redact home paths if `store_home_paths` is false. Returns the rewritten
/// text and whether a rewrite happened.
pub fn redact_home_paths(text: &str, store_home_paths: bool) -> (String, bool) {
    if store_home_paths {
        return (text.to_string(), false);
    }
    let mut out = text.to_string();
    let mut changed = false;
    // /home/<user>/... -> ~/...
    let re_home = Regex::new(r"/home/[A-Za-z0-9_.-]+/").unwrap();
    if re_home.is_match(&out) {
        out = re_home.replace_all(&out, "~/").into_owned();
        changed = true;
    }
    // /Users/<user>/... -> ~/...
    let re_users = Regex::new(r"/Users/[A-Za-z0-9_.-]+/").unwrap();
    if re_users.is_match(&out) {
        out = re_users.replace_all(&out, "~/").into_owned();
        changed = true;
    }
    (out, changed)
}

/// Recursively redact every string inside a JSON value (keys included).
/// Returns the redacted value and the number of redactions performed.
///
/// Used for opencode tool arguments, metadata blobs, and any other
/// structured payload that may carry secrets (Phase 3, P3-6 audit).
pub fn redact_value(value: &Value) -> (Value, usize) {
    match value {
        Value::String(s) => {
            let (out, n) = redact_text(s);
            (Value::String(out), n)
        }
        Value::Array(items) => {
            let mut count = 0;
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                let (v, n) = redact_value(item);
                count += n;
                out.push(v);
            }
            (Value::Array(out), count)
        }
        Value::Object(map) => {
            let mut count = 0;
            let mut out = serde_json::Map::with_capacity(map.len());
            for (k, v) in map {
                let (rk, kn) = redact_value(&Value::String(k.clone()));
                let (rv, vn) = redact_value(v);
                count += kn + vn;
                if let Value::String(key) = rk {
                    out.insert(key, rv);
                }
            }
            (Value::Object(out), count)
        }
        // Numbers, booleans, null: nothing to redact.
        other => (other.clone(), 0),
    }
}

/// Redact all text-bearing fields in a `Record` in place.
///
/// Covers: session (title, cwd, agent, model_provider, model_id, cost),
/// message (role, model_provider, model_id, stop_reason, cost, response_id),
/// part (text, tool_name, tool_call_id, arguments JSON), part_chunk (text),
/// session_event (event_type, data JSON).
///
/// Returns the total number of redactions performed.
pub fn redact_record(record: &mut crate::model::Record) -> usize {
    use crate::model::Record;
    let mut count = 0usize;
    match record {
        Record::Session(s) => {
            redact_opt_str(&mut s.title, &mut count);
            redact_opt_str(&mut s.cwd, &mut count);
            redact_opt_str(&mut s.agent, &mut count);
            redact_opt_str(&mut s.model_provider, &mut count);
            redact_opt_str(&mut s.model_id, &mut count);
            redact_opt_str(&mut s.cost, &mut count);
        }
        Record::Message(m) => {
            let (redacted, n) = redact_text(&m.role);
            m.role = redacted;
            count += n;
            redact_opt_str(&mut m.model_provider, &mut count);
            redact_opt_str(&mut m.model_id, &mut count);
            redact_opt_str(&mut m.stop_reason, &mut count);
            redact_opt_str(&mut m.cost, &mut count);
            redact_opt_str(&mut m.response_id, &mut count);
        }
        Record::Part(p) => {
            redact_opt_str(&mut p.text, &mut count);
            redact_opt_str(&mut p.tool_name, &mut count);
            redact_opt_str(&mut p.tool_call_id, &mut count);
            if let Some(v) = &mut p.arguments {
                let (redacted, n) = redact_value(v);
                *v = redacted;
                count += n;
            }
        }
        Record::PartChunk(pc) => {
            let (redacted, n) = redact_text(&pc.text);
            pc.text = redacted;
            count += n;
        }
        Record::SessionEvent(se) => {
            let (redacted, n) = redact_text(&se.event_type);
            se.event_type = redacted;
            count += n;
            let (redacted, n) = redact_value(&se.data);
            se.data = redacted;
            count += n;
        }
        // ShardHeader/ShardFooter/MediaRef are archive-level, not ingest-level.
        Record::ShardHeader(_) | Record::ShardFooter(_) | Record::MediaRef(_) => {}
    }
    count
}

/// Redact an `Option<String>` field in place, returning the count of redactions.
fn redact_opt_str(field: &mut Option<String>, count: &mut usize) {
    if let Some(v) = field {
        let (redacted, n) = redact_text(v.as_str());
        *v = redacted;
        *count += n;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Synthetic secrets that match Kingfisher's built-in rule formats
    // (verified against kingfisher-scanner). All contain "snt" markers
    // to make them clearly non-credentials.
    const OPENAI_KEY: &str = "sk-snttestopenai12345678T3BlbkFJsnttestopenai9876543210";
    const GITHUB_TOKEN: &str = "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";

    #[test]
    fn redacts_openai_key() {
        let (out, n) = redact_text(&format!("key={OPENAI_KEY}"));
        assert!(out.contains("«redacted:"));
        assert!(!out.contains(OPENAI_KEY));
        assert!(n >= 1);
    }

    #[test]
    fn redacts_github_token() {
        let (out, n) = redact_text(GITHUB_TOKEN);
        assert!(out.contains("«redacted:"));
        assert!(!out.contains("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"));
        assert!(n >= 1);
    }

    #[test]
    fn redacts_secret_assignment() {
        let (out, n) = redact_text(&format!("OPENAI_API_KEY={OPENAI_KEY}"));
        assert!(out.contains("«redacted:"));
        assert!(n >= 1);
    }

    #[test]
    fn redacts_private_key_block() {
        let input =
            "-----BEGIN FAKE PRIVATE KEY-----\nRkFLRUtFWUZBS0VZ\n-----END FAKE PRIVATE KEY-----";
        let (out, n) = redact_text(input);
        assert!(out.contains("«redacted:"));
        assert!(!out.contains("RkFLRUtF"));
        assert!(n >= 1);
    }

    #[test]
    fn no_redaction_on_clean_text() {
        let (out, n) = redact_text("This is a clean message with no secrets.");
        assert_eq!(out, "This is a clean message with no secrets.");
        assert_eq!(n, 0);
    }

    #[test]
    fn redacts_multiple_secrets() {
        let input = format!("Keys: {OPENAI_KEY} and {GITHUB_TOKEN}");
        let (out, n) = redact_text(&input);
        assert!(out.contains("«redacted:"));
        assert!(!out.contains(OPENAI_KEY));
        assert!(!out.contains(GITHUB_TOKEN));
        assert!(n >= 2);
    }

    #[test]
    fn home_paths_preserved_by_default() {
        let (out, changed) = redact_home_paths("/home/dev/project/file.rs", true);
        assert_eq!(out, "/home/dev/project/file.rs");
        assert!(!changed);
    }

    #[test]
    fn home_paths_rewritten_when_disabled() {
        let (out, changed) = redact_home_paths("/home/dev/project/file.rs", false);
        assert_eq!(out, "~/project/file.rs");
        assert!(changed);
    }

    #[test]
    fn users_path_rewritten_when_disabled() {
        let (out, changed) = redact_home_paths("/Users/dev/project/file.rs", false);
        assert_eq!(out, "~/project/file.rs");
        assert!(changed);
    }

    #[test]
    fn redacts_strings_inside_json_values() {
        let input = serde_json::json!({
            "command": format!("curl -H 'Authorization: Bearer {GITHUB_TOKEN}' x"),
            "nested": ["clean", format!("key={OPENAI_KEY}")],
            "count": 3,
        });
        let (out, n) = redact_value(&input);
        assert!(n >= 2, "expected >= 2 redactions, got {n}");
        let text = out.to_string();
        assert!(!text.contains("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"));
        assert!(!text.contains(OPENAI_KEY));
        assert!(text.contains("«redacted:"));
        // Non-strings untouched.
        assert_eq!(out["count"], serde_json::json!(3));
    }

    #[test]
    fn redact_value_leaves_clean_structures_alone() {
        let input = serde_json::json!({"a": [1, 2, {"b": true}]});
        let (out, n) = redact_value(&input);
        assert_eq!(n, 0);
        assert_eq!(out, input);
    }

    #[test]
    fn scanner_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<SecretScanner>();
    }
}
