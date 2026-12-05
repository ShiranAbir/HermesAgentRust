//! Per-call cost estimation: the bundled subset of upstream `agent.usage_pricing`.
//!
//! Rates are USD per million tokens stored as integer thousandths of a dollar so the
//! arithmetic is exact (upstream uses `Decimal`). Only the official-docs snapshot for
//! the Anthropic, OpenAI, Google and DeepSeek direct routes is bundled; every other
//! route prices as `unknown`.

use hermes_contracts::TokenUsage;

/// What the model adapter bills against. `provider` may be empty when only a URL is known.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct BillingRoute {
    pub provider: String,
    pub model: String,
    pub base_url: String,
}

/// One session-level usage delta: the counters, the route and the priced cost.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UsageRecord {
    pub usage: TokenUsage,
    pub model: Option<String>,
    pub billing_provider: Option<String>,
    pub billing_base_url: Option<String>,
    pub billing_mode: Option<String>,
    pub estimated_cost_usd: Option<f64>,
    pub cost_status: Option<String>,
    pub cost_source: Option<String>,
    pub pricing_version: Option<String>,
}

#[derive(Clone, Copy, Debug)]
struct Tier {
    threshold: u64,
    input: u64,
    output: u64,
    cache_read: Option<u64>,
    cache_write: Option<u64>,
}

#[derive(Clone, Copy, Debug)]
struct Entry {
    input: u64,
    output: u64,
    cache_read: Option<u64>,
    cache_write: Option<u64>,
    /// Whole-request rates once the prompt exceeds the threshold (Google semantics).
    above: Option<Tier>,
    version: &'static str,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CostResult {
    pub amount_usd: Option<f64>,
    pub status: &'static str,
    pub source: &'static str,
    pub pricing_version: Option<&'static str>,
}

impl CostResult {
    fn unknown() -> Self {
        Self {
            amount_usd: None,
            status: "unknown",
            source: "none",
            pricing_version: None,
        }
    }
}

/// `"3.125"` to 3125 thousandths. The bundled table only uses up to three decimals.
const fn milli(text: &str) -> u64 {
    let bytes = text.as_bytes();
    let mut whole = 0;
    let mut fraction = 0;
    let mut digits = 0;
    let mut seen_dot = false;
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte == b'.' {
            seen_dot = true;
        } else if seen_dot {
            if digits < 3 {
                fraction = fraction * 10 + (byte - b'0') as u64;
                digits += 1;
            }
        } else {
            whole = whole * 10 + (byte - b'0') as u64;
        }
        index += 1;
    }
    while digits < 3 {
        fraction *= 10;
        digits += 1;
    }
    whole * 1000 + fraction
}

const fn four(rates: (&str, &str, &str, &str), version: &'static str) -> Entry {
    Entry {
        input: milli(rates.0),
        output: milli(rates.1),
        cache_read: Some(milli(rates.2)),
        cache_write: Some(milli(rates.3)),
        above: None,
        version,
    }
}

const fn three(input: &str, output: &str, read: &str, version: &'static str) -> Entry {
    Entry {
        input: milli(input),
        output: milli(output),
        cache_read: Some(milli(read)),
        cache_write: None,
        above: None,
        version,
    }
}

const OPUS: (&str, &str, &str, &str) = ("5.00", "25.00", "0.50", "6.25");
const SONNET: (&str, &str, &str, &str) = ("3.00", "15.00", "0.30", "3.75");
const OPUS_5_5: (&str, &str, &str, &str) = ("4.00", "20.00", "0.20", "5.00");
const FABLE_5_2: (&str, &str, &str, &str) = ("8.00", "40.00", "0.20", "10.00");

const ANTHROPIC_2026_05: &str = "anthropic-pricing-2026-05";
const GOOGLE_2026_07: &str = "google-pricing-2026-07-07";
const OPENAI_2026_03: &str = "openai-pricing-2026-03-16";

