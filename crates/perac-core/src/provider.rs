use std::fmt;
use std::str::FromStr;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::PeracError;

const DEFAULT_OLLAMA_HOST: &str = "http://127.0.0.1:11434";
const DEFAULT_OPENAI_COMPAT_HOST: &str = "http://127.0.0.1:1234/v1";
const TAGS_TIMEOUT_SECS: u64 = 15;

/// Supported LLM provider backends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProviderKind {
    #[default]
    Ollama,
    OpenAiCompat,
}

impl ProviderKind {
    /// Returns the canonical kebab-case identifier for this provider kind.
    pub fn as_str(self) -> &'static str {
        match self {
            ProviderKind::Ollama => "ollama",
            ProviderKind::OpenAiCompat => "openai-compat",
        }
    }
}

impl fmt::Display for ProviderKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ProviderKind {
    type Err = PeracError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "ollama" => Ok(ProviderKind::Ollama),
            "openai-compat" | "openai" | "lmstudio" => Ok(ProviderKind::OpenAiCompat),
            other => Err(PeracError::Validation(format!(
                "unknown provider \"{other}\" — expected ollama or openai-compat"
            ))),
        }
    }
}

/// Request payload passed to an [`LlmProvider`] text-generation backend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GenerateRequest {
    pub model: String,
    pub system: Option<String>,
    pub prompt: String,
    pub json_mode: bool,
    pub timeout_secs: u64,
}

/// Extensible local or remote LLM backend used by routing and eval runners.
pub trait LlmProvider: Send + Sync {
    fn name(&self) -> &str;
    fn list_models(&self) -> Result<Vec<String>, PeracError>;
    fn generate(&self, req: &GenerateRequest) -> Result<String, PeracError>;
}

/// Local-first HTTP provider backed by an Ollama daemon (`/api/tags`, `/api/generate`).
#[derive(Debug, Clone)]
pub struct OllamaProvider {
    base_url: String,
}

impl OllamaProvider {
    /// Creates an [`OllamaProvider`] from explicit `base_url`, `OLLAMA_HOST`, or `http://127.0.0.1:11434`.
    pub fn new(base_url: Option<String>) -> Self {
        let env_host = std::env::var("OLLAMA_HOST").ok();
        let resolved = resolve_base_url(base_url.as_deref(), env_host.as_deref());
        Self { base_url: resolved }
    }

    /// Returns the normalized base URL without any trailing slash.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    fn unreachable_err(&self, err: impl std::fmt::Display) -> PeracError {
        PeracError::Provider(format!(
            "cannot reach Ollama at {} — start it with: ollama serve ({err})",
            self.base_url
        ))
    }

    fn map_status_error(
        &self,
        code: u16,
        resp: ureq::Response,
        model: Option<&str>,
        url: &str,
    ) -> PeracError {
        let body = resp.into_string().unwrap_or_default();
        let extracted = extract_error_message(&body);
        let detail = extracted.as_deref().unwrap_or(body.trim());

        if let Some(model_name) = model
            && (code == 404 || is_model_not_found(detail))
        {
            return PeracError::Provider(format!(
                "model \"{model_name}\" not pulled — run: ollama pull {model_name}"
            ));
        }

        if detail.is_empty() {
            PeracError::Provider(format!("Ollama returned HTTP {code} from {url}"))
        } else {
            PeracError::Provider(format!("Ollama returned HTTP {code} from {url}: {detail}"))
        }
    }
}

impl LlmProvider for OllamaProvider {
    fn name(&self) -> &str {
        "ollama"
    }

