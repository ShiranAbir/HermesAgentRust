//! The non-Firecrawl web backends: Tavily, Perplexity, Exa, Parallel, Keenable, SearXNG and
//! Brave (free). Request shapes, normalisation and error texts follow `plugins/web/<vendor>/
//! provider.py` and `plugins/web/_common.py`. Exa and Parallel are SDK clients upstream; they are
//! spoken to over their REST routes here.

use std::time::Duration;

use serde_json::{Map, Value, json};

use super::{Entry, MAX_RESPONSE_BYTES, Settings, bounded, request_error};

const TAVILY_URL: &str = "https://api.tavily.com";
const PERPLEXITY_URL: &str = "https://api.perplexity.ai";
const EXA_URL: &str = "https://api.exa.ai";
const PARALLEL_URL: &str = "https://api.parallel.ai";
const KEENABLE_URL: &str = "https://api.keenable.ai";
const BRAVE_URL: &str = "https://api.search.brave.com/res/v1/web/search";
const SEARCH_LIMIT_CAP: usize = 20;
const NO_RESULT: &str = "Extract backend returned no result for this URL";
const PERPLEXITY_MAX_TOKENS: u32 = 16_384;
const PERPLEXITY_MAX_TOKENS_PER_PAGE: u32 = 4_096;
pub(super) const EXTRACT_HINT: &str = "firecrawl, tavily, keenable, exa, or parallel.";
const EXA_MISSING_KEY: &str =
    "EXA_API_KEY environment variable not set. Get your API key at https://exa.ai";
const PARALLEL_MISSING_KEY: &str =
    "PARALLEL_API_KEY environment variable not set. Get your API key at https://parallel.ai";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Backend {
    Firecrawl,
    Tavily,
    Perplexity,
    Exa,
    Parallel,
    Keenable,
    Searxng,
    BraveFree,
}

impl Backend {
    pub(super) fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "firecrawl" => Self::Firecrawl,
            "tavily" => Self::Tavily,
            "perplexity" => Self::Perplexity,
            "exa" => Self::Exa,
            "parallel" => Self::Parallel,
            "keenable" => Self::Keenable,
            "searxng" => Self::Searxng,
            "brave-free" => Self::BraveFree,
            _ => return None,
        })
    }

    pub(super) fn display(self) -> &'static str {
        match self {
            Self::Firecrawl => "Firecrawl",
            Self::Tavily => "Tavily",
            Self::Perplexity => "Perplexity",
            Self::Exa => "Exa",
            Self::Parallel => "Parallel",
            Self::Keenable => "Keenable",
            Self::Searxng => "SearXNG",
            Self::BraveFree => "Brave Search (Free)",
        }
    }

    pub(super) fn supports_extract(self) -> bool {
        !matches!(self, Self::Searxng | Self::BraveFree)
    }
}

/// `web.search_backend` > `web.backend` > the first backend with credentials > Firecrawl.
pub(super) fn search_backend_name(settings: &Settings) -> String {
    if !settings.config.search_backend.is_empty() {
        return settings.config.search_backend.clone();
    }
    shared_backend_name(settings)
}

/// `web.extract_backend` (`nous` means managed Firecrawl) > `web.backend` > autodetect.
pub(super) fn extract_backend_name(settings: &Settings) -> String {
    match settings.config.extract_backend.as_str() {
        "" => shared_backend_name(settings),
        "nous" => "firecrawl".to_owned(),
        pinned => pinned.to_owned(),
    }
}

fn shared_backend_name(settings: &Settings) -> String {
    match settings.config.backend.as_str() {
        "" => autodetect(settings).unwrap_or("firecrawl").to_owned(),
        "nous" => "firecrawl".to_owned(),
        configured => configured.to_owned(),
    }
}