/// `(provider, model ids sharing the row, entry)` from the pinned `_SNAPSHOTS`.
const SNAPSHOT: &[(&str, &[&str], Entry)] = &[
    (
        "openai",
        &["gpt-5.6-sol", "gpt-5.6-sol-pro", "gpt-5.6-sol-900k"],
        four(("5.00", "30.00", "0.50", "6.25"), "openai-gpt-5.6-2026-07"),
    ),
    (
        "openai",
        &["gpt-5.6-terra", "gpt-5.6-terra-pro", "gpt-5.6-terra-900k"],
        four(("2.50", "15.00", "0.25", "3.125"), "openai-gpt-5.6-2026-07"),
    ),
    (
        "openai",
        &["gpt-5.6-luna", "gpt-5.6-luna-pro", "gpt-5.6-luna-900k"],
        four(("1.00", "6.00", "0.10", "1.25"), "openai-gpt-5.6-2026-07"),
    ),
    (
        "anthropic",
        &[
            "claude-opus-4-8",
            "claude-opus-4-7",
            "claude-opus-4-7-20250507",
            "claude-opus-4-6",
            "claude-opus-4-6-20250414",
            "claude-opus-4-5",
        ],
        four(OPUS, ANTHROPIC_2026_05),
    ),
    (
        "anthropic",
        &[
            "claude-sonnet-4-6",
            "claude-sonnet-4-6-20250414",
            "claude-sonnet-4-5",
            "claude-sonnet-4-20250514",
            "claude-3-5-sonnet-20241022",
        ],
        four(SONNET, ANTHROPIC_2026_05),
    ),
    (
        "anthropic",
        &["claude-haiku-4-5"],
        four(("1.00", "5.00", "0.10", "1.25"), ANTHROPIC_2026_05),
    ),
    (
        "anthropic",
        &["claude-opus-4-20250514", "claude-3-opus-20240229"],
        four(("15.00", "75.00", "1.50", "18.75"), ANTHROPIC_2026_05),
    ),
    (
        "anthropic",
        &["claude-3-5-haiku-20241022"],
        four(("0.80", "4.00", "0.08", "1.00"), ANTHROPIC_2026_05),
    ),
    (
        "anthropic",
        &["claude-3-haiku-20240307"],
        four(("0.25", "1.25", "0.03", "0.30"), ANTHROPIC_2026_05),
    ),
    (
        "anthropic",
        &["claude-sonnet-5"],
        four(
            ("2.00", "10.00", "0.20", "2.50"),
            "anthropic-pricing-2026-06-intro",
        ),
    ),
    (
        "anthropic",
        &["claude-opus-5"],
        four(OPUS, "anthropic-pricing-2026-09"),
    ),
    (
        "anthropic",
        &["claude-opus-5-5"],
        four(OPUS_5_5, "anthropic-pricing-2026-09"),
    ),
    (
        "anthropic",
        &["claude-fable-5-2", "claude-mythos-5-2"],
        four(FABLE_5_2, "anthropic-pricing-2026-11"),
    ),
    (
        "openai",
        &["gpt-4o"],
        three("2.50", "10.00", "1.25", OPENAI_2026_03),
    ),
    (
        "openai",
        &["gpt-4o-mini"],
        three("0.15", "0.60", "0.075", OPENAI_2026_03),
    ),
    (
        "openai",
        &["gpt-4.1"],
        three("2.00", "8.00", "0.50", OPENAI_2026_03),
    ),
    (
        "openai",
        &["gpt-4.1-mini"],
        three("0.40", "1.60", "0.10", OPENAI_2026_03),
    ),
    (
        "openai",
        &["gpt-4.1-nano"],
        three("0.10", "0.40", "0.025", OPENAI_2026_03),
    ),
    (
        "openai",
        &["o3"],
        three("10.00", "40.00", "2.50", OPENAI_2026_03),
    ),
    (
        "openai",
        &["o3-mini"],
        three("1.10", "4.40", "0.55", OPENAI_2026_03),
    ),
    (
        "deepseek",
        &[
            "deepseek-flash",
            "deepseek-v4-flash",
            "deepseek-chat",
            "deepseek-reasoner",
        ],
        three("0.15", "0.60", "0.003", "deepseek-pricing-2026-09-10"),
    ),
    (
        "deepseek",
        &["deepseek-v4-pro"],
        three("0.66", "1.98", "0.022", "deepseek-pricing-2026-09-10"),
    ),
    (
        "google",
        &["gemini-4-neon"],
        three("3.00", "15.00", "0.15", "google-pricing-2026-11-18"),
    ),
    (
        "google",
        &["gemini-4-hydrogen"],
        three("1.50", "7.50", "0.075", "google-pricing-2026-11-12"),
    ),
    (
        "google",
        &["gemini-4-carbon"],
        three("2.00", "10.00", "0.10", "google-pricing-2026-11-10"),
    ),
    (
        "google",
        &["gemini-4-argon"],
        three("2.00", "10.00", "0.10", "google-pricing-2026-10-13"),
    ),
    (
        "google",
        &["gemini-3.8-flash", "gemini-3.7-flash"],
        three("0.75", "3.75", "0.075", "google-pricing-2026-09-02"),
    ),
    (
        "google",
        &["gemini-3.6-flash"],
        three("1.50", "7.50", "0.15", "google-pricing-2026-07-28"),
    ),
    (
        "google",
        &["gemini-3.5-flash-lite"],
        three("0.30", "2.50", "0.03", "google-pricing-2026-07-28"),
    ),
    (
        "google",
        &["gemini-3.5-flash"],
        three("1.50", "9.00", "0.15", GOOGLE_2026_07),
    ),
    (
        "google",
        &["gemini-3.1-flash-lite", "gemini-3.1-flash-lite-preview"],
        three("0.25", "1.50", "0.025", GOOGLE_2026_07),
    ),
    (
        "google",
        &["gemini-3-pro-preview"],
        three("2.00", "12.00", "0.20", GOOGLE_2026_07),
    ),
    (
        "google",
        &["gemini-3-flash-preview"],
        three("0.50", "3.00", "0.05", GOOGLE_2026_07),
    ),
    (
        "google",
        &["gemini-2.5-flash"],
        three("0.15", "0.60", "0.015", GOOGLE_2026_07),
    ),
    (
        "google",
        &["gemini-2.0-flash"],
        three("0.10", "0.40", "0.01", GOOGLE_2026_07),
    ),
    (
        "google",
        &["gemini-3.1-pro", "gemini-3.1-pro-preview"],
        Entry {
            above: Some(Tier {
                threshold: 200_000,
                input: milli("4.00"),
                output: milli("18.00"),
                cache_read: Some(milli("0.40")),
                cache_write: None,
            }),
            ..three("2.00", "12.00", "0.20", GOOGLE_2026_07)
        },
    ),
    (
        "google",
        &["gemini-2.5-pro"],
        Entry {
            above: Some(Tier {
                threshold: 200_000,
                input: milli("2.50"),
                output: milli("15.00"),
                cache_read: None,
                cache_write: None,
            }),
            ..three("1.25", "10.00", "0.125", GOOGLE_2026_07)
        },
    ),
];

