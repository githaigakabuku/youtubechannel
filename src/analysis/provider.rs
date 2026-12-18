use crate::AppState;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::hash_map::DefaultHasher,
    fs,
    hash::{Hash, Hasher},
    io::Write,
    path::Path,
    process::{Command, Stdio},
};
use uuid::Uuid;

const SCOUT_PROMPT: &str = include_str!("../../agents/shorts/moment-scout.md");
const HOOK_PROMPT: &str = include_str!("../../agents/shorts/hook-writer.md");
const MAX_OUTPUT_TOKENS: u32 = 1000;
const MAX_CANDIDATES_PER_WINDOW: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ProviderKind {
    OpenAi,
    Gemini,
    Groq,
    OpenRouter,
    Ollama,
}
impl ProviderKind {
    pub(super) fn parse(value: &str) -> Option<Self> {
        match value {
            "openai" => Some(Self::OpenAi),
            "gemini" => Some(Self::Gemini),
            "groq" => Some(Self::Groq),
            "openrouter" => Some(Self::OpenRouter),
            "ollama" => Some(Self::Ollama),
            _ => None,
        }
    }
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::OpenAi => "openai",
            Self::Gemini => "gemini",
            Self::Groq => "groq",
            Self::OpenRouter => "openrouter",
            Self::Ollama => "ollama",
        }
    }
    pub(super) fn default_model(self) -> &'static str {
        match self {
            Self::OpenAi => "gpt-6.2-sol",
            Self::Gemini => "gemini-4-hydrogen",
            Self::Groq => "openai/gpt-oss-20b",
            Self::OpenRouter => "google/gemma-4-26b-a4b:free",
            Self::Ollama => "qwen2.5:3b",
        }
    }
    fn key_env(self) -> &'static str {
        match self {
            Self::OpenAi => "OPENAI_API_KEY",
            Self::Gemini => "GEMINI_API_KEY",
            Self::Groq => "GROQ_API_KEY",
            Self::OpenRouter => "OPENROUTER_API_KEY",
            Self::Ollama => "",
        }
    }
    fn model_env(self) -> &'static str {
        match self {
            Self::OpenAi => "OPENAI_MODEL",
            Self::Gemini => "GEMINI_MODEL",
            Self::Groq => "GROQ_MODEL",
            Self::OpenRouter => "OPENROUTER_MODEL",
            Self::Ollama => "OLLAMA_MODEL",
        }
    }
}

#[derive(Clone)]
pub(super) struct RuntimeConfig {
    pub(super) provider: ProviderKind,
    pub(super) api_key: String,
    pub(super) model: String,
    pub(super) max_cost_usd: f64,
}

#[derive(Debug)]
pub(super) enum ProviderError {
    NotConfigured,
    Other(String),
}
impl std::fmt::Display for ProviderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotConfigured => write!(f, "AI provider configuration is incomplete"),
            Self::Other(error) => f.write_str(error),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SuggestedCandidate {
    start_ms: i64,
    end_ms: i64,
    score: f64,
    why_watch: String,
    #[serde(default)]
    hook: String,
    context_needed: String,
}
#[derive(Deserialize)]
struct CandidateResponse {
    candidates: Vec<SuggestedCandidate>,
}
#[derive(Deserialize)]
struct HookResponse {
    hook: String,
}
#[derive(Deserialize)]
struct TokenUsage {
    input_tokens: u64,
    output_tokens: u64,
}
#[derive(Deserialize)]
struct TranscriptCue {
    start_ms: i64,
    end_ms: i64,
    #[serde(default)]
    text: String,
}