/// Upstream's autodetect order: paid keys first, free tiers last.
pub(super) fn autodetect(settings: &Settings) -> Option<&'static str> {
    [
        (settings.tavily_key.is_some(), "tavily"),
        (settings.perplexity_key.is_some(), "perplexity"),
        (settings.exa_key.is_some(), "exa"),
        (settings.parallel_key.is_some(), "parallel"),
        (settings.keenable_key.is_some(), "keenable"),
        (settings.firecrawl_configured(), "firecrawl"),
        (settings.searxng_url.is_some(), "searxng"),
        (settings.brave_key.is_some(), "brave-free"),
    ]
    .into_iter()
    .find_map(|(present, name)| present.then_some(name))
}

/// The error for a stored backend name this port has no provider for.
pub(super) fn strict_selection_error(capability: &str, backend: &str) -> String {
    format!(
        "web is configured to use '{backend}' (set via hermes tools), but no registered web {capability} provider has that name. Run 'hermes tools' to change it."
    )
}

pub(super) fn search_failure(message: &str) -> Value {
    json!({"success": false, "error": bounded(message)})
}

fn search_ok(rows: Vec<Value>) -> Value {
    json!({"success": true, "data": {"web": rows}})
}

fn title_hit(title: String, url: String, description: String, position: usize) -> Value {
    json!({"title": title, "url": url, "description": description, "position": position})
}

fn web_hit(url: String, title: String, description: String, position: usize) -> Value {
    json!({"url": url, "title": title, "description": description, "position": position})
}

/// Python's `str()` over a JSON value, with an absent field as the default.
fn pystr(value: Option<&Value>, default: &str) -> String {
    match value {
        None => default.to_owned(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Null) => "None".to_owned(),
        Some(Value::Bool(true)) => "True".to_owned(),
        Some(Value::Bool(false)) => "False".to_owned(),
        Some(other) => other.to_string(),
    }
}

/// `value or ""` for a string field.
fn text_or_empty(value: Option<&Value>) -> String {
    value.and_then(Value::as_str).unwrap_or_default().to_owned()
}

fn objects(value: Option<&Value>) -> Vec<&Map<String, Value>> {
    value
        .and_then(Value::as_array)
        .map(|list| list.iter().filter_map(Value::as_object).collect())
        .unwrap_or_default()
}

fn joined_strings(row: &Map<String, Value>, name: &str, separator: &str) -> String {
    row.get(name)
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(separator)
        })
        .unwrap_or_default()
}

struct Reply {
    status: u16,
    body: String,
}

impl Reply {
    fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// Response body text, or `HTTP <code>` when empty (`http_status_detail`).
    fn detail(&self) -> String {
        let body = self.body.trim();
        if body.is_empty() {
            format!("HTTP {}", self.status)
        } else {
            body.to_owned()
        }
    }

    fn json(&self) -> Result<Value, String> {
        serde_json::from_str(&self.body).map_err(|error| error.to_string())
    }
}

