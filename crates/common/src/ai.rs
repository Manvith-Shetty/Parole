use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::models::{ModelPicker, model_unavailable};

pub const ANTHROPIC_URL: &str = "https://api.anthropic.com";
pub const ANTHROPIC_VERSION: &str = "2026-10-21";
pub const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";
pub const OPENAI_URL: &str = "https://api.openai.com/v1";
pub const HF_ROUTER: &str = "https://router.huggingface.co/v1";
pub const DEFAULT_AI_FILE: &str = ".parole/ai.json";

const HEADROOM: u64 = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Anthropic,
    Openai,
    Huggingface,
    Custom,
}

impl Provider {
    pub const ALL: [Self; 4] = [Self::Anthropic, Self::Openai, Self::Huggingface, Self::Custom];

    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Anthropic => "anthropic",
            Self::Openai => "openai",
            Self::Huggingface => "huggingface",
            Self::Custom => "custom",
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Anthropic => "Claude (Anthropic)",
            Self::Openai => "OpenAI",
            Self::Huggingface => "Hugging Face",
            Self::Custom => "Custom (OpenAI-compatible)",
        }
    }

    #[must_use]
    pub const fn default_model(self) -> &'static str {
        match self {
            Self::Anthropic => "claude-opus-5-5",
            Self::Openai => "gpt-4.1-mini",
            Self::Huggingface => "meta-llama/Llama-3.1-8B-Instruct,auto",
            Self::Custom => "auto",
        }
    }

    #[must_use]
    pub const fn default_base_url(self) -> Option<&'static str> {
        match self {
            Self::Anthropic => Some(ANTHROPIC_URL),
            Self::Openai => Some(OPENAI_URL),
            Self::Huggingface => Some(HF_ROUTER),
            Self::Custom => None,
        }
    }

    #[must_use]
    pub const fn needs_key(self) -> bool {
        !matches!(self, Self::Custom)
    }

    #[must_use]
    pub const fn suggested_models(self) -> &'static [&'static str] {
        match self {
            Self::Anthropic => &["claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-5-5"],
            Self::Openai => &["gpt-4.1-mini", "gpt-4.1"],
            Self::Huggingface => &["meta-llama/Llama-3.1-8B-Instruct,auto", "google/gemma-3-27b-it,auto", "auto"],
            Self::Custom => &["auto"],
        }
    }

    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.id().eq_ignore_ascii_case(raw.trim()))
    }
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Credentials {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Credentials")
            .field("api_key", &self.api_key.as_deref().map(mask))
            .field("model", &self.model)
            .field("base_url", &self.base_url)
            .finish()
    }
}

fn clean(value: Option<String>) -> Option<String> {
    value.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

impl Credentials {
    #[must_use]
    pub fn new(api_key: Option<String>, model: Option<String>, base_url: Option<String>) -> Self {
        Self { api_key: clean(api_key), model: clean(model), base_url: clean(base_url) }
    }

    fn model_for(&self, provider: Provider) -> String {
        self.model.clone().unwrap_or_else(|| provider.default_model().to_owned())
    }

    fn base_for(&self, provider: Provider) -> Result<String> {
        let base = self
            .base_url
            .clone()
            .or_else(|| provider.default_base_url().map(str::to_owned))
            .context("a custom provider needs its base URL (for example http://localhost:11434/v1)")?;
        anyhow::ensure!(
            base.starts_with("http://") || base.starts_with("https://"),
            "the base URL must start with http:// or https://"
        );
        Ok(base.trim_end_matches('/').to_owned())
    }
}

#[must_use]
pub fn mask(key: &str) -> String {
    let tail: String = key.chars().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect();
    if key.chars().count() <= 8 { "••••".to_owned() } else { format!("••••{tail}") }
}

pub struct Ask<'a> {
    pub system: Option<&'a str>,
    pub prompt: &'a str,
    pub max_tokens: u64,
}

#[derive(Debug, Clone)]
pub struct Reply {
    pub text: String,
    pub model: String,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
}

enum Backend {
    Compatible(ModelPicker),
    Claude { key: String, model: String },
}

pub struct Llm {
    provider: Provider,
    base_url: String,
    backend: Backend,
    http: reqwest::Client,
}

impl std::fmt::Debug for Llm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Llm")
            .field("provider", &self.provider)
            .field("base_url", &self.base_url)
            .field("model", &self.current())
            .finish_non_exhaustive()
    }
}