pub(super) fn discover_candidates(
    state: &AppState,
    job_id: &str,
    source_id: &str,
    job_dir: &Path,
) -> Result<(), ProviderError> {
    let Some(scout_config) = configured_provider(state, "moment-scout", None)? else {
        return Err(ProviderError::NotConfigured);
    };
    let hook_config = configured_provider(state, "hook-writer", Some(scout_config.provider))?
        .unwrap_or_else(|| scout_config.clone());
    let max_cost = scout_config.max_cost_usd.min(hook_config.max_cost_usd);
    let input_rate = env_rate("YOUCASH_AI_INPUT_USD_PER_MILLION", 2.0)?;
    let output_rate = env_rate("YOUCASH_AI_OUTPUT_USD_PER_MILLION", 10.0)?;
    let chunks: Vec<(u32, i64, i64, String)> = {
        let db = state
            .db()
            .map_err(|e| ProviderError::Other(e.to_string()))?;
        let mut query = db.prepare("SELECT chunk_index,start_ms,end_ms,segments_json FROM transcription_chunks WHERE source_id=?1 ORDER BY chunk_index").map_err(|e| ProviderError::Other(e.to_string()))?;
        let rows = query
            .query_map([source_id], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .map_err(|e| ProviderError::Other(e.to_string()))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| ProviderError::Other(e.to_string()))?
    };
    if chunks.is_empty() {
        return Err(ProviderError::Other(
            "No transcript chunks are available for candidate discovery".into(),
        ));
    }
    state
        .db()
        .map_err(|e| ProviderError::Other(e.to_string()))?
        .execute("DELETE FROM candidates WHERE analysis_job_id=?1", [job_id])
        .map_err(|e| ProviderError::Other(e.to_string()))?;
    let initial_cost: f64 = state
        .db()
        .map_err(|e| ProviderError::Other(e.to_string()))?
        .query_row(
            "SELECT ai_cost_usd FROM analysis_jobs WHERE id=?1",
            [job_id],
            |r| r.get(0),
        )
        .map_err(|e| ProviderError::Other(e.to_string()))?;
    let mut total_cost = initial_cost;
    let windows_dir = job_dir.join("windows");
    fs::create_dir_all(&windows_dir).map_err(io_error)?;
    let mut accepted = Vec::new();
    for (chunk_index, window_start, window_end, segments_json) in chunks {
        let transcript = format_window(window_start, window_end, &segments_json)?;
        if transcript.trim().is_empty() {
            continue;
        }
        let scout_input = format!(
            "Find moments in this source window ({window_start}–{window_end} ms):\n\n{transcript}"
        );
        let response_text = invoke_agent(
            state,
            job_id,
            &windows_dir,
            scout_config.provider,
            &scout_config.api_key,
            &scout_config.model,
            max_cost,
            &mut total_cost,
            "moment-scout",
            SCOUT_PROMPT,
            &scout_input,
            &candidate_schema(),
            MAX_OUTPUT_TOKENS,
            input_rate,
            output_rate,
            chunk_index,
        )?;
        let parsed: CandidateResponse = serde_json::from_str(&response_text).map_err(|e| {
            ProviderError::Other(format!("Candidate response JSON was invalid: {e}"))
        })?;
        let cues: Vec<TranscriptCue> = serde_json::from_str(&segments_json).unwrap_or_default();
        for mut candidate in parsed
            .candidates
            .into_iter()
            .take(MAX_CANDIDATES_PER_WINDOW)
        {
            if !candidate.score.is_finite() || candidate.score < 0.0 || candidate.score > 1.0 {
                continue;
            }
            if candidate.start_ms < window_start
                || candidate.end_ms > window_end
                || candidate.end_ms <= candidate.start_ms
            {
                continue;
            }
            snap_to_transcript(&mut candidate, &cues);
            if !(20_000..=90_000).contains(&(candidate.end_ms - candidate.start_ms)) {
                continue;
            }
            let context = format_candidate_context(&candidate, &cues);
            accepted.push((candidate, context));
        }
    }
    accepted.sort_by(|a, b| b.0.score.total_cmp(&a.0.score));
    let mut final_candidates = Vec::new();
    for (candidate, context) in accepted {
        if final_candidates
            .iter()
            .any(|prior: &(SuggestedCandidate, String)| overlaps(&prior.0, &candidate))
        {
            continue;
        }
        final_candidates.push((candidate, context));
        if final_candidates.len() == 10 {
            break;
        }
    }
    for (mut candidate, context) in final_candidates {
        let hook_input = format!(
            "Candidate: {}–{} ms\nReason: {}\nContext needed: {}\nTranscript excerpt:\n{}",
            candidate.start_ms,
            candidate.end_ms,
            candidate.why_watch,
            candidate.context_needed,
            context
        );
        let hook_output = invoke_agent(
            state,
            job_id,
            &windows_dir,
            hook_config.provider,
            &hook_config.api_key,
            &hook_config.model,
            max_cost,
            &mut total_cost,
            "hook-writer",
            HOOK_PROMPT,
            &hook_input,
            &hook_schema(),
            160,
            input_rate,
            output_rate,
            candidate.start_ms as u32,
        )?;
        let hook: HookResponse = serde_json::from_str(&hook_output)
            .map_err(|e| ProviderError::Other(format!("Hook response JSON was invalid: {e}")))?;
        let hook = hook.hook.trim();
        if hook.is_empty() || hook.chars().count() > 120 {
            return Err(ProviderError::Other(
                "Hook Writer returned an empty or overlong hook".into(),
            ));
        }
        candidate.hook = hook.to_string();
        let db = state
            .db()
            .map_err(|error| ProviderError::Other(error.to_string()))?;
        db.execute("INSERT INTO candidates (id,analysis_job_id,source_id,start_ms,end_ms,score,why_watch,hook,context_needed,status,provider,created_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,'proposed',?10,?11)",params![Uuid::new_v4().to_string(),job_id,source_id,candidate.start_ms,candidate.end_ms,candidate.score,candidate.why_watch,candidate.hook,candidate.context_needed,format!("{}:{}+{}:{}",scout_config.provider.as_str(),scout_config.model,hook_config.provider.as_str(),hook_config.model),crate::now()]).map_err(|e| ProviderError::Other(e.to_string()))?;
    }
    Ok(())
}