async fn send(request: reqwest::RequestBuilder) -> Result<Reply, String> {
    let mut response = request.send().await.map_err(request_error)?;
    let status = response.status().as_u16();
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(request_error)? {
        if bytes.len() + chunk.len() > MAX_RESPONSE_BYTES {
            return Err(format!("response exceeded {MAX_RESPONSE_BYTES} bytes"));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(Reply {
        status,
        body: String::from_utf8_lossy(&bytes).into_owned(),
    })
}

fn client(timeout: Duration) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(timeout)
        .build()
        .map_err(|error| error.to_string())
}

fn base(configured: Option<&String>, default: &str) -> String {
    configured
        .map_or(default, String::as_str)
        .trim_end_matches('/')
        .to_owned()
}

// ---- search ------------------------------------------------------------------------------

pub(super) async fn search(
    settings: &Settings,
    backend: Backend,
    query: &str,
    limit: usize,
) -> Value {
    match backend {
        Backend::Tavily => tavily_search(settings, query, limit).await,
        Backend::Perplexity => perplexity_search(settings, query, limit).await,
        Backend::Exa => exa_search(settings, query, limit).await,
        Backend::Parallel => parallel_search(settings, query, limit).await,
        Backend::Keenable => keenable_search(settings, query, limit).await,
        Backend::Searxng => searxng_search(settings, query, limit).await,
        Backend::BraveFree => brave_search(settings, query, limit).await,
        Backend::Firecrawl => search_failure("Firecrawl is not served by this module"),
    }
}

fn tavily_missing_key(action: &str) -> String {
    format!(
        "TAVILY_API_KEY is not set. Get a key at https://app.tavily.com/home or select Tavily in `hermes tools` for opt-in keyless {action}."
    )
}

async fn tavily_search(settings: &Settings, query: &str, limit: usize) -> Value {
    let Some(key) = &settings.tavily_key else {
        return search_failure(&tavily_missing_key("search"));
    };
    let payload = json!({
        "query": query,
        "max_results": limit.min(SEARCH_LIMIT_CAP),
        "include_raw_content": false,
        "include_images": false,
    });
    match tavily_request(settings, key, "search", &payload).await {
        Ok(Ok(response)) => search_ok(
            objects(response.get("results"))
                .iter()
                .enumerate()
                .map(|(index, row)| {
                    title_hit(
                        text_or_empty(row.get("title")),
                        text_or_empty(row.get("url")),
                        text_or_empty(row.get("content")),
                        index + 1,
                    )
                })
                .collect(),
        ),
        Ok(Err(detail)) => search_failure(&detail),
        Err(error) => search_failure(&format!("Tavily search failed: {error}")),
    }
}

/// `Ok(Ok(json))` on success, `Ok(Err(body))` for a non-2xx reply (shown verbatim), `Err` for
/// transport and parse failures (wrapped by the caller).
async fn tavily_request(
    settings: &Settings,
    key: &str,
    endpoint: &str,
    payload: &Value,
) -> Result<Result<Value, String>, String> {
    let url = format!(
        "{}/{endpoint}",
        base(settings.tavily_url.as_ref(), TAVILY_URL)
    );
    let request = client(Duration::from_secs(60))?
        .post(url)
        .header("X-Client-Name", "hermes-agent")
        .bearer_auth(key)
        .json(payload);
    let reply = send(request).await?;
    if !reply.ok() {
        return Ok(Err(reply.detail()));
    }
    reply.json().map(Ok)
}

async fn perplexity_request(
    settings: &Settings,
    endpoint: &str,
    payload: &Value,
) -> Result<Result<Value, String>, String> {
    let Some(key) = &settings.perplexity_key else {
        return Ok(Err(
            "PERPLEXITY_API_KEY is not set. Get a key at https://www.perplexity.ai/account/api"
                .to_owned(),
        ));
    };
    let url = format!(
        "{}/{endpoint}",
        base(settings.perplexity_url.as_ref(), PERPLEXITY_URL)
    );
    let request = client(Duration::from_secs(60))?
        .post(url)
        .bearer_auth(key)
        .header("HTTP-Referer", "https://hermes-agent.nousresearch.com")
        .header("X-Title", "Hermes Agent")
        .header("X-Pplx-Integration", "hermes-agent")
        .json(payload);
    let reply = send(request).await?;
    if !reply.ok() {
        return Ok(Err(reply.detail()));
    }
    reply.json().map(Ok)
}

async fn perplexity_search(settings: &Settings, query: &str, limit: usize) -> Value {
    let payload = json!({
        "query": query,
        "max_results": limit.clamp(1, SEARCH_LIMIT_CAP),
        "search_context_size": "low",
    });
    match perplexity_request(settings, "search", &payload).await {
        Ok(Ok(response)) => search_ok(
            objects(response.get("results"))
                .iter()
                .enumerate()
                .map(|(index, row)| {
                    title_hit(
                        text_or_empty(row.get("title")),
                        text_or_empty(row.get("url")),
                        text_or_empty(row.get("snippet")),
                        index + 1,
                    )
                })
                .collect(),
        ),
        Ok(Err(detail)) => search_failure(&detail),
        Err(error) => search_failure(&format!("Perplexity search failed: {error}")),
    }
}

/// An SDK-style failure: `<Vendor> <kind> failed: HTTP <code>: <body>`.
async fn sdk_post(
    request: Result<reqwest::RequestBuilder, String>,
    vendor: &str,
    kind: &str,
) -> Result<Value, String> {
    let failed = |detail: String| format!("{vendor} {kind} failed: {detail}");
    let reply = send(request.map_err(&failed)?).await.map_err(&failed)?;
    if !reply.ok() {
        return Err(failed(format!(
            "HTTP {}: {}",
            reply.status,
            reply.body.trim()
        )));
    }
    reply.json().map_err(failed)
}

fn exa_post(
    settings: &Settings,
    key: &str,
    path: &str,
    body: &Value,
) -> Result<reqwest::RequestBuilder, String> {
    Ok(client(Duration::from_secs(60))?
        .post(format!(
            "{}{path}",
            base(settings.exa_url.as_ref(), EXA_URL)
        ))
        .header("x-api-key", key)
        .header("x-exa-integration", "hermes-agent")
        .json(body))
}

async fn exa_search(settings: &Settings, query: &str, limit: usize) -> Value {
    let Some(key) = &settings.exa_key else {
        return search_failure(EXA_MISSING_KEY);
    };
    let body = json!({"query": query, "numResults": limit, "contents": {"highlights": true}});
    match sdk_post(exa_post(settings, key, "/search", &body), "Exa", "search").await {
        Ok(response) => search_ok(
            objects(response.get("results"))
                .iter()
                .enumerate()
                .map(|(index, row)| {
                    web_hit(
                        text_or_empty(row.get("url")),
                        text_or_empty(row.get("title")),
                        joined_strings(row, "highlights", " "),
                        index + 1,
                    )
                })
                .collect(),
        ),
        Err(error) => search_failure(&error),
    }
}

fn parallel_post(
    settings: &Settings,
    key: &str,
    path: &str,
    body: &Value,
) -> Result<reqwest::RequestBuilder, String> {
    Ok(client(Duration::from_secs(120))?
        .post(format!(
            "{}{path}",
            base(settings.parallel_url.as_ref(), PARALLEL_URL)
        ))
        .header("x-api-key", key)
        .header("parallel-beta", "search-extract-2025-10-10")
        .json(body))
}

/// `PARALLEL_SEARCH_MODE`: `agentic` (default), `fast` or `one-shot`.
fn parallel_mode(settings: &Settings) -> &'static str {
    match settings
        .parallel_mode
        .as_deref()
        .unwrap_or("agentic")
        .trim()
        .to_lowercase()
        .as_str()
    {
        "fast" => "fast",
        "one-shot" => "one-shot",
        _ => "agentic",
    }
}

