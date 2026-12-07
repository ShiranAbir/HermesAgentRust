//! The `web` toolset: `web_search` and `web_extract` over upstream's default Firecrawl
//! backend (`FIRECRAWL_API_KEY` for the cloud API, `FIRECRAWL_API_URL` for a self-hosted
//! instance). Mirrors `tools/web_tools.py`, `tools/web_tools_extract.py`,
//! `tools/web_tools_truncate.py`, `plugins/web/firecrawl/provider.py` and
//! `utils/url_safety.py` at the pinned upstream commit.

mod backends;
mod cache;
mod policy;
mod safety;
mod text;

use std::path::PathBuf;
use std::time::Duration;

use hermes_config::web::{PrivateUrlPolicy, WebConfig};

use serde_json::{Value, json};

use crate::redact;
use backends::Backend;

const CLOUD_API_URL: &str = "https://api.firecrawl.dev";
const SCRAPE_TIMEOUT: Duration = Duration::from_secs(60);
const SEARCH_TIMEOUT: Duration = Duration::from_secs(60);
/// Upper bound on a vendor response body held in memory.
const MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;
const MAX_URLS: usize = 5;
const MAX_ERROR_CHARS: usize = 2048;
const NOT_CONFIGURED: &str = concat!(
    "Web tools are not configured. Set FIRECRAWL_API_KEY for cloud Firecrawl or set ",
    "FIRECRAWL_API_URL for a self-hosted Firecrawl instance. managed Firecrawl web tools is ",
    "unavailable. Run `hermes model` to refresh your Nous Portal login and billing status."
);
const SCRAPE_TIMEOUT_MSG: &str =
    "Scrape timed out after 60s — page may be too large or unresponsive. Try browser_exec instead.";
const BLOCKED_PRIVATE: &str = "Blocked: URL targets a private or internal network address";
const SECRET_URL: &str = "Blocked: URL contains what appears to be an API key or token. Secrets must not be sent in URLs.";

pub const SEARCH_TOOL: &str = "web_search";
pub const EXTRACT_TOOL: &str = "web_extract";

pub fn search_definition() -> Value {
    json!({
        "name": SEARCH_TOOL,
        "description": "Search the web: returns titles, URLs and snippets. Read pages with web_extract. The query is passed through to the configured backend, so operators such as site:domain, filetype:pdf, intitle:word, -term, and \"exact phrase\" may work when the backend supports them.",
        "parameters": {
            "type": "object",
            "properties": {
                "query": {
                    "type": "string",
                    "description": "The search query to look up on the web. You may include backend-supported operators such as site:example.com, filetype:pdf, intitle:word, -term, or \"exact phrase\"."
                },
                "limit": {
                    "type": "integer",
                    "description": "Maximum number of results to return.",
                    "minimum": 1,
                    "maximum": 100,
                    "default": 5
                }
            },
            "required": ["query"]
        }
    })
}

pub fn extract_definition() -> Value {
    json!({
        "name": EXTRACT_TOOL,
        "description": "Extract content from web page URLs. Returns clean page content in markdown/text (no LLM summarization — fast). Also works with PDF URLs (arxiv papers, documents) — pass the PDF link directly. Pages within the char budget (default 15000) return whole; larger pages return a head+tail window with a footer telling you the full text's saved file path and the read_file call to page through the omitted middle. Inline images appear as [IMAGE: alt] placeholders; real image URLs are kept as links. If a URL fails, times out, or needs JS, login or clicks, use a browser tool instead.",
        "parameters": {
            "type": "object",
            "properties": {
                "urls": {
                    "type": "array",
                    "items": {"type": "string"},
                    "description": "List of URLs to extract content from",
                    "maxItems": 5
                },
                "char_limit": {
                    "type": "integer",
                    "description": "Optional per-page character budget sent back (default 15000). Pages larger than this are head+tail truncated with the full text stored to disk. Raise it when you need more of a long page inline.",
                    "minimum": 2000
                }
            },
            "required": ["urls"]
        }
    })
}