fn lookup(provider: &str, model: &str) -> Option<Entry> {
    SNAPSHOT
        .iter()
        .find(|(owner, models, _)| *owner == provider && models.contains(&model))
        .map(|(_, _, entry)| *entry)
}

/// Replace `digits.digits` with `digits-digits`, left to right without overlap (the
/// pinned `re.sub(r"(\d+)\.(\d+)", r"\1-\2")`).
fn dash_versions(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let mut out = String::with_capacity(name.len());
    let mut index = 0;
    while index < chars.len() {
        if chars[index].is_ascii_digit() {
            let start = index;
            while index < chars.len() && chars[index].is_ascii_digit() {
                index += 1;
            }
            out.extend(&chars[start..index]);
            if chars.get(index) == Some(&'.')
                && chars.get(index + 1).is_some_and(char::is_ascii_digit)
            {
                out.push('-');
                index += 1;
                let start = index;
                while index < chars.len() && chars[index].is_ascii_digit() {
                    index += 1;
                }
                out.extend(&chars[start..index]);
            }
        } else {
            out.push(chars[index]);
            index += 1;
        }
    }
    out
}

fn normalize_anthropic(model: &str) -> String {
    let lowered = model.trim().to_lowercase();
    dash_versions(lowered.strip_prefix("anthropic/").unwrap_or(&lowered))
}

fn host_matches(url: &str, domain: &str) -> bool {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit('@').next().unwrap_or("");
    let host = authority.split(':').next().unwrap_or("").to_lowercase();
    host == domain || host.ends_with(&format!(".{domain}"))
}