enum Failure {
    ModelGone(String),
    Other(anyhow::Error),
}

impl From<anyhow::Error> for Failure {
    fn from(error: anyhow::Error) -> Self {
        Self::Other(error)
    }
}

impl From<reqwest::Error> for Failure {
    fn from(error: reqwest::Error) -> Self {
        Self::Other(error.into())
    }
}

impl Failure {
    fn into_error(self) -> anyhow::Error {
        match self {
            Self::ModelGone(why) => anyhow::anyhow!("model not served: {why}"),
            Self::Other(error) => error,
        }
    }
}

fn snippet(body: &str) -> String {
    let message = serde_json::from_str::<Value>(body).ok().and_then(|v| {
        v["error"]["message"].as_str().or_else(|| v["error"].as_str()).or_else(|| v["message"].as_str()).map(str::to_owned)
    });
    message.unwrap_or_else(|| body.chars().take(200).collect())
}

fn length_hint(max_tokens: u64) -> String {
    format!("Keep the answer under about {} words.", (max_tokens * 3 / 4).max(10))
}

fn claude_modern(model: &str) -> bool {
    [
        "claude-opus-5",
        "claude-sonnet-5",
        "claude-haiku-5",
        "claude-fable",
        "claude-mythos",
        "claude-opus-4-6",
        "claude-opus-4-7",
        "claude-opus-4-8",
        "claude-sonnet-4-6",
    ]
    .iter()
    .any(|prefix| model.starts_with(prefix))
}

fn claude_thinks_by_default(model: &str) -> bool {
    ["claude-opus-5", "claude-sonnet-5", "claude-fable", "claude-mythos"].iter().any(|p| model.starts_with(p))
}

fn claude_fallbacks(model: &str) -> bool {
    ["claude-opus-5-5", "claude-opus-5", "claude-sonnet-5-5", "claude-fable-5-2", "claude-fable-5-1", "claude-mythos-5-2"].contains(&model)
}

#[must_use]
pub fn claude_body(model: &str, ask: &Ask<'_>) -> Value {
    let headroom = claude_thinks_by_default(model);
    let max_tokens = if headroom { ask.max_tokens.max(HEADROOM) } else { ask.max_tokens };
    let system = match (ask.system, headroom) {
        (Some(s), true) => Some(format!("{s}\n\n{}", length_hint(ask.max_tokens))),
        (Some(s), false) => Some(s.to_owned()),
        (None, true) => Some(length_hint(ask.max_tokens)),
        (None, false) => None,
    };
    let mut body = json!({
        "model": model,
        "max_tokens": max_tokens,
        "messages": [{ "role": "user", "content": ask.prompt }],
    });
    if let Some(system) = system {
        body["system"] = json!(system);
    }
    if claude_modern(model) {
        body["output_config"] = json!({ "effort": "low" });
    }
    if model.starts_with("claude-haiku") {
        body["thinking"] = json!({ "type": "disabled" });
    }
    if claude_fallbacks(model) {
        body["fallbacks"] = json!("default");
    }
    body
}