/// Backend selection and credentials for every web backend.
#[derive(Clone, Debug, Default)]
pub struct Settings {
    pub api_key: Option<String>,
    pub api_url: Option<String>,
    /// The `web` section of the profile's config.yaml.
    pub config: WebConfig,
    pub tavily_key: Option<String>,
    pub tavily_url: Option<String>,
    pub perplexity_key: Option<String>,
    pub perplexity_url: Option<String>,
    pub exa_key: Option<String>,
    pub parallel_key: Option<String>,
    pub parallel_mode: Option<String>,
    pub keenable_key: Option<String>,
    pub searxng_url: Option<String>,
    pub brave_key: Option<String>,
    /// Endpoint overrides for backends whose hosts upstream hardcodes; set by tests only.
    pub exa_url: Option<String>,
    pub parallel_url: Option<String>,
    pub keenable_url: Option<String>,
    pub brave_url: Option<String>,
    /// `HERMES_ALLOW_PRIVATE_URLS` or `security.allow_private_urls`: lifts private-address
    /// blocking (never the metadata floor).
    pub allow_private: bool,
    /// `security.fake_ip_ranges`: a local proxy's DNS sentinel blocks, dialed instead of refused.
    pub fake_ip_ranges: Vec<hermes_config::web::Cidr>,
    /// The enabled `security.website_blocklist` policy; `None` when off or unreadable.
    pub policy: Option<policy::Policy>,
    /// The profile's `cache/web` directory; `None` disables the extract disk cache.
    pub cache_dir: Option<PathBuf>,
}

/// Upstream's `_resolve_allow_private_urls`: a truthy env value opts in, an explicit false one
/// opts out without consulting the config, anything else defers to the config keys.
fn resolve_allow_private(env: Option<&str>, configured: bool) -> bool {
    match env
        .map(|value| value.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("true" | "1" | "yes") => true,
        Some("false" | "0" | "no") => false,
        _ => configured,
    }
}

impl Settings {
    pub fn from_env(profile: Option<&std::path::Path>) -> Self {
        let read = |name: &str| hermes_config::credentials::secret(name);
        let config = profile
            .and_then(|root| crate::profile_config::read_config(root).ok())
            .and_then(|source| WebConfig::parse(&source).ok())
            .unwrap_or_default();
        let url_policy = profile
            .and_then(|root| crate::profile_config::read_config(root).ok())
            .map(|source| PrivateUrlPolicy::parse(&source))
            .unwrap_or_default();
        Self {
            api_key: read("FIRECRAWL_API_KEY"),
            api_url: read("FIRECRAWL_API_URL"),
            config,
            tavily_key: read("TAVILY_API_KEY"),
            tavily_url: read("TAVILY_BASE_URL"),
            perplexity_key: read("PERPLEXITY_API_KEY"),
            perplexity_url: read("PERPLEXITY_BASE_URL"),
            exa_key: read("EXA_API_KEY"),
            parallel_key: read("PARALLEL_API_KEY"),
            parallel_mode: read("PARALLEL_SEARCH_MODE"),
            keenable_key: read("KEENABLE_API_KEY"),
            searxng_url: read("SEARXNG_URL"),
            brave_key: read("BRAVE_SEARCH_API_KEY"),
            exa_url: None,
            parallel_url: None,
            keenable_url: None,
            brave_url: None,
            policy: profile.and_then(policy::Policy::load),
            cache_dir: profile.map(cache::cache_dir),
            allow_private: resolve_allow_private(
                read("HERMES_ALLOW_PRIVATE_URLS").as_deref(),
                url_policy.allow_private,
            ),
            fake_ip_ranges: url_policy.fake_ip_ranges,
        }
    }

    fn firecrawl_configured(&self) -> bool {
        self.api_key.is_some() || self.api_url.is_some()
    }

    fn base(&self) -> Result<String, String> {
        if !self.firecrawl_configured() {
            return Err(NOT_CONFIGURED.to_owned());
        }
        Ok(self
            .api_url
            .as_deref()
            .unwrap_or(CLOUD_API_URL)
            .trim_end_matches('/')
            .to_owned())
    }
}

/// Whether the environment names any web backend (upstream's `check_fn` gate).
pub fn available() -> bool {
    backends::autodetect(&Settings::from_env(None)).is_some()
}