async fn parallel_search(settings: &Settings, query: &str, limit: usize) -> Value {
    let Some(key) = &settings.parallel_key else {
        return search_failure(PARALLEL_MISSING_KEY);
    };
    let body = json!({
        "search_queries": [query],
        "objective": query,
        "mode": parallel_mode(settings),
        "max_results": limit.min(SEARCH_LIMIT_CAP),
    });
    let request = parallel_post(settings, key, "/v1beta/search", &body);
    match sdk_post(request, "Parallel", "search").await {
        Ok(response) => search_ok(
            objects(response.get("results"))
                .iter()
                .enumerate()
                .map(|(index, row)| {
                    web_hit(
                        text_or_empty(row.get("url")),
                        text_or_empty(row.get("title")),
                        joined_strings(row, "excerpts", " "),
                        index + 1,
                    )
                })
                .collect(),
        ),
        Err(error) => search_failure(&error),
    }
}

fn keenable_request(
    settings: &Settings,
    key: &str,
    method: reqwest::Method,
    path: &str,
) -> Result<reqwest::RequestBuilder, String> {
    Ok(client(Duration::from_secs(30))?
        .request(
            method,
            format!(
                "{}{path}",
                base(settings.keenable_url.as_ref(), KEENABLE_URL)
            ),
        )
        .header("X-Keenable-Title", "hermes-agent")
        .bearer_auth(key))
}