fn snap_to_transcript(candidate: &mut SuggestedCandidate, cues: &[TranscriptCue]) {
    if let Some(start) = cues
        .iter()
        .filter(|cue| {
            cue.start_ms <= candidate.start_ms && (candidate.start_ms - cue.start_ms) <= 8_000
        })
        .max_by_key(|cue| cue.start_ms)
    {
        candidate.start_ms = start.start_ms;
    }
    if let Some(end) = cues
        .iter()
        .filter(|cue| cue.end_ms >= candidate.end_ms && (cue.end_ms - candidate.end_ms) <= 8_000)
        .min_by_key(|cue| cue.end_ms)
    {
        candidate.end_ms = end.end_ms;
    }
}

fn env_rate(name: &str, default: f64) -> Result<f64, ProviderError> {
    match std::env::var(name) {
        Ok(value) => value
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite() && *n >= 0.0)
            .ok_or_else(|| ProviderError::Other(format!("{name} must be a non-negative number"))),
        Err(_) => Ok(default),
    }
}
fn overlaps(a: &SuggestedCandidate, b: &SuggestedCandidate) -> bool {
    a.start_ms < b.end_ms && b.start_ms < a.end_ms
}
fn cache_key(provider: ProviderKind, model: &str, agent: &str, prompt: &str, text: &str) -> String {
    let mut h = DefaultHasher::new();
    provider.as_str().hash(&mut h);
    model.hash(&mut h);
    agent.hash(&mut h);
    prompt.hash(&mut h);
    text.hash(&mut h);
    format!("{:016x}", h.finish())
}
fn format_window(start: i64, end: i64, serialized: &str) -> Result<String, ProviderError> {
    let rows: Vec<Value> = serde_json::from_str(serialized)
        .map_err(|e| ProviderError::Other(format!("Transcript chunk JSON is invalid: {e}")))?;
    let mut text = String::new();
    for item in rows {
        let begin = item["start_ms"].as_i64().unwrap_or(start);
        let finish = item["end_ms"].as_i64().unwrap_or(begin);
        let line = item["text"].as_str().unwrap_or("").trim();
        if !line.is_empty() {
            text.push_str(&format!("[{begin}-{finish}] {line}\n"));
        }
    }
    Ok(format!(
        "SOURCE WINDOW: {start} to {end} milliseconds\nTRANSCRIPT:\n{text}"
    ))
}