pub fn read_claude(status: reqwest::StatusCode, body: &str, model: &str, max_tokens: u64) -> Result<Reply> {
    if !status.is_success() {
        bail!("Claude answered {status}: {}", snippet(body));
    }
    let v: Value = serde_json::from_str(body).context("Claude's answer wasn't JSON")?;
    let stop = v["stop_reason"].as_str().unwrap_or_default();
    if stop == "refusal" {
        bail!(
            "Claude declined this request: {}",
            v["stop_details"]["explanation"].as_str().unwrap_or("no reason given")
        );
    }
    let text: String = v["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|b| b["type"] == "text")
        .filter_map(|b| b["text"].as_str())
        .collect::<Vec<_>>()
        .join("");
    if text.trim().is_empty() {
        if stop == "max_tokens" {
            bail!("Claude used the whole output budget ({max_tokens} tokens) before answering; allow more output tokens");
        }
        bail!("Claude returned an empty answer (stop reason: {stop})");
    }
    Ok(Reply {
        text: text.trim().to_owned(),
        model: v["model"].as_str().unwrap_or(model).to_owned(),
        input_tokens: v["usage"]["input_tokens"].as_u64(),
        output_tokens: v["usage"]["output_tokens"].as_u64(),
    })
}

impl Llm {
    pub fn new(provider: Provider, creds: &Credentials) -> Result<Self> {
        let base_url = creds.base_for(provider)?;
        let model = creds.model_for(provider);
        let key = creds.api_key.clone();
        let backend = match provider {
            Provider::Anthropic => Backend::Claude {
                key: key.context("Claude needs an API key from console.anthropic.com")?,
                model: model.split(',').next().unwrap_or_default().trim().to_owned(),
            },
            Provider::Openai => {
                let key = key.context("OpenAI needs an API key")?;
                anyhow::ensure!(
                    !model.split(',').any(|m| m.trim().eq_ignore_ascii_case("auto")),
                    "pick an OpenAI model by name (for example gpt-4.1-mini)"
                );
                Backend::Compatible(ModelPicker::new(&base_url, Some(key), &model))
            }
            Provider::Huggingface => {
                let key = key.context("Hugging Face needs an access token from huggingface.co/settings/tokens")?;
                Backend::Compatible(ModelPicker::new(&base_url, Some(key), &model))
            }
            Provider::Custom => Backend::Compatible(ModelPicker::new(&base_url, key, &model)),
        };
        Ok(Self { provider, base_url, backend, http: reqwest::Client::new() })
    }

    #[must_use]
    pub const fn provider(&self) -> Provider {
        self.provider
    }

    #[must_use]
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    #[must_use]
    pub fn current(&self) -> String {
        match &self.backend {
            Backend::Compatible(picker) => picker.current(),
            Backend::Claude { model, .. } => model.clone(),
        }
    }

    pub async fn ready(&self) -> Result<String> {
        match &self.backend {
            Backend::Claude { key, model } => {
                let response = self
                    .http
                    .get(format!("{}/v1/models/{model}", self.base_url))
                    .header("x-api-key", key)
                    .header("anthropic-version", ANTHROPIC_VERSION)
                    .timeout(Duration::from_secs(15))
                    .send()
                    .await
                    .context("couldn't reach the Claude API")?;
                let status = response.status();
                if !status.is_success() {
                    let body = response.text().await.unwrap_or_default();
                    bail!("Claude answered {status} for {model}: {}", snippet(&body));
                }
                Ok(model.clone())
            }
            Backend::Compatible(picker) if self.provider == Provider::Openai => {
                let model = picker.current();
                let mut request = self.http.get(format!("{}/models/{model}", self.base_url)).timeout(Duration::from_secs(15));
                if let Some(key) = picker.api_key() {
                    request = request.bearer_auth(key);
                }
                let response = request.send().await.context("couldn't reach OpenAI")?;
                let status = response.status();
                if !status.is_success() {
                    let body = response.text().await.unwrap_or_default();
                    bail!("OpenAI answered {status} for {model}: {}", snippet(&body));
                }
                Ok(model)
            }
            Backend::Compatible(picker) => picker.resolve(&[]).await,
        }
    }

    pub async fn ask(&self, ask: &Ask<'_>) -> Result<Reply> {
        match &self.backend {
            Backend::Claude { key, model } => {
                let body = claude_body(model, ask);
                let max_tokens = body["max_tokens"].as_u64().unwrap_or(ask.max_tokens);
                let mut request = self
                    .http
                    .post(format!("{}/v1/messages", self.base_url))
                    .header("x-api-key", key)
                    .header("anthropic-version", ANTHROPIC_VERSION)
                    .timeout(Duration::from_secs(120))
                    .json(&body);
                if body.get("fallbacks").is_some() {
                    request = request.header("anthropic-beta", FALLBACK_BETA);
                }
                let response = request.send().await.context("couldn't reach the Claude API")?;
                let status = response.status();
                let text = response.text().await.context("reading Claude's answer")?;
                read_claude(status, &text, model, max_tokens)
            }
            Backend::Compatible(picker) => {
                let mut model = picker.current();
                if model.is_empty() {
                    model = picker.resolve(&[]).await?;
                }
                match self.chat(picker, &model, ask).await {
                    Err(Failure::ModelGone(why)) => {
                        tracing::warn!(%model, %why, "model no longer served; picking another");
                        let next = picker
                            .resolve(std::slice::from_ref(&model))
                            .await
                            .with_context(|| format!("{model} is no longer served"))?;
                        self.chat(picker, &next, ask).await.map_err(Failure::into_error)
                    }
                    other => other.map_err(Failure::into_error),
                }
            }
        }
    }

    async fn chat(&self, picker: &ModelPicker, model: &str, ask: &Ask<'_>) -> Result<Reply, Failure> {
        let openai = self.provider == Provider::Openai;
        let system = match (ask.system, openai) {
            (Some(s), true) => Some(format!("{s}\n\n{}", length_hint(ask.max_tokens))),
            (Some(s), false) => Some(s.to_owned()),
            (None, true) => Some(length_hint(ask.max_tokens)),
            (None, false) => None,
        };
        let mut messages = Vec::new();
        if let Some(system) = system {
            messages.push(json!({ "role": "system", "content": system }));
        }
        messages.push(json!({ "role": "user", "content": ask.prompt }));
        let mut body = json!({ "model": model, "messages": messages });
        if openai {
            body["max_completion_tokens"] = json!(ask.max_tokens.max(HEADROOM));
        } else {
            body["max_tokens"] = json!(ask.max_tokens);
        }
        let url = format!("{}/chat/completions", self.base_url);
        let mut request = self.http.post(&url).timeout(Duration::from_secs(60)).json(&body);
        if let Some(key) = picker.api_key() {
            request = request.bearer_auth(key);
        }
        let response = request.send().await.with_context(|| format!("request to {url} failed"))?;
        let status = response.status();
        let text = response.text().await.context("reading the model's answer")?;
        if !status.is_success() {
            if model_unavailable(status.as_u16(), &text) {
                return Err(Failure::ModelGone(format!("{status}: {}", snippet(&text))));
            }
            return Err(anyhow::anyhow!("{} answered {status}: {}", self.provider.label(), snippet(&text)).into());
        }
        let v: Value = serde_json::from_str(&text).context("the model's answer wasn't JSON")?;
        let content = v["choices"][0]["message"]["content"].as_str().unwrap_or_default().trim().to_owned();
        if content.is_empty() {
            return Err(anyhow::anyhow!("{} returned an empty answer", self.provider.label()).into());
        }
        Ok(Reply {
            text: content,
            model: model.to_owned(),
            input_tokens: v["usage"]["prompt_tokens"].as_u64(),
            output_tokens: v["usage"]["completion_tokens"].as_u64(),
        })
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Stored {
    #[serde(default = "version_one")]
    version: u8,
    #[serde(default)]
    active: Option<Provider>,
    #[serde(default)]
    providers: BTreeMap<Provider, Credentials>,
}

const fn version_one() -> u8 {
    1
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    Dashboard,
    Environment,
    None,
}

impl Source {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Dashboard => "dashboard",
            Self::Environment => "environment",
            Self::None => "none",
        }
    }
}

#[derive(Deserialize)]
pub struct Update {
    pub provider: Provider,
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub base_url: Option<String>,
}

impl std::fmt::Debug for Update {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Update")
            .field("provider", &self.provider)
            .field("api_key", &self.api_key.as_deref().map(mask))
            .field("model", &self.model)
            .field("base_url", &self.base_url)
            .finish()
    }
}