/// The web tools. Settings come from the environment on every call unless fixed.
#[derive(Default)]
pub struct Web {
    fixed: Option<Settings>,
    profile: Option<PathBuf>,
}

impl Web {
    pub fn new(profile: &std::path::Path) -> Self {
        Self {
            fixed: None,
            profile: Some(profile.to_path_buf()),
        }
    }

    #[cfg(test)]
    fn with_settings(settings: Settings) -> Self {
        Self {
            fixed: Some(settings),
            profile: None,
        }
    }

    fn settings(&self) -> Settings {
        self.fixed
            .clone()
            .unwrap_or_else(|| Settings::from_env(self.profile.as_deref()))
    }

    pub async fn search(&self, arguments: &Value) -> String {
        let settings = self.settings();
        let query = arguments.get("query").and_then(Value::as_str);
        let limit = search_limit(arguments.get("limit"));
        let Some(query) = query.filter(|query| !query.trim().is_empty()) else {
            return json!({"error": "web_search needs a non-empty 'query' string.", "success": false})
                .to_string();
        };
        let name = backends::search_backend_name(&settings);
        let Some(backend) = Backend::from_name(&name) else {
            return pretty(&backends::search_failure(
                &backends::strict_selection_error("search", &name),
            ));
        };
        let result = cache::memoized_search(&settings.config, &name, query, limit, |fetch| {
            paid_search(&settings, backend, query, fetch)
        })
        .await;
        match result {
            Ok(response) => pretty(&response),
            Err(error) => error,
        }
    }

    pub async fn extract(&self, arguments: &Value) -> String {
        let settings = self.settings();
        let items: Vec<Value> = arguments
            .get("urls")
            .and_then(Value::as_array)
            .map(|urls| urls.iter().take(MAX_URLS).cloned().collect())
            .unwrap_or_default();
        let char_limit = text::char_limit(arguments.get("char_limit"));

        let mut fixed: Vec<Option<Entry>> = items.iter().map(|_| None).collect();
        let mut fetch = Vec::new();
        for (index, item) in items.iter().enumerate() {
            let Some(raw) = extract_url(item) else {
                fixed[index] = Some(Entry::failure(
                    "",
                    format!(
                        "Invalid URL item at index {index}: expected a URL string or an object with a string 'url' or 'href' field"
                    ),
                ));
                continue;
            };
            let url = safety::normalize_url(&raw);
            if contains_secret(&raw) || contains_secret(&url) {
                return json!({"success": false, "error": SECRET_URL}).to_string();
            }
            if !safety::is_safe_url(&url, settings.allow_private, &settings.fake_ip_ranges).await {
                fixed[index] = Some(Entry::failure(&url, BLOCKED_PRIVATE.to_owned()));
                continue;
            }
            if let Some(block) = settings.policy.as_ref().and_then(|p| p.check(&url)) {
                fixed[index] = Some(Entry::policy_refusal(&url, "", &block));
                continue;
            }
            fetch.push((index, url));
        }
        if !fetch.is_empty() {
            let name = backends::extract_backend_name(&settings);
            let Some(backend) = Backend::from_name(&name) else {
                return json!({"success": false, "error": backends::strict_selection_error("extract", &name)})
                    .to_string();
            };
            if !backend.supports_extract() {
                return json!({"success": false, "error": format!(
                    "{} is a search-only backend and cannot extract URL content. Set web.extract_backend to {}",
                    backend.display(),
                    backends::EXTRACT_HINT
                )})
                .to_string();
            }
            let mut live = Vec::new();
            for (index, url) in fetch {
                match self.cached_entry(&settings, &name, &url).await {
                    Some(entry) => fixed[index] = Some(entry),
                    None => live.push((index, url)),
                }
            }
            let fetch = live;
            if backend == Backend::Firecrawl {
                for (index, url) in &fetch {
                    fixed[*index] = Some(scrape(&settings, url).await);
                }
            } else if !fetch.is_empty() {
                let urls: Vec<String> = fetch.iter().map(|(_, url)| url.clone()).collect();
                let found =
                    backends::align(&urls, backends::extract(&settings, backend, &urls).await);
                for ((index, _), entry) in fetch.iter().zip(found) {
                    fixed[*index] = Some(gate_final_url(&settings, &urls, entry).await);
                }
            }
            if let Some(dir) = &settings.cache_dir {
                for (index, url) in &fetch {
                    let Some(entry) = fixed[*index].as_ref() else {
                        continue;
                    };
                    if entry.error.is_some() || entry.raw.is_empty() {
                        continue;
                    }
                    if cache::put(&settings.config, dir, url, &entry.raw, &entry.title, &name)
                        && !entry.url.is_empty()
                        && entry.url != *url
                    {
                        cache::record_final_url(dir, url, &entry.url, &entry.raw, &name);
                    }
                }
            }
        }
        let mut entries: Vec<Entry> = fixed.into_iter().flatten().collect();
        for entry in &mut entries {
            entry.finish(char_limit);
        }
        if entries.is_empty() {
            return tool_error("Content was inaccessible or not found");
        }
        let trimmed: Vec<Value> = entries.iter().map(Entry::json).collect();
        text::strip_base64_images(&pretty(&json!({"results": trimmed})))
    }
}