    fn list_models(&self) -> Result<Vec<String>, PeracError> {
        let url = format!("{}/api/tags", self.base_url);
        let resp = match ureq::get(&url)
            .timeout(Duration::from_secs(TAGS_TIMEOUT_SECS))
            .call()
        {
            Ok(resp) => resp,
            Err(ureq::Error::Status(code, resp)) => {
                return Err(self.map_status_error(code, resp, None, &url));
            }
            Err(ureq::Error::Transport(err)) => {
                return Err(self.unreachable_err(err));
            }
        };

        let body = resp.into_string().map_err(|err| {
            PeracError::Provider(format!("failed reading Ollama /api/tags: {err}"))
        })?;
        let parsed: TagsResponse = serde_json::from_str(&body).map_err(|err| {
            PeracError::Provider(format!("invalid JSON from Ollama /api/tags: {err}"))
        })?;

        let mut names: Vec<String> = parsed.models.into_iter().map(|m| m.name).collect();
        names.sort();
        Ok(names)
    }

    fn generate(&self, req: &GenerateRequest) -> Result<String, PeracError> {
        if req.model.trim().is_empty() {
            return Err(PeracError::Validation("model cannot be empty".to_string()));
        }

        let url = format!("{}/api/generate", self.base_url);
        let payload = OllamaGenerateBody {
            model: &req.model,
            prompt: &req.prompt,
            system: req.system.as_deref(),
            format: req.json_mode.then_some("json"),
            stream: false,
        };
        let body_json = serde_json::to_string(&payload)?;
        let timeout = Duration::from_secs(req.timeout_secs.max(1));

        let resp = match ureq::post(&url)
            .timeout(timeout)
            .set("Content-Type", "application/json")
            .send_string(&body_json)
        {
            Ok(resp) => resp,
            Err(ureq::Error::Status(code, resp)) => {
                return Err(self.map_status_error(code, resp, Some(&req.model), &url));
            }
            Err(ureq::Error::Transport(err)) => {
                return Err(self.unreachable_err(err));
            }
        };

        let raw = resp.into_string().map_err(|err| {
            PeracError::Provider(format!("failed reading Ollama /api/generate: {err}"))
        })?;
        let parsed: GenerateResponse = serde_json::from_str(&raw).map_err(|err| {
            PeracError::Provider(format!("invalid JSON from Ollama /api/generate: {err}"))
        })?;

        if let Some(err_msg) = parsed
            .error
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if is_model_not_found(err_msg) {
                return Err(PeracError::Provider(format!(
                    "model \"{}\" not pulled — run: ollama pull {}",
                    req.model, req.model
                )));
            }
            return Err(PeracError::Provider(format!("Ollama error: {err_msg}")));
        }

        parsed.response.ok_or_else(|| {
            PeracError::Provider(
                "Ollama /api/generate response missing \"response\" string field".to_string(),
            )
        })
    }
}

/// OpenAI-compatible HTTP provider (`/models`, `/chat/completions`) for LM Studio, llama.cpp, vLLM, or hosted endpoints.
#[derive(Clone)]
pub struct OpenAiCompatProvider {
    base_url: String,
    api_key: Option<String>,
}

impl fmt::Debug for OpenAiCompatProvider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OpenAiCompatProvider")
            .field("base_url", &self.base_url)
            .field("api_key", &self.api_key.as_ref().map(|_| "[REDACTED]"))
            .finish()
    }
}

impl OpenAiCompatProvider {
    /// Creates an [`OpenAiCompatProvider`] resolving `base_url` (`explicit` -> `PERAC_API_URL` ->
    /// `http://127.0.0.1:1234/v1`) and `api_key` (`explicit` -> `PERAC_API_KEY` -> `OPENAI_API_KEY`).
    pub fn new(base_url: Option<String>, api_key: Option<String>) -> Self {
        let env_url = std::env::var("PERAC_API_URL").ok();
        let env_perac_key = std::env::var("PERAC_API_KEY").ok();
        let env_openai_key = std::env::var("OPENAI_API_KEY").ok();

        let resolved_url = resolve_base_url_with_default(
            base_url.as_deref(),
            env_url.as_deref(),
            DEFAULT_OPENAI_COMPAT_HOST,
        );
        let resolved_key = resolve_api_key(
            api_key.as_deref(),
            env_perac_key.as_deref(),
            env_openai_key.as_deref(),
        );

        Self {
            base_url: resolved_url,
            api_key: resolved_key,
        }
    }