async fn keenable_search(settings: &Settings, query: &str, limit: usize) -> Value {
    let Some(key) = &settings.keenable_key else {
        return search_failure("KEENABLE_API_KEY is not set");
    };
    let request =
        keenable_request(settings, key, reqwest::Method::POST, "/v1/search").map(|request| {
            request.json(&json!({"query": query, "max_results": limit.clamp(1, SEARCH_LIMIT_CAP)}))
        });
    let failed = |detail: String| search_failure(&format!("Keenable search failed: {detail}"));
    let reply = match request {
        Ok(request) => match send(request).await {
            Ok(reply) => reply,
            Err(error) => return failed(error),
        },
        Err(error) => return failed(error),
    };
    if !reply.ok() {
        return failed(reply.detail());
    }
    let response = match reply.json() {
        Ok(response) => response,
        Err(error) => return failed(error),
    };
    search_ok(
        objects(response.get("results"))
            .iter()
            .enumerate()
            .map(|(index, row)| {
                let first = |name: &str| {
                    row.get(name)
                        .and_then(Value::as_str)
                        .filter(|text| !text.is_empty())
                };
                web_hit(
                    text_or_empty(row.get("url")),
                    text_or_empty(row.get("title")),
                    first("snippet")
                        .or_else(|| first("description"))
                        .unwrap_or_default()
                        .to_owned(),
                    index + 1,
                )
            })
            .collect(),
    )
}

/// GET with a JSON reply; `Err` carries the tool-level search failure.
async fn get_json(
    label: &str,
    reach_target: &str,
    request: Result<reqwest::RequestBuilder, String>,
) -> Result<Value, Value> {
    let unreachable =
        |error: String| search_failure(&format!("Could not reach {reach_target}: {error}"));
    let reply = send(request.map_err(unreachable)?)
        .await
        .map_err(unreachable)?;
    if !reply.ok() {
        return Err(search_failure(&format!(
            "{label} returned HTTP {}",
            reply.status
        )));
    }
    reply
        .json()
        .map_err(|_| search_failure(&format!("Could not parse {label} response as JSON")))
}

async fn searxng_search(settings: &Settings, query: &str, limit: usize) -> Value {
    let Some(url) = &settings.searxng_url else {
        return search_failure("SEARXNG_URL is not set");
    };
    let base = url.trim_end_matches('/').to_owned();
    let request = client(Duration::from_secs(15)).map(|client| {
        client
            .get(format!("{base}/search"))
            .query(&[("q", query), ("format", "json"), ("pageno", "1")])
            .header("Accept", "application/json")
    });
    let data = match get_json("SearXNG", &format!("SearXNG at {base}"), request).await {
        Ok(data) => data,
        Err(failure) => return failure,
    };
    let mut rows = objects(data.get("results"));
    let score = |row: &Map<String, Value>| match row.get("score") {
        Some(Value::Number(number)) => number.as_f64().unwrap_or(0.0),
        Some(Value::String(text)) => text.trim().parse().unwrap_or(0.0),
        _ => 0.0,
    };
    rows.sort_by(|a, b| score(b).total_cmp(&score(a)));
    rows.truncate(limit);
    search_ok(
        rows.iter()
            .enumerate()
            .map(|(index, row)| {
                title_hit(
                    pystr(row.get("title"), ""),
                    pystr(row.get("url"), ""),
                    pystr(row.get("content"), ""),
                    index + 1,
                )
            })
            .collect(),
    )
}

async fn brave_search(settings: &Settings, query: &str, limit: usize) -> Value {
    let Some(key) = &settings.brave_key else {
        return search_failure("BRAVE_SEARCH_API_KEY is not set");
    };
    let url = settings
        .brave_url
        .clone()
        .unwrap_or_else(|| BRAVE_URL.to_owned());
    let count = limit.clamp(1, 20).to_string();
    let request = client(Duration::from_secs(15)).map(|client| {
        client
            .get(url)
            .query(&[("q", query), ("count", count.as_str())])
            .header("X-Subscription-Token", key.as_str())
            .header("Accept", "application/json")
    });
    let data = match get_json("Brave Search", "Brave Search", request).await {
        Ok(data) => data,
        Err(failure) => return failure,
    };
    let rows = objects(data.get("web").and_then(|web| web.get("results")));
    search_ok(
        rows.iter()
            .take(limit)
            .enumerate()
            .map(|(index, row)| {
                title_hit(
                    pystr(row.get("title"), ""),
                    pystr(row.get("url"), ""),
                    pystr(row.get("description"), ""),
                    index + 1,
                )
            })
            .collect(),
    )
}

