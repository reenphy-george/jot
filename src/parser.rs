//! Turns a dictated note into tasks.
//! Tries the chosen provider, then any other provider with a saved key, then simple splitting.
//! Blocking: call it from a worker thread.

use chrono::Local;
use regex::Regex;
use serde_json::{json, Value};
use std::sync::LazyLock;
use std::time::Duration;

#[derive(Clone, Default)]
pub struct Keys {
    pub groq: String,
    pub grok: String,
    pub claude: String,
    pub groq_model: String,
    pub grok_model: String,
}

pub struct Parsed {
    pub titles: Vec<String>,
    pub engine: &'static str,
}

const CLAUDE_MODEL: &str = "claude-haiku-5-5";

pub fn parse(text: &str, provider: &str, keys: &Keys) -> Parsed {
    let mut order = vec![provider];
    order.extend(crate::settings::PROVIDERS.iter().filter(|p| **p != provider));

    for p in order {
        let result = match p {
            "Groq" if !keys.groq.is_empty() => openai_compatible(
                text,
                "https://api.groq.com/openai/v1/chat/completions",
                &keys.groq,
                non_empty(&keys.groq_model, "openai/gpt-oss-120b"),
            )
            .map(|t| (t, "Groq")),
            "Grok (xAI)" if !keys.grok.is_empty() => openai_compatible(
                text,
                "https://api.x.ai/v1/chat/completions",
                &keys.grok,
                non_empty(&keys.grok_model, "grok-4.3"),
            )
            .map(|t| (t, "Grok")),
            "Claude" if !keys.claude.is_empty() => claude(text, &keys.claude).map(|t| (t, "Claude")),
            _ => continue,
        };
        match result {
            Ok((titles, engine)) if !titles.is_empty() => return Parsed { titles, engine },
            Ok(_) => eprintln!("jot: {p} returned no tasks"),
            Err(e) => eprintln!("jot: {p} failed: {e}"),
        }
    }
    Parsed { titles: heuristic(text), engine: "simple splitting" }
}

fn non_empty<'a>(s: &'a str, fallback: &'a str) -> &'a str {
    if s.trim().is_empty() { fallback } else { s.trim() }
}

fn agent() -> ureq::Agent {
    ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(30)))
            .http_status_as_error(false)
            .build(),
    )
}

fn instructions() -> String {
    let now = Local::now();
    format!(
        "You turn a person's dictated note into a clean list of pending tasks.\n\
         Today is {}, {}.\n\
         - One task per distinct action. Split run-on speech. Drop filler such as \"um\", \"I need to\", \"remind me to\".\n\
         - title: a short imperative phrase starting with a verb, capitalised, no trailing period. Keep names and numbers exactly.\n\
         - Keep every detail the person said in the title, including any day, date or time exactly as said (\"Prepare a document for tomorrow's stand-up\", \"Call the bank at 11\"). Do not convert or remove them.\n\
         - If nothing actionable was said, return no tasks.",
        now.format("%A"),
        now.format("%Y-%m-%d")
    )
}

fn user_prompt(text: &str) -> String {
    format!(
        "Return only a JSON array like [{{\"title\":\"Call the bank tomorrow at 11\"}}]. No other text.\n\n\
         Dictated note:\n\"\"\"\n{text}\n\"\"\""
    )
}

// Groq and Grok both use the OpenAI chat-completions format.
fn openai_compatible(text: &str, endpoint: &str, key: &str, model: &str) -> Result<Vec<String>, String> {
    let body = json!({
        "model": model,
        "temperature": 0.2,
        "messages": [
            {"role": "system", "content": instructions()},
            {"role": "user", "content": user_prompt(text)},
        ],
    });
    let reply = post_json(endpoint, &[("Authorization", &format!("Bearer {}", key.trim()))], &body)?;
    let content = reply["choices"][0]["message"]["content"]
        .as_str()
        .ok_or("unexpected response")?;
    Ok(parse_json_titles(content))
}

