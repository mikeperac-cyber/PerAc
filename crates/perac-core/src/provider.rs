use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::PeracError;

const DEFAULT_OLLAMA_HOST: &str = "http://127.0.0.1:11434";
const TAGS_TIMEOUT_SECS: u64 = 15;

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

fn resolve_base_url(explicit: Option<&str>, env_host: Option<&str>) -> String {
    let raw = explicit
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| env_host.map(str::trim).filter(|s| !s.is_empty()))
        .unwrap_or(DEFAULT_OLLAMA_HOST);

    let with_scheme = if raw.contains("://") {
        raw.to_string()
    } else {
        format!("http://{raw}")
    };

    with_scheme.trim_end_matches('/').to_string()
}

fn extract_error_message(body: &str) -> Option<String> {
    let val: Value = serde_json::from_str(body).ok()?;
    val.get("error")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn is_model_not_found(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.contains("model") && lower.contains("not found")
}

#[cfg(test)]
mod tests {
    use super::resolve_base_url;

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
    }
}