fn candidate_schema() -> Value {
    json!({
        "type":"object",
        "properties":{"candidates":{"type":"array","items":{"type":"object","properties":{
            "start_ms":{"type":"integer"},
            "end_ms":{"type":"integer"},
            "score":{"type":"number"},
            "why_watch":{"type":"string"},
            "context_needed":{"type":"string"}
        },"required":["start_ms","end_ms","score","why_watch","context_needed"],"additionalProperties":false}}},
        "required":["candidates"],
        "additionalProperties":false
    })
}
fn hook_schema() -> Value {
    json!({"type":"object","properties":{"hook":{"type":"string"}},"required":["hook"],"additionalProperties":false})
}
fn format_candidate_context(candidate: &SuggestedCandidate, cues: &[TranscriptCue]) -> String {
    let rows = cues
        .iter()
        .filter(|cue| {
            cue.end_ms >= candidate.start_ms.saturating_sub(8_000)
                && cue.start_ms <= candidate.end_ms.saturating_add(8_000)
        })
        .map(|cue| format!("[{}-{}] {}", cue.start_ms, cue.end_ms, cue.text.trim()))
        .collect::<Vec<_>>();
    rows.join("\n")
}

pub(super) fn configured_provider(
    state: &AppState,
    agent_id: &str,
    fallback_provider: Option<ProviderKind>,
) -> Result<Option<RuntimeConfig>, ProviderError> {
    let configs = state
        .provider_configs
        .lock()
        .map_err(|_| ProviderError::Other("Provider settings lock was poisoned".into()))?;
    let config = configs
        .get(agent_id)
        .or_else(|| configs.get("default"))
        .or_else(|| {
            (agent_id == "hook-writer")
                .then(|| configs.get("moment-scout"))
                .flatten()
        });
    if let Some(config) = config {
        let provider = ProviderKind::parse(&config.provider)
            .ok_or_else(|| ProviderError::Other("Configured provider is invalid".into()))?;
        return Ok(Some(RuntimeConfig {
            provider,
            api_key: config.api_key.clone(),
            model: config.model.clone(),
            max_cost_usd: config.max_cost_usd,
        }));
    }
    drop(configs);

    let max_cost_usd = std::env::var("YOUCASH_AI_MAX_COST_USD")
        .ok()
        .and_then(|value| value.parse::<f64>().ok())
        .filter(|value| value.is_finite() && *value > 0.0);
    let Some(max_cost_usd) = max_cost_usd else {
        return Ok(None);
    };
    let providers = fallback_provider
        .map(|provider| vec![provider])
        .unwrap_or_else(|| {
            vec![
                ProviderKind::OpenAi,
                ProviderKind::Gemini,
                ProviderKind::Groq,
                ProviderKind::OpenRouter,
            ]
        });
    for provider in providers {
        let Some(api_key) = std::env::var(provider.key_env())
            .ok()
            .filter(|value| !value.trim().is_empty())
        else {
            continue;
        };
        let model = match std::env::var(provider.model_env()) {
            Ok(value) if valid_model(&value) => value,
            Ok(_) => {
                return Err(ProviderError::Other(format!(
                    "{} must be a valid model ID",
                    provider.model_env()
                )))
            }
            Err(std::env::VarError::NotPresent) => provider.default_model().to_string(),
            Err(error) => {
                return Err(ProviderError::Other(format!(
                    "Could not read {}: {error}",
                    provider.model_env()
                )))
            }
        };
        return Ok(Some(RuntimeConfig {
            provider,
            api_key,
            model,
            max_cost_usd,
        }));
    }
    Ok(None)
}

fn valid_model(model: &str) -> bool {
    !model.trim().is_empty()
        && model.len() <= 128
        && model
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || "._:/-".contains(character))
}

