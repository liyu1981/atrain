//! Secret redaction (doc/plan.md §12).
//!
//! Default-on, applied to record text before storage. Built-in patterns cover
//! provider keys, GitHub/GitLab tokens, AWS keys, auth headers, and private
//! key blocks. Replacement is stable and typed (`«redacted:kind»`) so queries
//! can count redactions without exposing values.

use regex::Regex;

/// A redaction pattern: matches a secret and names the redaction kind.
struct Pattern {
    kind: &'static str,
    re: Regex,
}

fn build_patterns() -> Vec<Pattern> {
    vec![
        // OpenAI / Anthropic / generic provider keys.
        Pattern {
            kind: "openai_key",
            re: Regex::new(r"sk-(?:or-v1-)?[A-Za-z0-9_-]{20,}").unwrap(),
        },
        // GitHub tokens.
        Pattern {
            kind: "github_token",
            re: Regex::new(r"gh[pousr]_[A-Za-z0-9]{20,}").unwrap(),
        },
        Pattern {
            kind: "github_pat",
            re: Regex::new(r"github_pat_[A-Za-z0-9_]{20,}").unwrap(),
        },
        // GitLab tokens.
        Pattern {
            kind: "gitlab_token",
            re: Regex::new(r"glpat-[A-Za-z0-9_-]{20,}").unwrap(),
        },
        // AWS access key IDs (the regex crate has no lookaround; rely on word
        // boundaries and length instead).
        Pattern {
            kind: "aws_access_key",
            re: Regex::new(r"\bAKIA[A-Z0-9]{16}\b").unwrap(),
        },
        // Bearer / Authorization header values.
        Pattern {
            kind: "bearer_token",
            re: Regex::new(r"(?i)bearer\s+[A-Za-z0-9._~+/=-]{16,}").unwrap(),
        },
        // *_API_KEY= / *_TOKEN= / *_SECRET= assignments.
        Pattern {
            kind: "secret_assignment",
            re: Regex::new(r"(?i)\b[A-Z0-9_]*(?:API_KEY|TOKEN|SECRET)\s*=\s*\S+").unwrap(),
        },
        // Private key blocks.
        Pattern {
            kind: "private_key",
            re: Regex::new(
                r"-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z ]*PRIVATE KEY-----",
            )
            .unwrap(),
        },
    ]
}

thread_local! {
    static PATTERNS: Vec<Pattern> = build_patterns();
}

/// Redact secrets from `text`. Returns the redacted text and the number of
/// redactions performed.
pub fn redact_text(text: &str) -> (String, usize) {
    PATTERNS.with(|patterns| {
        let mut out = text.to_string();
        let mut count = 0usize;
        for p in patterns {
            let replaced = p.re.replace_all(&out, format!("«redacted:{}»", p.kind));
            // Only count NEW redactions (avoid double-counting nested).
            count += count_matches(&out, &p.re);
            out = replaced.into_owned();
        }
        (out, count)
    })
}

fn count_matches(text: &str, re: &Regex) -> usize {
    re.find_iter(text).count()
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
pub fn redact_value(value: &serde_json::Value) -> (serde_json::Value, usize) {
    use serde_json::Value;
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
                if let serde_json::Value::String(key) = rk {
                    out.insert(key, rv);
                }
            }
            (Value::Object(out), count)
        }
        // Numbers, booleans, null: nothing to redact.
        other => (other.clone(), 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_openai_key() {
        let (out, n) = redact_text("key=sk-FAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKE");
        assert!(out.contains("«redacted:openai_key»"));
        assert!(!out.contains("sk-FAKE"));
        assert_eq!(n, 1);
    }

    #[test]
    fn redacts_openrouter_key() {
        let (out, n) = redact_text("sk-or-v1-FAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKE");
        assert!(out.contains("«redacted:openai_key»"));
        assert_eq!(n, 1);
    }

    #[test]
    fn redacts_github_token() {
        let (out, n) = redact_text("ghp_FAKETOKENFAKETOKENFAKE123");
        assert!(out.contains("«redacted:github_token»"));
        assert_eq!(n, 1);
    }

    #[test]
    fn redacts_bearer_token() {
        let (out, n) = redact_text("Authorization: Bearer FAKEBEARERTOKEN123456");
        assert!(out.contains("«redacted:bearer_token»"));
        assert_eq!(n, 1);
    }

    #[test]
    fn redacts_secret_assignment() {
        let (out, n) = redact_text("OPENAI_API_KEY=sk-abc123def456ghi789jkl000mno");
        // Both the assignment and the inner key may match.
        assert!(out.contains("«redacted:"));
        assert!(n >= 1);
    }

    #[test]
    fn redacts_private_key_block() {
        let input =
            "-----BEGIN FAKE PRIVATE KEY-----\nRkFLRUtFWUZBS0VZ\n-----END FAKE PRIVATE KEY-----";
        let (out, n) = redact_text(input);
        assert!(out.contains("«redacted:private_key»"));
        assert!(!out.contains("RkFLRUtF"));
        assert_eq!(n, 1);
    }

    #[test]
    fn no_redaction_on_clean_text() {
        let (out, n) = redact_text("This is a clean message with no secrets.");
        assert_eq!(out, "This is a clean message with no secrets.");
        assert_eq!(n, 0);
    }

    #[test]
    fn redacts_multiple_secrets() {
        let input =
            "Keys: sk-FAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKE and ghp_FAKETOKENFAKETOKENFAKE123";
        let (out, n) = redact_text(input);
        assert!(out.contains("«redacted:openai_key»"));
        assert!(out.contains("«redacted:github_token»"));
        assert_eq!(n, 2);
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
            "command": "curl -H \'Authorization: Bearer FAKEBEARERTOKEN123456\' x",
            "nested": ["clean", "key=sk-FAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKE"],
            "count": 3,
        });
        let (out, n) = redact_value(&input);
        assert!(n >= 2, "expected >= 2 redactions, got {n}");
        let text = out.to_string();
        assert!(!text.contains("FAKEBEARERTOKEN"));
        assert!(!text.contains("sk-FAKE"));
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
}
