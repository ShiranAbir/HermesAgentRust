use hermes_config::model::ModelConfig;
use hermes_runtime::compaction::CompactionPolicy;

/// Build the runtime policy from `compression.*` and `model.context_length`.
pub fn policy(config: &ModelConfig) -> CompactionPolicy {
    let defaults = CompactionPolicy::default();
    let compression = &config.compression;
    CompactionPolicy {
        enabled: compression.enabled.unwrap_or(true),
        threshold_percent: compression.threshold.unwrap_or(defaults.threshold_percent),
        threshold_tokens_cap: compression.threshold_tokens,
        protect_first_n: compression
            .protect_first_n
            .unwrap_or(defaults.protect_first_n),
        protect_last_n: compression
            .protect_last_n
            .unwrap_or(defaults.protect_last_n),
        abort_on_summary_failure: compression.abort_on_summary_failure.unwrap_or(false),
        context_length: config.context_length.unwrap_or(defaults.context_length),
        max_tokens: config.max_tokens,
        today: chrono::Local::now().format("%Y-%m-%d").to_string(),
        ..defaults
    }
}