/// Port of `resolve_billing_route` for the bundled providers. Returns the snapshot provider
/// key, the bare model id and the billing mode. A route with no provider name is inferred
/// from the endpoint host because the Rust CLI has no separate provider setting.
fn resolve(route: &BillingRoute) -> (String, String, &'static str) {
    let mut provider = route.provider.trim().to_lowercase();
    let mut model = route.model.trim().to_owned();
    if provider.is_empty() {
        if let Some((prefix, bare)) = model.split_once('/')
            && matches!(prefix, "anthropic" | "openai" | "google")
        {
            provider = prefix.to_owned();
            model = bare.to_owned();
        } else {
            let url = route.base_url.as_str();
            provider = [
                ("api.anthropic.com", "anthropic"),
                ("api.openai.com", "openai"),
                ("generativelanguage.googleapis.com", "google"),
                ("aiplatform.googleapis.com", "google"),
                ("api.deepseek.com", "deepseek"),
                ("openrouter.ai", "openrouter"),
            ]
            .iter()
            .find(|(host, _)| host_matches(url, host))
            .map_or("", |(_, name)| name)
            .to_owned();
        }
    }
    let bare = model.rsplit('/').next().unwrap_or("").to_owned();
    match provider.as_str() {
        "openai-codex" => ("openai-codex".into(), model, "subscription_included"),
        "openrouter" => ("openrouter".into(), model, "official_models_api"),
        "nous" => ("nous".into(), model, "official_models_api"),
        "anthropic" => ("anthropic".into(), bare, "official_docs_snapshot"),
        "openai" | "openai-api" => ("openai".into(), bare, "official_docs_snapshot"),
        "google" | "gemini" | "vertex" | "google-gemini" | "google-ai-studio" | "google-vertex"
        | "vertex-ai" => ("google".into(), bare, "official_docs_snapshot"),
        "" => ("unknown".into(), bare, "unknown"),
        _ => (provider, bare, "unknown"),
    }
}

fn entry_for(provider: &str, model: &str) -> Option<Entry> {
    let lowered = model.to_lowercase();
    lookup(provider, &lowered).or_else(|| {
        if provider != "anthropic" {
            return None;
        }
        let normalized = normalize_anthropic(&lowered);
        (normalized != lowered)
            .then(|| lookup(provider, &normalized))
            .flatten()
    })
}

/// Port of `estimate_usage_cost` for the bundled snapshot (no served-tier or fast-mode
/// surcharges, no live catalogs).
pub fn estimate_usage_cost(route: &BillingRoute, usage: &TokenUsage) -> CostResult {
    let (provider, model, mode) = resolve(route);
    if mode == "subscription_included" {
        return CostResult {
            amount_usd: Some(0.0),
            status: "included",
            source: "none",
            pricing_version: Some("included-route"),
        };
    }
    let Some(entry) = entry_for(&provider, &model) else {
        return CostResult::unknown();
    };
    let prompt = usage
        .input_tokens
        .saturating_add(usage.cache_read_tokens)
        .saturating_add(usage.cache_write_tokens);
    let tier = entry.above.filter(|tier| prompt > tier.threshold);
    let input = tier.map_or(entry.input, |tier| tier.input);
    let output = tier.map_or(entry.output, |tier| tier.output);
    let cache_read = tier.and_then(|tier| tier.cache_read).or(entry.cache_read);
    let cache_write = tier.and_then(|tier| tier.cache_write).or(entry.cache_write);
    // The table's write rate is the 5-minute tier (1.25x input); 1-hour writes bill at 2x input.
    let one_hour = usage.cache_write_1h_tokens.min(usage.cache_write_tokens);
    let mut buckets = vec![
        (usage.input_tokens, Some(input)),
        (usage.output_tokens, Some(output)),
        (usage.cache_read_tokens, cache_read),
    ];
    if one_hour > 0 {
        buckets.push((usage.cache_write_tokens - one_hour, cache_write));
        buckets.push((one_hour, Some(input.saturating_mul(2))));
    } else {
        buckets.push((usage.cache_write_tokens, cache_write));
    }
    let mut thousandths: u128 = 0;
    for (tokens, rate) in buckets {
        match rate {
            Some(rate) => thousandths += u128::from(tokens) * u128::from(rate),
            None if tokens > 0 => return CostResult::unknown(),
            None => {}
        }
    }
    CostResult {
        amount_usd: Some(thousandths as f64 / 1_000_000_000.0),
        status: "estimated",
        source: "official_docs_snapshot",
        pricing_version: Some(entry.version),
    }
}