// ---- extract -----------------------------------------------------------------------------

/// Vendor-ordered entries; the caller aligns them positionally with the requested URLs.
pub(super) async fn extract(settings: &Settings, backend: Backend, urls: &[String]) -> Vec<Entry> {
    match backend {
        Backend::Tavily => tavily_extract(settings, urls).await,
        Backend::Perplexity => perplexity_extract(settings, urls).await,
        Backend::Exa => exa_extract(settings, urls).await,
        Backend::Parallel => parallel_extract(settings, urls).await,
        Backend::Keenable => keenable_extract(settings, urls).await,
        Backend::Firecrawl | Backend::Searxng | Backend::BraveFree => {
            fail_all(urls, "this backend cannot extract")
        }
    }
}

pub(super) fn fail_all(urls: &[String], error: &str) -> Vec<Entry> {
    urls.iter()
        .map(|url| Entry::failure(url, error.to_owned()))
        .collect()
}

fn document(url: &str, title: &str, content: &str) -> Entry {
    Entry {
        url: url.to_owned(),
        title: title.to_owned(),
        content: content.to_owned(),
        raw: content.to_owned(),
        error: None,
        blocked: None,
    }
}

/// `HTTP <status> from origin[: reason]` when the target answered >= 400.
fn origin_error(status: Option<i64>, reason: Option<&str>) -> Option<String> {
    let code = status.filter(|code| *code >= 400)?;
    Some(
        match reason.map(str::trim).filter(|text| !text.is_empty()) {
            Some(reason) => format!("HTTP {code} from origin: {reason}"),
            None => format!("HTTP {code} from origin"),
        },
    )
}

/// A vendor's own per-URL failure; an origin status keeps the body as content.
fn vendor_error(url: &str, status: Option<i64>, reason: Option<&str>, body: Option<&str>) -> Entry {
    if let Some(origin) = origin_error(status, None) {
        let mut entry = Entry::failure(url, origin);
        entry.content = body.unwrap_or_default().to_owned();
        return entry;
    }
    let text = body
        .filter(|text| !text.is_empty())
        .or(reason.filter(|text| !text.is_empty()))
        .unwrap_or("extraction failed");
    Entry::failure(url, text.to_owned())
}

async fn tavily_extract(settings: &Settings, urls: &[String]) -> Vec<Entry> {
    let Some(key) = &settings.tavily_key else {
        return fail_all(urls, &tavily_missing_key("extract"));
    };
    let payload = json!({"urls": urls, "include_images": false});
    let response = match tavily_request(settings, key, "extract", &payload).await {
        Ok(Ok(response)) => response,
        Ok(Err(detail)) => return fail_all(urls, &detail),
        Err(error) => return fail_all(urls, &format!("Tavily extract failed: {error}")),
    };
    let mut entries: Vec<Entry> = objects(response.get("results"))
        .iter()
        .map(|row| {
            let content = match text_or_empty(row.get("raw_content")) {
                text if !text.is_empty() => text,
                _ => text_or_empty(row.get("content")),
            };
            document(
                &text_or_empty(row.get("url")),
                &text_or_empty(row.get("title")),
                &content,
            )
        })
        .collect();
    entries.extend(objects(response.get("failed_results")).iter().map(|row| {
        Entry::failure(
            &text_or_empty(row.get("url")),
            row.get("error")
                .and_then(Value::as_str)
                .unwrap_or("extraction failed")
                .to_owned(),
        )
    }));
    entries.extend(
        response
            .get("failed_urls")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|url| Entry::failure(&pystr(Some(url), ""), "extraction failed".to_owned())),
    );
    entries
}