// Claude, over the Messages API. Structured output guarantees the reply is valid JSON.
fn claude(text: &str, key: &str) -> Result<Vec<String>, String> {
    let body = json!({
        "model": CLAUDE_MODEL,
        "max_tokens": 4096,
        "system": instructions(),
        "messages": [{
            "role": "user",
            "content": format!("Dictated note:\n\"\"\"\n{text}\n\"\"\""),
        }],
        "output_config": {
            "effort": "low",
            "format": {
                "type": "json_schema",
                "schema": {
                    "type": "object",
                    "properties": {
                        "tasks": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "properties": {"title": {"type": "string"}},
                                "required": ["title"],
                                "additionalProperties": false
                            }
                        }
                    },
                    "required": ["tasks"],
                    "additionalProperties": false
                }
            }
        }
    });
    let reply = post_json(
        "https://api.anthropic.com/v1/messages",
        &[("x-api-key", key.trim()), ("anthropic-version", "2026-10-21")],
        &body,
    )?;
    match reply["stop_reason"].as_str() {
        Some("refusal") => return Err("Claude declined this request".into()),
        Some("max_tokens") => return Err("reply was cut off".into()),
        _ => {}
    }
    let text: String = reply["content"]
        .as_array()
        .ok_or("unexpected response")?
        .iter()
        .filter(|b| b["type"] == "text")
        .filter_map(|b| b["text"].as_str())
        .collect();
    Ok(parse_json_titles(&text))
}

fn post_json(url: &str, headers: &[(&str, &str)], body: &Value) -> Result<Value, String> {
    let mut req = agent().post(url).header("Content-Type", "application/json");
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let mut resp = req.send_json(body).map_err(|e| e.to_string())?;
    let status = resp.status().as_u16();
    let text = resp.body_mut().read_to_string().map_err(|e| e.to_string())?;
    if status != 200 {
        let detail: String = text.chars().take(300).collect();
        return Err(format!("HTTP {status}: {detail}"));
    }
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

/// Accepts `[{"title": ...}]` or `{"tasks": [{"title": ...}]}`, possibly wrapped in other text.
pub fn parse_json_titles(reply: &str) -> Vec<String> {
    let value: Option<Value> = serde_json::from_str(reply.trim()).ok().or_else(|| {
        let (a, b) = (reply.find('[')?, reply.rfind(']')?);
        (a < b).then(|| serde_json::from_str(&reply[a..=b]).ok()).flatten()
    });
    let items = match &value {
        Some(Value::Array(a)) => a.clone(),
        Some(Value::Object(o)) => o.get("tasks").and_then(|t| t.as_array()).cloned().unwrap_or_default(),
        _ => return Vec::new(),
    };
    items
        .iter()
        .filter_map(|i| i["title"].as_str().or_else(|| i.as_str()))
        .map(clean_title)
        .filter(|t| !t.is_empty())
        .collect()
}

fn clean_title(t: &str) -> String {
    t.trim().chars().take(200).collect()
}

// Fallback: split sentences and drop filler.

static JOINERS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(and then|after that|also)\b").unwrap());
static FILLER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^(?:(?:and|so|um+|uh+|okay|ok)[ ,]+)*(?:i need to|i have to|i should|i must|i want to|remind me to|don't forget to)\s+",
    )
    .unwrap()
});

pub fn heuristic(text: &str) -> Vec<String> {
    let joined = JOINERS.replace_all(text, ".");
    joined
        .split(['.', ';', '!', '?', '\n'])
        .filter_map(|piece| {
            let s = piece.trim();
            let s = FILLER.replace(s, "");
            let s = s.trim().trim_end_matches(',').trim();
            if s.chars().count() <= 2 {
                return None;
            }
            let mut c = s.chars();
            let first = c.next()?;
            Some(clean_title(&(first.to_uppercase().collect::<String>() + c.as_str())))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_sentences_and_drops_filler() {
        let t = heuristic("Um, I need to call the bank tomorrow at 11. And then send Ravi the deck. ok");
        assert_eq!(t, vec!["Call the bank tomorrow at 11", "Send Ravi the deck"]);
    }

    #[test]
    fn reads_json_shapes() {
        assert_eq!(parse_json_titles(r#"Sure: [{"title":"A"},{"title":"B"}]"#), vec!["A", "B"]);
        assert_eq!(parse_json_titles(r#"{"tasks":[{"title":"C"}]}"#), vec!["C"]);
        assert!(parse_json_titles("no json").is_empty());
    }
}