/// Build the durable usage delta for one completed model call.
pub fn usage_record(route: Option<&BillingRoute>, usage: TokenUsage) -> UsageRecord {
    let Some(route) = route else {
        return UsageRecord {
            usage,
            ..UsageRecord::default()
        };
    };
    let cost = estimate_usage_cost(route, &usage);
    let (provider, _, _) = resolve(route);
    UsageRecord {
        usage,
        model: (!route.model.is_empty()).then(|| route.model.clone()),
        billing_provider: (provider != "unknown").then_some(provider),
        billing_base_url: (!route.base_url.is_empty()).then(|| route.base_url.clone()),
        billing_mode: (cost.status == "included").then(|| "subscription_included".to_owned()),
        estimated_cost_usd: cost.amount_usd,
        cost_status: Some(cost.status.to_owned()),
        cost_source: Some(cost.source.to_owned()),
        pricing_version: cost.pricing_version.map(str::to_owned),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route(provider: &str, model: &str, url: &str) -> BillingRoute {
        BillingRoute {
            provider: provider.into(),
            model: model.into(),
            base_url: url.into(),
        }
    }

    fn assert_close(actual: Option<f64>, expected: f64) {
        let actual = actual.expect("priced");
        assert!((actual - expected).abs() < 1e-9, "{actual} != {expected}");
    }

    #[test]
    fn prices_each_bucket_at_its_own_rate() {
        let usage = TokenUsage {
            input_tokens: 1_000_000,
            output_tokens: 100_000,
            cache_read_tokens: 2_000_000,
            cache_write_tokens: 400_000,
            ..TokenUsage::default()
        };
        let cost = estimate_usage_cost(&route("anthropic", "claude-sonnet-4-5", ""), &usage);
        // 3.00 + 1.50 + 0.60 + 1.50
        assert_close(cost.amount_usd, 6.6);
        assert_eq!(cost.status, "estimated");
        assert_eq!(cost.pricing_version, Some("anthropic-pricing-2026-05"));
    }

    #[test]
    fn one_hour_cache_writes_bill_at_double_input() {
        let usage = TokenUsage {
            cache_write_tokens: 1_000_000,
            cache_write_1h_tokens: 400_000,
            ..TokenUsage::default()
        };
        let cost = estimate_usage_cost(&route("anthropic", "claude-sonnet-4-5", ""), &usage);
        // 600k at 3.75 plus 400k at 6.00
        assert_close(cost.amount_usd, 4.65);
    }

    #[test]
    fn dotted_anthropic_ids_and_prefixes_normalize() {
        let usage = TokenUsage {
            input_tokens: 1_000_000,
            ..TokenUsage::default()
        };
        for model in ["claude-opus-4.7", "anthropic/claude-opus-4.7"] {
            let cost = estimate_usage_cost(&route("anthropic", model, ""), &usage);
            assert_close(cost.amount_usd, 5.0);
        }
    }

    #[test]
    fn provider_is_inferred_from_the_endpoint_host() {
        let usage = TokenUsage {
            output_tokens: 1_000_000,
            ..TokenUsage::default()
        };
        let cost = estimate_usage_cost(
            &route("", "gpt-4o", "https://api.openai.com/v1/chat/completions"),
            &usage,
        );
        assert_close(cost.amount_usd, 10.0);
        let spoof = estimate_usage_cost(
            &route("", "gpt-4o", "https://api.openai.com.evil.test/v1"),
            &usage,
        );
        assert_eq!(spoof.status, "unknown");
        assert_eq!(spoof.amount_usd, None);
    }

    #[test]
    fn google_pro_switches_to_whole_request_above_rates() {
        let small = TokenUsage {
            input_tokens: 100_000,
            output_tokens: 1_000_000,
            ..TokenUsage::default()
        };
        let large = TokenUsage {
            input_tokens: 300_000,
            output_tokens: 1_000_000,
            ..TokenUsage::default()
        };
        let route = route("google", "gemini-2.5-pro", "");
        assert_close(estimate_usage_cost(&route, &small).amount_usd, 10.125);
        assert_close(estimate_usage_cost(&route, &large).amount_usd, 15.75);
    }

    #[test]
    fn missing_rate_with_tokens_is_unknown_and_codex_is_included() {
        let usage = TokenUsage {
            cache_write_tokens: 10,
            ..TokenUsage::default()
        };
        // gpt-4o has no cache-write rate.
        let cost = estimate_usage_cost(&route("openai", "gpt-4o", ""), &usage);
        assert_eq!(cost.status, "unknown");
        let included = estimate_usage_cost(&route("openai-codex", "gpt-5", ""), &usage);
        assert_eq!(included.status, "included");
        assert_eq!(included.amount_usd, Some(0.0));
        let unpriced =
            estimate_usage_cost(&route("", "local-model", "http://127.0.0.1:1/v1"), &usage);
        assert_eq!(unpriced.status, "unknown");
    }

    #[test]
    fn dash_versions_matches_the_regex_semantics() {
        assert_eq!(dash_versions("claude-opus-4.7"), "claude-opus-4-7");
        assert_eq!(dash_versions("a1.2.3"), "a1-2.3");
        assert_eq!(dash_versions("v1."), "v1.");
    }
}