/// Query for Perplexity's relevance-ranked snippets: the URLs' own path words.
pub(super) fn query_for_urls(urls: &[String]) -> String {
    let mut words: Vec<String> = Vec::new();
    for url in urls {
        let parsed = reqwest::Url::parse(url).ok();
        let path = parsed.as_ref().map_or("", reqwest::Url::path);
        for token in path.replace(['-', '_', '/'], " ").split_whitespace() {
            let lower = token.to_lowercase();
            if !words.contains(&lower) && !token.chars().all(|c| c.is_ascii_digit()) {
                words.push(lower);
            }
        }
        if path.trim_matches('/').is_empty() {
            let host = parsed.as_ref().and_then(|url| {
                url.host_str().map(|host| match url.port() {
                    Some(port) => format!("{host}:{port}"),
                    None => host.to_owned(),
                })
            });
            words.push(host.unwrap_or_default());
        }
    }
    let joined: String = words.join(" ").chars().take(500).collect();
    if joined.is_empty() {
        urls.join(" ").chars().take(500).collect()
    } else {
        joined
    }
}

async fn perplexity_extract(settings: &Settings, urls: &[String]) -> Vec<Entry> {
    let payload = json!({
        "query": query_for_urls(urls),
        "urls": urls,
        "max_tokens": PERPLEXITY_MAX_TOKENS,
        "max_tokens_per_page": PERPLEXITY_MAX_TOKENS_PER_PAGE,
    });
    let response = match perplexity_request(settings, "sdk/content/snippets", &payload).await {
        Ok(Ok(response)) => response,
        Ok(Err(detail)) => return fail_all(urls, &detail),
        Err(error) => return fail_all(urls, &format!("Perplexity extract failed: {error}")),
    };
    let rows = objects(response.get("results"));
    urls.iter()
        .map(|url| {
            let row = rows
                .iter()
                .find(|row| row.get("url").and_then(Value::as_str) == Some(url.as_str()));
            let text = row
                .map(|row| text_or_empty(row.get("text")))
                .unwrap_or_default();
            let error = row
                .and_then(|row| row.get("error"))
                .filter(|error| !error.is_null() && error.as_str() != Some(""))
                .map(|error| pystr(Some(error), ""));
            let mut entry = document(url, "", &text);
            if let Some(error) = error {
                entry.error = Some(bounded(&error));
            } else if text.is_empty() {
                entry.error = Some("no content returned".to_owned());
            }
            entry
        })
        .collect()
}

/// The origin status an Exa crawl tag ends with (`CRAWL_HTTP_429`, `CRAWL_NOT_FOUND`).
fn exa_crawl_status(tag: &str) -> Option<i64> {
    let tag = tag.trim_end();
    if tag.ends_with("CRAWL_NOT_FOUND") {
        return Some(404);
    }
    let digits = tag.rsplit_once("CRAWL_HTTP_")?.1;
    if digits.len() == 3 {
        digits.parse().ok()
    } else {
        None
    }
}

async fn exa_extract(settings: &Settings, urls: &[String]) -> Vec<Entry> {
    let Some(key) = &settings.exa_key else {
        return fail_all(urls, EXA_MISSING_KEY);
    };
    let body = json!({"urls": urls, "text": true});
    let request = exa_post(settings, key, "/contents", &body);
    let response = match sdk_post(request, "Exa", "extract").await {
        Ok(response) => response,
        Err(error) => return fail_all(urls, &error),
    };
    let mut entries: Vec<Entry> = objects(response.get("results"))
        .iter()
        .map(|row| {
            document(
                &text_or_empty(row.get("url")),
                &text_or_empty(row.get("title")),
                &text_or_empty(row.get("text")),
            )
        })
        .collect();
    for status in objects(response.get("statuses")) {
        if status.get("status").and_then(Value::as_str) != Some("error") {
            continue;
        }
        let error = status.get("error").and_then(Value::as_object);
        let tag = error
            .and_then(|error| error.get("tag"))
            .and_then(Value::as_str);
        let code = error
            .and_then(|error| {
                error
                    .get("httpStatusCode")
                    .or_else(|| error.get("http_status_code"))
            })
            .and_then(Value::as_i64)
            .or_else(|| tag.and_then(exa_crawl_status));
        entries.push(vendor_error(
            &text_or_empty(status.get("id")),
            code,
            tag,
            None,
        ));
    }
    entries
}