/// The vendor call behind `web_search`, asked for the bucketed `limit`. `Err` carries a
/// pre-formatted tool error.
async fn paid_search(
    settings: &Settings,
    backend: Backend,
    query: &str,
    limit: usize,
) -> Result<Value, String> {
    if backend != Backend::Firecrawl {
        let mut response = backends::search(settings, backend, query, limit).await;
        if let Some(Value::Array(rows)) = response.pointer_mut("/data/web") {
            rows.truncate(limit);
        }
        return Ok(response);
    }
    let base = settings
        .base()
        .map_err(|error| tool_error(&format!("Error searching web: {error}")))?;
    let response = match post(
        settings,
        &base,
        "/v2/search",
        &json!({"query": query, "limit": limit}),
        SEARCH_TIMEOUT,
    )
    .await
    {
        Ok(response) => response,
        Err(error) => {
            return Ok(json!({
                "success": false,
                "error": bounded(&format!("Firecrawl search failed: {error}")),
            }));
        }
    };
    let mut results = search_results(&response);
    results.truncate(limit);
    Ok(json!({"success": true, "data": {"web": results}}))
}

impl Web {
    /// A fresh disk-cache hit whose recorded final URL still passes the website policy and
    /// the private-address gate; a failing hit is a miss and the live fetch re-checks.
    async fn cached_entry(&self, settings: &Settings, provider: &str, url: &str) -> Option<Entry> {
        let dir = settings.cache_dir.as_deref()?;
        let hit = cache::get(&settings.config, dir, url, provider)?;
        if hit.final_url != url {
            if settings
                .policy
                .as_ref()
                .and_then(|policy| policy.check(&hit.final_url))
                .is_some()
            {
                return None;
            }
            if !safety::is_safe_url(
                &hit.final_url,
                settings.allow_private,
                &settings.fake_ip_ranges,
            )
            .await
            {
                return None;
            }
        }
        Some(Entry {
            url: url.to_owned(),
            title: hit.title,
            raw: hit.content.clone(),
            content: hit.content,
            error: None,
            blocked: None,
        })
    }
}

/// One extract result before trimming to `url`, `title`, `content`, `error`.
struct Entry {
    url: String,
    title: String,
    content: String,
    raw: String,
    error: Option<String>,
    /// `blocked_by_policy` metadata of a website-policy refusal.
    blocked: Option<Value>,
}

impl Entry {
    fn failure(url: &str, error: String) -> Self {
        Self {
            url: url.to_owned(),
            title: String::new(),
            content: String::new(),
            raw: String::new(),
            error: Some(redacted(&bounded(&error))),
            blocked: None,
        }
    }

    /// A website-policy refusal: no content, the rule's message and `blocked_by_policy`.
    fn policy_refusal(url: &str, title: &str, block: &policy::Block) -> Self {
        let mut entry = Self::failure(url, block.message.clone());
        entry.title = title.to_owned();
        entry.blocked = Some(block.json());
        entry
    }