#[allow(clippy::too_many_arguments)]
fn invoke_agent(
    state: &AppState,
    job_id: &str,
    windows_dir: &Path,
    provider: ProviderKind,
    api_key: &str,
    model: &str,
    max_cost: f64,
    total_cost: &mut f64,
    agent_id: &str,
    system_prompt: &str,
    user_input: &str,
    schema: &Value,
    max_output_tokens: u32,
    input_rate: f64,
    output_rate: f64,
    sequence: u32,
) -> Result<String, ProviderError> {
    let (input_rate, output_rate) = if provider == ProviderKind::Ollama {
        (0.0, 0.0)
    } else {
        (input_rate, output_rate)
    };
    let system_prompt = load_agent_prompt(state, agent_id, system_prompt)?;
    let key = cache_key(provider, model, agent_id, &system_prompt, user_input);
    let cached: Option<String> = state
        .db()
        .map_err(|error| ProviderError::Other(error.to_string()))?
        .query_row(
            "SELECT response_json FROM candidate_window_cache WHERE cache_key=?1",
            [&key],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| ProviderError::Other(error.to_string()))?;
    if let Some(response) = cached {
        return Ok(response);
    }

    let estimated_input = ((system_prompt.len() + user_input.len()) as u64 / 3).saturating_add(1);
    let estimated_cost = estimated_input as f64 * input_rate / 1_000_000.0
        + max_output_tokens as f64 * output_rate / 1_000_000.0;
    if *total_cost + estimated_cost > max_cost {
        return Err(ProviderError::Other(format!(
            "AI spend ceiling reached at ${total_cost:.4}; increase YOUCASH_AI_MAX_COST_USD only if you approve the higher limit"
        )));
    }
    let body = request_body(
        provider,
        model,
        &system_prompt,
        user_input,
        schema,
        max_output_tokens,
    );
    let request_path = windows_dir.join(format!("{agent_id}-{sequence:04}-{key}-request.json"));
    fs::write(
        &request_path,
        serde_json::to_vec(&body).map_err(|error| ProviderError::Other(error.to_string()))?,
    )
    .map_err(io_error)?;
    let raw = call_provider(provider, api_key, model, &request_path)?;
    let usage = extract_usage(provider, &raw).unwrap_or(TokenUsage {
        input_tokens: estimated_input,
        output_tokens: max_output_tokens as u64,
    });
    let cost = usage.input_tokens as f64 * input_rate / 1_000_000.0
        + usage.output_tokens as f64 * output_rate / 1_000_000.0;
    *total_cost += cost;
    let response_text = extract_response_text(provider, &raw)?;
    let db = state
        .db()
        .map_err(|error| ProviderError::Other(error.to_string()))?;
    db.execute(
        "UPDATE analysis_jobs SET ai_cost_usd=?1,updated_at=?2 WHERE id=?3",
        params![*total_cost, crate::now(), job_id],
    )
    .map_err(|error| ProviderError::Other(error.to_string()))?;
    if *total_cost > max_cost {
        return Err(ProviderError::Other(format!(
            "AI spend estimate reached ${total_cost:.4}, exceeding the configured ceiling of ${max_cost:.4}"
        )));
    }
    db.execute(
        "INSERT OR REPLACE INTO candidate_window_cache (cache_key,response_json,provider,input_tokens,output_tokens,cost_usd,created_at) VALUES (?1,?2,?3,?4,?5,?6,?7)",
        params![
            key,
            response_text,
            format!("{}:{model}:{agent_id}", provider.as_str()),
            usage.input_tokens as i64,
            usage.output_tokens as i64,
            cost,
            crate::now()
        ],
    )
    .map_err(|error| ProviderError::Other(error.to_string()))?;
    Ok(response_text)
}

fn request_body(
    provider: ProviderKind,
    model: &str,
    system_prompt: &str,
    user_input: &str,
    schema: &Value,
    max_output_tokens: u32,
) -> Value {
    match provider {
        ProviderKind::OpenAi => json!({
            "model": model,
            "store": false,
            "max_output_tokens": max_output_tokens,
            "input": [
                {"role":"system","content":[{"type":"input_text","text":system_prompt}]},
                {"role":"user","content":[{"type":"input_text","text":user_input}]}
            ],
            "text":{"format":{"type":"json_schema","name":"agent_result","strict":true,"schema":schema}}
        }),
        ProviderKind::Gemini => json!({
            "systemInstruction":{"parts":[{"text":system_prompt}]},
            "contents":[{"role":"user","parts":[{"text":user_input}]}],
            "generationConfig":{
                "maxOutputTokens":max_output_tokens,
                "responseMimeType":"application/json",
                "responseSchema":gemini_schema(schema)
            }
        }),
        ProviderKind::Groq | ProviderKind::OpenRouter => json!({
            "model":model,
            "messages":[
                {"role":"system","content":format!("{system_prompt}\nReturn JSON matching this schema: {schema}")},
                {"role":"user","content":user_input}
            ],
            "max_tokens":max_output_tokens,
            "response_format":{"type":"json_object"}
        }),
        ProviderKind::Ollama => json!({
            "model":model,
            "stream":false,
            "keep_alive":"2m",
            "format":schema,
            "options":{"num_ctx":4096,"num_predict":max_output_tokens,"temperature":0.2},
            "messages":[
                {"role":"system","content":system_prompt},
                {"role":"user","content":user_input}
            ]
        }),
    }
}