async fn parallel_extract(settings: &Settings, urls: &[String]) -> Vec<Entry> {
    let Some(key) = &settings.parallel_key else {
        return fail_all(urls, PARALLEL_MISSING_KEY);
    };
    let body = json!({"urls": urls, "full_content": true});
    let request = parallel_post(settings, key, "/v1beta/extract", &body);
    let response = match sdk_post(request, "Parallel", "extract").await {
        Ok(response) => response,
        Err(error) => return fail_all(urls, &error),
    };
    let mut entries: Vec<Entry> = objects(response.get("results"))
        .iter()
        .map(|row| {
            let full = text_or_empty(row.get("full_content"));
            let content = if full.is_empty() {
                joined_strings(row, "excerpts", "\n\n")
            } else {
                full
            };
            document(
                &text_or_empty(row.get("url")),
                &text_or_empty(row.get("title")),
                &content,
            )
        })
        .collect();
    entries.extend(objects(response.get("errors")).iter().map(|row| {
        vendor_error(
            &text_or_empty(row.get("url")),
            row.get("http_status_code").and_then(Value::as_i64),
            row.get("error_type").and_then(Value::as_str),
            row.get("content").and_then(Value::as_str),
        )
    }));
    entries
}

/// Keenable describes the target's answer, not its own refusal, in these messages.
fn keenable_origin_error(status: u16, body: &str) -> Option<String> {
    let data: Value = serde_json::from_str(body).ok()?;
    let message = pystr(data.as_object()?.get("message"), "");
    let message = message.trim();
    let lower = message.to_lowercase();
    if lower.starts_with("the target server") || lower.starts_with("the page does not exist") {
        origin_error(Some(i64::from(status)), Some(message))
    } else {
        None
    }
}

async fn keenable_extract(settings: &Settings, urls: &[String]) -> Vec<Entry> {
    let Some(key) = &settings.keenable_key else {
        return fail_all(urls, "KEENABLE_API_KEY is not set");
    };
    let mut entries = Vec::new();
    for url in urls {
        let failed =
            |detail: String| Entry::failure(url, format!("Keenable extract failed: {detail}"));
        let request = keenable_request(settings, key, reqwest::Method::GET, "/v1/fetch")
            .map(|request| request.query(&[("url", url.as_str())]));
        let reply = match request {
            Ok(request) => send(request).await,
            Err(error) => Err(error),
        };
        let reply = match reply {
            Ok(reply) => reply,
            Err(error) => {
                entries.push(failed(error));
                continue;
            }
        };
        if !reply.ok() {
            entries.push(match keenable_origin_error(reply.status, &reply.body) {
                Some(origin) => Entry::failure(url, origin),
                None => failed(reply.detail()),
            });
            continue;
        }
        match reply.json() {
            Ok(data) => {
                let pick = |name: &str| {
                    data.get(name)
                        .and_then(Value::as_str)
                        .filter(|text| !text.is_empty())
                };
                entries.push(document(
                    pick("url").unwrap_or(url),
                    pick("title").unwrap_or_default(),
                    pick("content").unwrap_or_default(),
                ));
            }
            Err(error) => entries.push(failed(error)),
        }
    }
    entries
}

/// Positional merge as upstream's `_merge_in_order`: a short vendor list leaves later URLs
/// with the no-result error.
pub(super) fn align(urls: &[String], mut entries: Vec<Entry>) -> Vec<Entry> {
    entries.truncate(urls.len());
    while entries.len() < urls.len() {
        entries.push(Entry::failure(&urls[entries.len()], NO_RESULT.to_owned()));
    }
    entries
}