    /// Apply the budget: binary payloads become errors, pages over `limit` are windowed.
    fn finish(&mut self, limit: usize) {
        if self.error.is_some() {
            if !self.content.is_empty() {
                let body = redacted(&text::strip_base64_images(&self.content));
                self.content = text::truncate(&body, limit).0;
            }
            return;
        }
        if self.raw.is_empty() {
            return;
        }
        if let Some(kind) = text::binary_kind(&self.raw) {
            self.content.clear();
            self.error = Some(format!(
                "URL returned binary content ({kind}), not a page. Download it with the terminal (curl -L -o) and use read_file (SQLite/Office/PDF auto-extract) or terminal utilities on the file."
            ));
            return;
        }
        let clean = redacted(&text::strip_base64_images(&self.raw));
        self.content = text::truncate(&clean, limit).0;
    }

    fn json(&self) -> Value {
        let mut entry = json!({
            "url": self.url,
            "title": self.title,
            "content": self.content,
            "error": self.error,
        });
        if let (Some(blocked), Some(map)) = (&self.blocked, entry.as_object_mut()) {
            map.insert("blocked_by_policy".to_owned(), blocked.clone());
        }
        entry
    }
}

fn extract_url(item: &Value) -> Option<String> {
    let value = match item {
        Value::Object(map) => map
            .get("url")
            .filter(|value| value.as_str().is_some_and(|text| !text.is_empty()))
            .or_else(|| map.get("href")),
        other => Some(other),
    }?;
    let trimmed = value.as_str()?.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// A provider token in the URL or its percent-decoded form.
fn contains_secret(url: &str) -> bool {
    let decoded = safety::percent_decode(url);
    [url, decoded.as_str()]
        .iter()
        .any(|candidate| matches!(redact::file_line(candidate), std::borrow::Cow::Owned(_)))
}

fn search_limit(value: Option<&Value>) -> usize {
    let parsed = match value {
        Some(Value::Number(number)) => number
            .as_i64()
            .or_else(|| number.as_f64().map(|float| float as i64)),
        Some(Value::String(text)) => text.trim().parse::<i64>().ok(),
        _ => None,
    };
    parsed.map_or(5, |limit| limit.clamp(1, 100) as usize)
}

fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".to_owned())
}

fn tool_error(message: &str) -> String {
    json!({"error": bounded(message)}).to_string()
}

/// Keep an error destined for model context short, as upstream's `tool_error` does.
fn bounded(message: &str) -> String {
    if message.chars().count() <= MAX_ERROR_CHARS {
        return message.to_owned();
    }
    let head: String = message.chars().take(MAX_ERROR_CHARS).collect();
    format!("{head}… [truncated]")
}

/// Mask provider tokens line by line, preserving line endings.
fn redacted(content: &str) -> String {
    content
        .split_inclusive('\n')
        .map(|line| redact::file_line(line).into_owned())
        .collect()
}

async fn post(
    settings: &Settings,
    base: &str,
    path: &str,
    body: &Value,
    timeout: Duration,
) -> Result<Value, String> {
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(timeout)
        .build()
        .map_err(|error| error.to_string())?;
    let mut request = client.post(format!("{base}{path}")).json(body);
    if let Some(key) = &settings.api_key {
        request = request.bearer_auth(key);
    }
    let mut response = request.send().await.map_err(request_error)?;
    let status = response.status();
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(request_error)? {
        if bytes.len() + chunk.len() > MAX_RESPONSE_BYTES {
            return Err(format!("response exceeded {MAX_RESPONSE_BYTES} bytes"));
        }
        bytes.extend_from_slice(&chunk);
    }
    let text = String::from_utf8_lossy(&bytes);
    if !status.is_success() {
        let detail: String = text.trim().chars().take(300).collect();
        return Err(format!("HTTP {}: {}", status.as_u16(), detail));
    }
    serde_json::from_str(&text).map_err(|_| "response was not valid JSON".to_owned())
}

fn request_error(error: reqwest::Error) -> String {
    if error.is_timeout() {
        "request timed out".to_owned()
    } else {
        // Without the URL, which can carry a self-hosted instance's credentials.
        error.without_url().to_string()
    }
}