    /// Returns the normalized base URL without any trailing slash.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    fn apply_auth(&self, req: ureq::Request) -> ureq::Request {
        if let Some(key) = self.api_key.as_deref() {
            req.set("Authorization", &format!("Bearer {key}"))
        } else {
            req
        }
    }

    fn unreachable_err(&self, err: impl std::fmt::Display) -> PeracError {
        PeracError::Provider(format!(
            "cannot reach OpenAI-compatible API at {} — ensure LM Studio / llama.cpp is running or check --api-url ({err})",
            self.base_url
        ))
    }

    fn map_status_error(
        &self,
        code: u16,
        resp: ureq::Response,
        model: Option<&str>,
        url: &str,
    ) -> PeracError {
        let body = resp.into_string().unwrap_or_default();
        let extracted = extract_error_message(&body);
        let detail = extracted.as_deref().unwrap_or(body.trim());
        let detail_suffix = if detail.is_empty() {
            String::new()
        } else {
            format!(": {detail}")
        };

        if matches!(code, 401 | 403) {
            return PeracError::Provider(format!(
                "OpenAI-compatible API authentication failed (HTTP {code}) at {} — set PERAC_API_KEY (or OPENAI_API_KEY) with a valid key{detail_suffix}",
                self.base_url
            ));
        }

        if let Some(model_name) = model
            && (code == 404 || is_model_not_found(detail))
        {
            return PeracError::Provider(format!(
                "model \"{model_name}\" not found at {} — check the model ID or load it in your provider{detail_suffix}",
                self.base_url
            ));
        }

        PeracError::Provider(format!(
            "OpenAI-compatible API returned HTTP {code} from {url}{detail_suffix}"
        ))
    }
}

impl LlmProvider for OpenAiCompatProvider {
    fn name(&self) -> &str {
        "openai-compat"
    }

    fn list_models(&self) -> Result<Vec<String>, PeracError> {
        let url = format!("{}/models", self.base_url);
        let req = self.apply_auth(ureq::get(&url).timeout(Duration::from_secs(TAGS_TIMEOUT_SECS)));

        let resp = match req.call() {
            Ok(resp) => resp,
            Err(ureq::Error::Status(code, resp)) => {
                return Err(self.map_status_error(code, resp, None, &url));
            }
            Err(ureq::Error::Transport(err)) => {
                return Err(self.unreachable_err(err));
            }
        };

        let body = resp.into_string().map_err(|err| {
            PeracError::Provider(format!("failed reading OpenAI-compatible /models: {err}"))
        })?;
        let parsed: OpenAiModelsResponse = serde_json::from_str(&body).map_err(|err| {
            PeracError::Provider(format!(
                "invalid JSON from OpenAI-compatible /models: {err}"
            ))
        })?;

        let mut names: Vec<String> = parsed.data.into_iter().map(|m| m.id).collect();
        names.sort();
        names.dedup();
        Ok(names)
    }