fn load_agent_prompt(
    state: &AppState,
    agent_id: &str,
    fallback: &str,
) -> Result<String, ProviderError> {
    let path = state
        .root
        .join("agents")
        .join("shorts")
        .join(format!("{agent_id}.md"));
    match fs::read_to_string(&path) {
        Ok(prompt) if !prompt.trim().is_empty() => Ok(prompt),
        Ok(_) => Err(ProviderError::Other(format!(
            "Agent instruction file is empty: {}",
            path.display()
        ))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(fallback.to_string()),
        Err(error) => Err(ProviderError::Other(format!(
            "Could not read agent instruction file {}: {error}",
            path.display()
        ))),
    }
}

fn gemini_schema(schema: &Value) -> Value {
    match schema {
        Value::Object(object) => {
            let mut converted = serde_json::Map::new();
            for (key, value) in object {
                if key == "additionalProperties" {
                    continue;
                }
                let value = if key == "type" {
                    value
                        .as_str()
                        .map(|kind| Value::String(kind.to_ascii_uppercase()))
                        .unwrap_or_else(|| value.clone())
                } else {
                    gemini_schema(value)
                };
                converted.insert(key.clone(), value);
            }
            Value::Object(converted)
        }
        Value::Array(values) => Value::Array(values.iter().map(gemini_schema).collect()),
        value => value.clone(),
    }
}

fn provider_url(provider: ProviderKind, model: &str) -> String {
    match provider {
        ProviderKind::OpenAi => "https://api.openai.com/v1/responses".into(),
        ProviderKind::Gemini => format!(
            "https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent"
        ),
        ProviderKind::Groq => "https://api.groq.com/openai/v1/chat/completions".into(),
        ProviderKind::OpenRouter => "https://openrouter.ai/api/v1/chat/completions".into(),
        ProviderKind::Ollama => std::env::var("YOUCASH_OLLAMA_URL")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| "http://127.0.0.1:11434/api/chat".into()),
    }
}

fn curl_quote(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

fn call_provider(
    provider: ProviderKind,
    api_key: &str,
    model: &str,
    request_path: &Path,
) -> Result<Value, ProviderError> {
    let mut child = Command::new("curl")
        .args(["--config", "-", "--data-binary"])
        .arg(format!("@{}", request_path.display()))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| ProviderError::Other(format!("Could not start curl: {error}")))?;
    let config = match provider {
        ProviderKind::Ollama => format!(
            "url = \"{}\"\nheader = \"Content-Type: application/json\"\nsilent\nshow-error\nfail-with-body\nmax-time = 600\n",
            curl_quote(&provider_url(provider, model))
        ),
        ProviderKind::Gemini => format!(
            "url = \"{}\"\nheader = \"x-goog-api-key: {}\"\nheader = \"Content-Type: application/json\"\nsilent\nshow-error\nfail-with-body\nmax-time = 180\n",
            curl_quote(&provider_url(provider, model)),
            curl_quote(api_key)
        ),
        _ => format!(
            "url = \"{}\"\nheader = \"Authorization: Bearer {}\"\nheader = \"Content-Type: application/json\"\nsilent\nshow-error\nfail-with-body\nmax-time = 120\n",
            curl_quote(&provider_url(provider, model)),
            curl_quote(api_key)
        ),
    };
    if let Some(mut input) = child.stdin.take() {
        input
            .write_all(config.as_bytes())
            .map_err(|e| ProviderError::Other(format!("Could not send provider request: {e}")))?;
    }
    let output = child
        .wait_with_output()
        .map_err(|e| ProviderError::Other(format!("Provider request failed: {e}")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr)
            .chars()
            .take(500)
            .collect::<String>();
        let body = String::from_utf8_lossy(&output.stdout)
            .chars()
            .take(500)
            .collect::<String>();
        let body = body.trim();
        return Err(ProviderError::Other(if body.is_empty() {
            format!("Provider request failed ({}): {stderr}", output.status)
        } else {
            format!(
                "Provider request failed ({}) | response: {body} | curl: {stderr}",
                output.status
            )
        }));
    }
    serde_json::from_slice(&output.stdout)
        .map_err(|e| ProviderError::Other(format!("Provider returned invalid JSON: {e}")))
}