/// Search hits across the response shapes Firecrawl returns.
fn search_results(response: &Value) -> Vec<Value> {
    let objects = |value: Option<&Value>| -> Vec<Value> {
        value
            .and_then(Value::as_array)
            .map(|list| {
                list.iter()
                    .filter(|item| item.is_object())
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    };
    let data = response.get("data");
    if let Some(Value::Array(_)) = data {
        return objects(data);
    }
    let candidates = [
        data.and_then(|data| data.get("web")),
        data.and_then(|data| data.get("results")),
        response.get("web"),
        response.get("results"),
    ];
    candidates
        .into_iter()
        .map(objects)
        .find(|list| !list.is_empty())
        .unwrap_or_default()
}

async fn scrape(settings: &Settings, requested: &str) -> Entry {
    let base = match settings.base() {
        Ok(base) => base,
        Err(error) => return raw_failure(requested, error),
    };
    let body = json!({"url": requested, "formats": ["markdown"], "timeout": 60_000});
    let response = match tokio::time::timeout(
        SCRAPE_TIMEOUT,
        post(settings, &base, "/v2/scrape", &body, SCRAPE_TIMEOUT),
    )
    .await
    {
        Err(_) => return raw_failure(requested, SCRAPE_TIMEOUT_MSG.to_owned()),
        Ok(Err(error)) if error == "request timed out" => {
            return raw_failure(requested, SCRAPE_TIMEOUT_MSG.to_owned());
        }
        Ok(Err(error)) => return raw_failure(requested, error),
        Ok(Ok(response)) => response,
    };
    let payload = match response.get("data") {
        Some(data) if data.is_object() => data,
        _ => &response,
    };
    if let Some(false) = response.get("success").and_then(Value::as_bool)
        && payload.get("markdown").is_none()
    {
        let error = response
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("scrape failed");
        return raw_failure(requested, error.to_owned());
    }
    let metadata = payload
        .get("metadata")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let title = metadata
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let final_url = metadata
        .get("url")
        .and_then(Value::as_str)
        .filter(|url| !url.is_empty())
        .unwrap_or(requested)
        .to_owned();
    if !safety::is_safe_url(&final_url, settings.allow_private, &settings.fake_ip_ranges).await {
        let mut entry = Entry::failure(&final_url, BLOCKED_PRIVATE.to_owned());
        entry.title = title;
        return entry;
    }
    if let Some(block) = settings.policy.as_ref().and_then(|p| p.check(&final_url)) {
        return Entry::policy_refusal(&final_url, &title, &block);
    }
    let content = payload
        .get("markdown")
        .and_then(Value::as_str)
        .or_else(|| payload.get("html").and_then(Value::as_str))
        .unwrap_or_default()
        .to_owned();
    let status = metadata
        .get("statusCode")
        .or_else(|| metadata.get("status_code"))
        .and_then(Value::as_i64);
    let error = status.filter(|code| *code >= 400).map(|code| {
        match metadata.get("error").and_then(Value::as_str).map(str::trim) {
            Some(reason) if !reason.is_empty() => format!("HTTP {code} from origin: {reason}"),
            _ => format!("HTTP {code} from origin"),
        }
    });
    Entry {
        url: final_url,
        title,
        raw: content.clone(),
        content,
        error,
        blocked: None,
    }
}

/// Re-check a page a vendor reports under a URL other than the one requested (a redirect
/// target), which the pre-flight gate never saw.
async fn gate_final_url(settings: &Settings, requested: &[String], mut entry: Entry) -> Entry {
    if entry.error.is_some() || entry.url.is_empty() || requested.contains(&entry.url) {
        return entry;
    }
    if let Some(block) = settings.policy.as_ref().and_then(|p| p.check(&entry.url)) {
        return Entry::policy_refusal(&entry.url, &entry.title, &block);
    }
    if safety::is_safe_url(&entry.url, settings.allow_private, &settings.fake_ip_ranges).await {
        return entry;
    }
    entry.content.clear();
    entry.raw.clear();
    entry.error = Some(BLOCKED_PRIVATE.to_owned());
    entry
}

fn raw_failure(url: &str, error: String) -> Entry {
    Entry::failure(url, error)
}

#[cfg(test)]
mod backend_tests;
#[cfg(test)]
mod tests;