    fn generate(&self, req: &GenerateRequest) -> Result<String, PeracError> {
        if req.model.trim().is_empty() {
            return Err(PeracError::Validation("model cannot be empty".to_string()));
        }

        let url = format!("{}/chat/completions", self.base_url);
        let mut messages = Vec::new();
        if let Some(sys) = req.system.as_deref().filter(|s| !s.is_empty()) {
            messages.push(ChatMessage {
                role: "system",
                content: sys,
            });
        }
        messages.push(ChatMessage {
            role: "user",
            content: &req.prompt,
        });

        let payload = ChatCompletionsBody {
            model: &req.model,
            messages,
            response_format: req.json_mode.then_some(ResponseFormat {
                kind: "json_object",
            }),
        };
        let body_json = serde_json::to_string(&payload)?;
        let timeout = Duration::from_secs(req.timeout_secs.max(1));

        let http_req = self.apply_auth(
            ureq::post(&url)
                .timeout(timeout)
                .set("Content-Type", "application/json"),
        );

        let resp = match http_req.send_string(&body_json) {
            Ok(resp) => resp,
            Err(ureq::Error::Status(code, resp)) => {
                return Err(self.map_status_error(code, resp, Some(&req.model), &url));
            }
            Err(ureq::Error::Transport(err)) => {
                return Err(self.unreachable_err(err));
            }
        };

        let raw = resp.into_string().map_err(|err| {
            PeracError::Provider(format!(
                "failed reading OpenAI-compatible /chat/completions: {err}"
            ))
        })?;
        let parsed: ChatCompletionsResponse = serde_json::from_str(&raw).map_err(|err| {
            PeracError::Provider(format!(
                "invalid JSON from OpenAI-compatible /chat/completions: {err}"
            ))
        })?;

        if let Some(err_val) = parsed.error.as_ref()
            && let Some(err_msg) = extract_error_value(err_val)
        {
            if is_model_not_found(&err_msg) {
                return Err(PeracError::Provider(format!(
                    "model \"{}\" not found at {}: {err_msg}",
                    req.model, self.base_url
                )));
            }
            return Err(PeracError::Provider(format!(
                "OpenAI-compatible API error: {err_msg}"
            )));
        }

        parsed
            .choices
            .into_iter()
            .next()
            .and_then(|choice| choice.message)
            .and_then(|msg| msg.content)
            .ok_or_else(|| {
                PeracError::Provider(
                    "OpenAI-compatible /chat/completions response missing choices[0].message.content"
                        .to_string(),
                )
            })
    }
}

/// Instantiates a boxed [`LlmProvider`] for the requested [`ProviderKind`].
pub fn create_provider(
    kind: ProviderKind,
    base_url: Option<String>,
    api_key: Option<String>,
) -> Box<dyn LlmProvider> {
    match kind {
        ProviderKind::Ollama => Box::new(OllamaProvider::new(base_url)),
        ProviderKind::OpenAiCompat => Box::new(OpenAiCompatProvider::new(base_url, api_key)),
    }
}

#[derive(Serialize)]
struct OllamaGenerateBody<'a> {
    model: &'a str,
    prompt: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    system: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    format: Option<&'a str>,
    stream: bool,
}

#[derive(Deserialize)]
struct TagsResponse {
    #[serde(default)]
    models: Vec<TagModel>,
}

#[derive(Deserialize)]
struct TagModel {
    name: String,
}

#[derive(Deserialize)]
struct GenerateResponse {
    response: Option<String>,
    error: Option<String>,
}

#[derive(Serialize)]
struct ChatCompletionsBody<'a> {
    model: &'a str,
    messages: Vec<ChatMessage<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    response_format: Option<ResponseFormat>,
}

#[derive(Serialize)]
struct ChatMessage<'a> {
    role: &'a str,
    content: &'a str,
}

#[derive(Serialize)]
struct ResponseFormat {
    #[serde(rename = "type")]
    kind: &'static str,
}

#[derive(Deserialize)]
struct OpenAiModelsResponse {
    #[serde(default)]
    data: Vec<OpenAiModel>,
}

#[derive(Deserialize)]
struct OpenAiModel {
    id: String,
}

#[derive(Deserialize)]
struct ChatCompletionsResponse {
    #[serde(default)]
    choices: Vec<ChatChoice>,
    error: Option<Value>,
}

#[derive(Deserialize)]
struct ChatChoice {
    message: Option<ChatChoiceMessage>,
}

#[derive(Deserialize)]
struct ChatChoiceMessage {
    content: Option<String>,
}

fn resolve_base_url(explicit: Option<&str>, env_host: Option<&str>) -> String {
    resolve_base_url_with_default(explicit, env_host, DEFAULT_OLLAMA_HOST)
}