pub(super) fn test_connection(
    provider: ProviderKind,
    api_key: &str,
    model: &str,
) -> Result<(), ProviderError> {
    let body = match provider {
        ProviderKind::OpenAi => json!({
            "model":model,
            "store":false,
            "max_output_tokens":16,
            "input":"Reply with the word OK."
        }),
        ProviderKind::Gemini => json!({
            "contents":[{"role":"user","parts":[{"text":"Reply with the word OK."}]}],
            "generationConfig":{"maxOutputTokens":16}
        }),
        ProviderKind::Groq | ProviderKind::OpenRouter => json!({
            "model":model,
            "messages":[{"role":"user","content":"Reply with the word OK."}],
            "max_tokens":16
        }),
        ProviderKind::Ollama => json!({
            "model":model,
            "stream":false,
            "keep_alive":"2m",
            "messages":[{"role":"user","content":"Reply with the word OK."}],
            "options":{"num_ctx":512,"num_predict":16,"temperature":0}
        }),
    };
    let request_path =
        std::env::temp_dir().join(format!("youcash-provider-check-{}.json", Uuid::new_v4()));
    fs::write(
        &request_path,
        serde_json::to_vec(&body).map_err(|error| ProviderError::Other(error.to_string()))?,
    )
    .map_err(io_error)?;
    let result = call_provider(provider, api_key, model, &request_path);
    let _ = fs::remove_file(&request_path);
    let response = result?;
    let text = extract_response_text(provider, &response)?;
    if text.trim().is_empty() {
        return Err(ProviderError::Other(
            "The provider returned an empty test response".into(),
        ));
    }
    Ok(())
}
fn extract_response_text(
    provider: ProviderKind,
    response: &Value,
) -> Result<String, ProviderError> {
    let value = (|| match provider {
        ProviderKind::OpenAi => response
            .get("output_text")
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| {
                response.get("output")?.as_array()?.iter().find_map(|item| {
                    item.get("content")?
                        .as_array()?
                        .iter()
                        .find_map(|content| content.get("text")?.as_str().map(str::to_string))
                })
            }),
        ProviderKind::Gemini => response
            .get("candidates")?
            .as_array()?
            .first()?
            .get("content")?
            .get("parts")?
            .as_array()?
            .iter()
            .find_map(|part| part.get("text")?.as_str().map(str::to_string)),
        ProviderKind::Groq | ProviderKind::OpenRouter => response
            .get("choices")?
            .as_array()?
            .first()?
            .get("message")?
            .get("content")?
            .as_str()
            .map(str::to_string),
        ProviderKind::Ollama => response
            .get("message")?
            .get("content")?
            .as_str()
            .map(str::to_string),
    })();
    value.ok_or_else(|| {
        let detail = response
            .get("error")
            .and_then(|error| error.get("message").or(Some(error)))
            .and_then(Value::as_str)
            .unwrap_or("response did not include text output");
        ProviderError::Other(format!("Provider response error: {detail}"))
    })
}