pub struct AiStore {
    path: PathBuf,
    stored: RwLock<Stored>,
    fallback: Option<(Provider, Credentials)>,
    live: RwLock<Option<Arc<Llm>>>,
    source: RwLock<Source>,
    error: RwLock<Option<String>>,
}

impl std::fmt::Debug for AiStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AiStore").field("path", &self.path).finish_non_exhaustive()
    }
}

impl AiStore {
    #[must_use]
    pub fn default_path() -> PathBuf {
        if let Some(path) = clean(std::env::var("PAROLE_AI_FILE").ok()) {
            return PathBuf::from(path);
        }
        clean(std::env::var("PAROLE_KEY_FILE").ok())
            .map_or_else(|| PathBuf::from(DEFAULT_AI_FILE), |keys| Path::new(&keys).with_file_name("ai.json"))
    }

    pub fn from_env(fallback: Option<(Provider, Credentials)>) -> Result<Arc<Self>> {
        Self::open(Self::default_path(), fallback)
    }

    pub fn open(path: PathBuf, fallback: Option<(Provider, Credentials)>) -> Result<Arc<Self>> {
        let stored = if path.exists() {
            let raw = std::fs::read_to_string(&path)?;
            serde_json::from_str(&raw).map_err(|e| anyhow::anyhow!("{} is not a Parole AI settings file: {e}", path.display()))?
        } else {
            Stored { version: 1, ..Stored::default() }
        };
        let store = Self {
            path,
            stored: RwLock::new(stored),
            fallback,
            live: RwLock::new(None),
            source: RwLock::new(Source::None),
            error: RwLock::new(None),
        };
        store.rebuild();
        Ok(Arc::new(store))
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    #[must_use]
    pub fn llm(&self) -> Option<Arc<Llm>> {
        self.live.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    pub fn spawn_ready(self: &Arc<Self>, label: &'static str) {
        let Some(llm) = self.llm() else {
            tracing::info!(service = label, "no AI provider connected; connect one from the dashboard (Settings)");
            return;
        };
        let store = Arc::clone(self);
        tokio::spawn(async move {
            match llm.ready().await {
                Ok(model) => tracing::info!(service = label, provider = llm.provider().id(), %model, "AI provider ready"),
                Err(error) => {
                    tracing::warn!(service = label, provider = llm.provider().id(), %error, "AI provider didn't answer yet");
                    store.set_error(Some(format!("{error:#}")));
                }
            }
        });
    }

    fn set_error(&self, error: Option<String>) {
        *self.error.write().unwrap_or_else(std::sync::PoisonError::into_inner) = error;
    }

    fn rebuild(&self) {
        let stored = self.stored.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let chosen = stored
            .active
            .and_then(|p| stored.providers.get(&p).map(|c| (p, c.clone(), Source::Dashboard)))
            .or_else(|| self.fallback.clone().map(|(p, c)| (p, c, Source::Environment)));
        let (llm, source, error) = match chosen {
            Some((provider, creds, source)) => match Llm::new(provider, &creds) {
                Ok(llm) => (Some(Arc::new(llm)), source, None),
                Err(error) => (None, Source::None, Some(format!("{error:#}"))),
            },
            None => (None, Source::None, None),
        };
        *self.live.write().unwrap_or_else(std::sync::PoisonError::into_inner) = llm;
        *self.source.write().unwrap_or_else(std::sync::PoisonError::into_inner) = source;
        self.set_error(error);
    }

    #[must_use]
    pub fn describe(&self) -> Value {
        let stored = self.stored.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let live = self.llm();
        let source = *self.source.read().unwrap_or_else(std::sync::PoisonError::into_inner);
        let providers: Vec<Value> = Provider::ALL
            .into_iter()
            .map(|p| {
                let saved = stored.providers.get(&p);
                json!({
                    "id": p.id(),
                    "label": p.label(),
                    "configured": saved.is_some(),
                    "key": saved.and_then(|c| c.api_key.as_deref()).map(mask),
                    "model": saved.and_then(|c| c.model.clone()),
                    "base_url": saved.and_then(|c| c.base_url.clone()),
                    "default_model": p.default_model(),
                    "default_base_url": p.default_base_url(),
                    "needs_key": p.needs_key(),
                    "suggested_models": p.suggested_models(),
                })
            })
            .collect();
        json!({
            "active": live.as_ref().map(|l| l.provider().id()),
            "model": live.as_ref().map(|l| l.current()).filter(|m| !m.is_empty()),
            "base_url": live.as_ref().map(|l| l.base_url().to_owned()),
            "source": source.as_str(),
            "error": self.error.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone(),
            "file": self.path.display().to_string(),
            "providers": providers,
        })
    }

    pub async fn save(&self, update: Update) -> Result<Value> {
        let provider = update.provider;
        let existing = self
            .stored
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .providers
            .get(&provider)
            .cloned()
            .unwrap_or_default();
        let base_url = if provider == Provider::Custom { clean(update.base_url) } else { None };
        let api_key = clean(update.api_key).or_else(|| (existing.base_url == base_url).then(|| existing.api_key.clone()).flatten());
        let creds = Credentials { api_key, model: clean(update.model), base_url };
        let llm = Llm::new(provider, &creds)?;
        llm.ready().await?;
        let snapshot = {
            let mut stored = self.stored.write().unwrap_or_else(std::sync::PoisonError::into_inner);
            stored.version = 1;
            stored.providers.insert(provider, creds);
            stored.active = Some(provider);
            stored.clone()
        };
        write_private(&self.path, &serde_json::to_vec_pretty(&snapshot)?)?;
        *self.live.write().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::new(llm));
        *self.source.write().unwrap_or_else(std::sync::PoisonError::into_inner) = Source::Dashboard;
        self.set_error(None);
        tracing::info!(provider = provider.id(), "AI provider connected from the dashboard");
        Ok(self.describe())
    }

    pub fn forget(&self, provider: Provider) -> Result<Value> {
        let snapshot = {
            let mut stored = self.stored.write().unwrap_or_else(std::sync::PoisonError::into_inner);
            stored.providers.remove(&provider);
            if stored.active == Some(provider) {
                stored.active = None;
            }
            stored.clone()
        };
        write_private(&self.path, &serde_json::to_vec_pretty(&snapshot)?)?;
        self.rebuild();
        tracing::info!(provider = provider.id(), "AI provider removed from the dashboard");
        Ok(self.describe())
    }
}

fn write_private(path: &Path, body: &[u8]) -> Result<()> {
    use std::io::Write;
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&tmp).with_context(|| format!("writing {}", tmp.display()))?;
    file.write_all(body)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&tmp, path).with_context(|| format!("saving {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_masked_and_never_debug_printed() {
        assert_eq!(mask("sk-ant-api03-abcdefgh1234"), "••••1234");
        assert_eq!(mask("short"), "••••");
        let creds = Credentials::new(Some("sk-secret-value-9876".into()), None, None);
        assert!(!format!("{creds:?}").contains("secret"));
    }

    #[test]
    fn claude_requests_follow_the_model() {
        let ask = Ask { system: Some("Plan jobs."), prompt: "hi", max_tokens: 128 };
        let opus = claude_body("claude-opus-5-5", &ask);
        assert_eq!(opus["max_tokens"], 1024);
        assert_eq!(opus["output_config"]["effort"], "low");
        assert_eq!(opus["fallbacks"], "default");
        assert!(opus.get("thinking").is_none() && opus.get("temperature").is_none());
        assert!(opus["system"].as_str().unwrap().starts_with("Plan jobs."));
        let haiku = claude_body("claude-haiku-5-5", &ask);
        assert_eq!(haiku["max_tokens"], 128);
        assert_eq!(haiku["thinking"]["type"], "disabled");
        assert!(haiku.get("fallbacks").is_none());
        assert_eq!(haiku["system"], "Plan jobs.");
        let old = claude_body("claude-haiku-4-5", &Ask { system: None, prompt: "hi", max_tokens: 64 });
        assert!(old.get("output_config").is_none() && old.get("system").is_none());
        assert!(claude_body("claude-sonnet-5", &ask).get("fallbacks").is_none());
        let update: Update = serde_json::from_str(r#"{"provider":"openai","api_key":"sk-very-secret-4321"}"#).unwrap();
        assert!(!format!("{update:?}").contains("very-secret"));
    }

    #[test]
    fn claude_answers_are_read_from_text_blocks() {
        let ok = r#"{"model":"claude-opus-5-5","stop_reason":"end_turn","content":[{"type":"thinking","thinking":""},{"type":"text","text":"Hello "},{"type":"text","text":"there"}],"usage":{"input_tokens":9,"output_tokens":40}}"#;
        let reply = read_claude(reqwest::StatusCode::OK, ok, "x", 1024).unwrap();
        assert_eq!((reply.text.as_str(), reply.input_tokens, reply.output_tokens), ("Hello there", Some(9), Some(40)));
        let refused = r#"{"stop_reason":"refusal","stop_details":{"type":"refusal","category":"cyber","explanation":"nope"},"content":[]}"#;
        assert!(read_claude(reqwest::StatusCode::OK, refused, "x", 1024).unwrap_err().to_string().contains("nope"));
        let cut = r#"{"stop_reason":"max_tokens","content":[{"type":"thinking","thinking":""}]}"#;
        assert!(read_claude(reqwest::StatusCode::OK, cut, "x", 1024).unwrap_err().to_string().contains("output budget"));
        let bad = r#"{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#;
        assert!(read_claude(reqwest::StatusCode::UNAUTHORIZED, bad, "x", 1024).unwrap_err().to_string().contains("invalid x-api-key"));
    }

    #[test]
    fn providers_need_what_they_need() {
        assert!(Llm::new(Provider::Anthropic, &Credentials::default()).is_err());
        assert!(Llm::new(Provider::Custom, &Credentials::default()).is_err());
        assert!(Llm::new(Provider::Openai, &Credentials::new(Some("k".into()), Some("auto".into()), None)).is_err());
        let custom = Llm::new(Provider::Custom, &Credentials::new(None, Some("llama3".into()), Some("http://localhost:11434/v1/".into()))).unwrap();
        assert_eq!((custom.base_url(), custom.current().as_str()), ("http://localhost:11434/v1", "llama3"));
        let claude = Llm::new(Provider::Anthropic, &Credentials::new(Some("k".into()), None, None)).unwrap();
        assert_eq!(claude.current(), "claude-opus-5-5");
    }

    #[test]
    fn the_settings_file_round_trips_and_env_is_the_fallback() {
        let dir = std::env::temp_dir().join(format!("parole-ai-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("ai.json");
        let env = (Provider::Huggingface, Credentials::new(Some("hf_envtoken".into()), None, None));
        let store = AiStore::open(path.clone(), Some(env.clone())).unwrap();
        assert_eq!(store.describe()["source"], "environment");
        assert_eq!(store.llm().unwrap().provider(), Provider::Huggingface);
        {
            let mut stored = store.stored.write().unwrap();
            stored.providers.insert(Provider::Anthropic, Credentials::new(Some("sk-ant-saved-key-1234".into()), None, None));
            stored.active = Some(Provider::Anthropic);
            write_private(&path, &serde_json::to_vec(&*stored).unwrap()).unwrap();
        }
        write_private(&path, &std::fs::read(&path).unwrap()).unwrap();
        let reopened = AiStore::open(path.clone(), Some(env)).unwrap();
        let described = reopened.describe();
        assert_eq!((described["active"].as_str(), described["source"].as_str()), (Some("anthropic"), Some("dashboard")));
        assert!(!described.to_string().contains("saved-key"));
        let after = reopened.forget(Provider::Anthropic).unwrap();
        assert_eq!(after["source"], "environment");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    async fn serve_once(reply: &'static str) -> (String, tokio::task::JoinHandle<String>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let handle = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut seen = Vec::new();
            let mut buf = [0u8; 8192];
            loop {
                let n = socket.read(&mut buf).await.unwrap();
                seen.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&seen).to_string();
                if let Some(split) = text.find("\r\n\r\n") {
                    let length = text[..split]
                        .lines()
                        .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap()))
                        .unwrap_or(0);
                    if n == 0 || seen.len() >= split + 4 + length {
                        break;
                    }
                }
            }
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
                reply.len()
            );
            socket.write_all(response.as_bytes()).await.unwrap();
            String::from_utf8_lossy(&seen).to_string()
        });
        (url, handle)
    }

    #[test]
    fn requests_go_out_in_each_providers_shape() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            let (url, seen) = serve_once(r#"{"model":"claude-opus-5-5","stop_reason":"end_turn","content":[{"type":"text","text":"Hashgraph is fast."}],"usage":{"input_tokens":12,"output_tokens":30}}"#).await;
            let claude = Llm::new(Provider::Anthropic, &Credentials::new(Some("sk-ant-test".into()), None, Some(url))).unwrap();
            let reply = claude.ask(&Ask { system: None, prompt: "Explain hashgraph", max_tokens: 64 }).await.unwrap();
            assert_eq!((reply.text.as_str(), reply.output_tokens), ("Hashgraph is fast.", Some(30)));
            let request = seen.await.unwrap().to_ascii_lowercase();
            assert!(request.starts_with("post /v1/messages "));
            assert!(request.contains("x-api-key: sk-ant-test"));
            assert!(request.contains(&format!("anthropic-version: {ANTHROPIC_VERSION}")));
            assert!(request.contains(&format!("anthropic-beta: {FALLBACK_BETA}")));
            assert!(!request.contains("authorization:"));

            let (url, seen) = serve_once(r#"{"choices":[{"message":{"content":"<think>x</think>Fine."}}],"usage":{"prompt_tokens":5,"completion_tokens":2}}"#).await;
            let custom = Llm::new(Provider::Custom, &Credentials::new(Some("local-key".into()), Some("llama3".into()), Some(format!("{url}/v1")))).unwrap();
            let reply = custom.ask(&Ask { system: Some("Be brief."), prompt: "hi", max_tokens: 50 }).await.unwrap();
            assert_eq!((reply.model.as_str(), reply.input_tokens), ("llama3", Some(5)));
            let request = seen.await.unwrap();
            assert!(request.starts_with("POST /v1/chat/completions "));
            assert!(request.to_ascii_lowercase().contains("authorization: bearer local-key"));
            assert!(request.contains(r#""max_tokens":50"#) && request.contains(r#""role":"system""#));
        });
    }
}