fn resolve_base_url_with_default(
    explicit: Option<&str>,
    env_host: Option<&str>,
    default_url: &str,
) -> String {
    let raw = explicit
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| env_host.map(str::trim).filter(|s| !s.is_empty()))
        .unwrap_or(default_url);

    let with_scheme = if raw.contains("://") {
        raw.to_string()
    } else {
        format!("http://{raw}")
    };

    with_scheme.trim_end_matches('/').to_string()
}

fn resolve_api_key(
    explicit: Option<&str>,
    perac_env: Option<&str>,
    openai_env: Option<&str>,
) -> Option<String> {
    explicit
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| perac_env.map(str::trim).filter(|s| !s.is_empty()))
        .or_else(|| openai_env.map(str::trim).filter(|s| !s.is_empty()))
        .map(str::to_string)
}

fn extract_error_message(body: &str) -> Option<String> {
    let val: Value = serde_json::from_str(body).ok()?;
    val.get("error").and_then(extract_error_value).or_else(|| {
        val.get("message")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    })
}

fn extract_error_value(val: &Value) -> Option<String> {
    match val {
        Value::String(s) => {
            let trimmed = s.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        }
        Value::Object(map) => map
            .get("message")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        _ => None,
    }
}

fn is_model_not_found(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.contains("model") && lower.contains("not found")
}

#[cfg(test)]
mod tests {
    use super::{
        OpenAiCompatProvider, ProviderKind, resolve_api_key, resolve_base_url,
        resolve_base_url_with_default,
    };

    #[test]
    fn base_url_resolution_honors_precedence_scheme_and_trailing_slash() {
        assert_eq!(resolve_base_url(None, None), "http://127.0.0.1:11434");
        assert_eq!(
            resolve_base_url(None, Some("127.0.0.1:11435/")),
            "http://127.0.0.1:11435"
        );
        assert_eq!(
            resolve_base_url(None, Some("https://ollama.internal:8443///")),
            "https://ollama.internal:8443"
        );
        assert_eq!(
            resolve_base_url(Some("http://10.0.0.2:11434/"), Some("localhost:9999")),
            "http://10.0.0.2:11434"
        );
        assert_eq!(
            resolve_base_url(Some("  "), Some("localhost:11434")),
            "http://localhost:11434"
        );
        assert_eq!(
            resolve_base_url_with_default(None, None, "http://127.0.0.1:1234/v1"),
            "http://127.0.0.1:1234/v1"
        );
    }

    #[test]
    fn provider_kind_parses_aliases_and_api_key_never_leaks_in_debug() {
        assert_eq!(
            "ollama".parse::<ProviderKind>().unwrap(),
            ProviderKind::Ollama
        );
        assert_eq!(
            "openai-compat".parse::<ProviderKind>().unwrap(),
            ProviderKind::OpenAiCompat
        );
        assert_eq!(
            "OPENAI".parse::<ProviderKind>().unwrap(),
            ProviderKind::OpenAiCompat
        );
        assert_eq!(
            "lmstudio".parse::<ProviderKind>().unwrap(),
            ProviderKind::OpenAiCompat
        );
        assert!("anthropic".parse::<ProviderKind>().is_err());
        assert_eq!(ProviderKind::OpenAiCompat.to_string(), "openai-compat");

        assert_eq!(
            resolve_api_key(Some("  explicit-k "), Some("perac-k"), Some("openai-k")).as_deref(),
            Some("explicit-k")
        );
        assert_eq!(
            resolve_api_key(Some("  "), Some("perac-k"), Some("openai-k")).as_deref(),
            Some("perac-k")
        );
        assert_eq!(
            resolve_api_key(None, None, Some("openai-k")).as_deref(),
            Some("openai-k")
        );

        let provider = OpenAiCompatProvider::new(
            Some("http://127.0.0.1:1234/v1".to_string()),
            Some("super-secret-token-value".to_string()),
        );
        let debug = format!("{provider:?}");
        assert!(!debug.contains("super-secret-token-value"));
        assert!(debug.contains("REDACTED"));
    }
}