fn extract_usage(provider: ProviderKind, response: &Value) -> Option<TokenUsage> {
    let usage = match provider {
        ProviderKind::OpenAi | ProviderKind::Groq | ProviderKind::OpenRouter => {
            response.get("usage")?
        }
        ProviderKind::Gemini => response.get("usageMetadata")?,
        ProviderKind::Ollama => response,
    };
    match provider {
        ProviderKind::OpenAi => Some(TokenUsage {
            input_tokens: usage.get("input_tokens")?.as_u64()?,
            output_tokens: usage.get("output_tokens")?.as_u64()?,
        }),
        ProviderKind::Groq | ProviderKind::OpenRouter => Some(TokenUsage {
            input_tokens: usage.get("prompt_tokens")?.as_u64()?,
            output_tokens: usage.get("completion_tokens")?.as_u64()?,
        }),
        ProviderKind::Gemini => Some(TokenUsage {
            input_tokens: usage.get("promptTokenCount")?.as_u64()?,
            output_tokens: usage.get("candidatesTokenCount")?.as_u64()?,
        }),
        ProviderKind::Ollama => Some(TokenUsage {
            input_tokens: usage.get("prompt_eval_count")?.as_u64()?,
            output_tokens: usage.get("eval_count")?.as_u64()?,
        }),
    }
}
fn io_error(error: std::io::Error) -> ProviderError {
    ProviderError::Other(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn response_parsers_read_each_provider_format() {
        let value = json!({"output":[{"type":"message","content":[{"type":"output_text","text":"{\"candidates\":[]}"}]}]});
        assert_eq!(
            extract_response_text(ProviderKind::OpenAi, &value).unwrap(),
            "{\"candidates\":[]}"
        );

        let value = json!({"candidates":[{"content":{"parts":[{"text":"{\"hook\":\"POV: A turning point\"}"}]}}]});
        assert_eq!(
            extract_response_text(ProviderKind::Gemini, &value).unwrap(),
            "{\"hook\":\"POV: A turning point\"}"
        );

        let value =
            json!({"choices":[{"message":{"content":"{\"hook\":\"POV: A turning point\"}"}}]});
        assert_eq!(
            extract_response_text(ProviderKind::Groq, &value).unwrap(),
            "{\"hook\":\"POV: A turning point\"}"
        );

        assert_eq!(
            extract_response_text(ProviderKind::OpenRouter, &value).unwrap(),
            "{\"hook\":\"POV: A turning point\"}"
        );
    }

    #[test]
    fn provider_requests_use_their_native_json_modes() {
        let schema = candidate_schema();
        let openai = request_body(
            ProviderKind::OpenAi,
            "test",
            SCOUT_PROMPT,
            "transcript",
            &schema,
            100,
        );
        assert_eq!(openai["text"]["format"]["type"], "json_schema");
        assert_eq!(openai["text"]["format"]["strict"], true);

        let gemini = request_body(
            ProviderKind::Gemini,
            "test",
            SCOUT_PROMPT,
            "transcript",
            &schema,
            100,
        );
        assert_eq!(
            gemini["generationConfig"]["responseMimeType"],
            "application/json"
        );
        assert_eq!(
            gemini["generationConfig"]["responseSchema"]["type"],
            "OBJECT"
        );

        let groq = request_body(
            ProviderKind::Groq,
            "test",
            SCOUT_PROMPT,
            "transcript",
            &schema,
            100,
        );
        assert_eq!(groq["response_format"]["type"], "json_object");
        assert_eq!(
            extract_usage(
                ProviderKind::Gemini,
                &json!({"usageMetadata":{"promptTokenCount":12,"candidatesTokenCount":4}})
            )
            .map(|usage| (usage.input_tokens, usage.output_tokens)),
            Some((12, 4))
        );
        assert_eq!(
            provider_url(ProviderKind::Gemini, "gemini-test"),
            "https://generativelanguage.googleapis.com/v1beta/models/gemini-test:generateContent"
        );

        let ollama = request_body(
            ProviderKind::Ollama,
            "qwen2.5:3b",
            SCOUT_PROMPT,
            "transcript",
            &schema,
            100,
        );
        assert_eq!(ollama["stream"], false);
        assert_eq!(ollama["keep_alive"], "2m");
        assert_eq!(ollama["format"]["type"], "object");
        assert_eq!(ollama["options"]["num_ctx"], 4096);
        let value = json!({"message":{"content":"{\"hook\":\"POV: local\"}"},"prompt_eval_count":20,"eval_count":5});
        assert_eq!(
            extract_response_text(ProviderKind::Ollama, &value).unwrap(),
            "{\"hook\":\"POV: local\"}"
        );
        assert_eq!(
            extract_usage(ProviderKind::Ollama, &value)
                .map(|usage| (usage.input_tokens, usage.output_tokens)),
            Some((20, 5))
        );
    }
}
