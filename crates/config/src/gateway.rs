use std::io;

use saphyr::Scalar;

use crate::yaml::{document_for, field, scalar};

/// Upstream default for `gateway.api_server.max_concurrent_runs`.
pub const DEFAULT_MAX_CONCURRENT_RUNS: usize = 10;

/// `gateway.api_server.max_concurrent_runs`: `0` disables the cap, a negative value
/// reads as `0`, and an absent or non-numeric value keeps the default of 10.
pub fn max_concurrent_runs(document: &str) -> io::Result<usize> {
    let Some(root) = document_for(document)? else {
        return Ok(DEFAULT_MAX_CONCURRENT_RUNS);
    };
    let value = field(&root, "gateway")
        .and_then(|section| field(section, "api_server"))
        .and_then(|section| field(section, "max_concurrent_runs"))
        .and_then(scalar);
    let parsed = match value {
        Some(Scalar::Integer(value)) => Some(value),
        Some(Scalar::Boolean(value)) => Some(i64::from(value)),
        Some(Scalar::FloatingPoint(value)) if value.into_inner().is_finite() =>
        {
            #[allow(clippy::cast_possible_truncation)]
            Some(value.into_inner().trunc() as i64)
        }
        Some(Scalar::String(text)) => text.trim().parse::<i64>().ok(),
        _ => None,
    };
    Ok(parsed.map_or(DEFAULT_MAX_CONCURRENT_RUNS, |value| {
        usize::try_from(value).unwrap_or(0)
    }))
}

#[cfg(test)]
mod tests {
    use super::max_concurrent_runs;

    fn read(tail: &str) -> usize {
        max_concurrent_runs(&format!("gateway:\n  api_server:\n    {tail}\n")).unwrap()
    }

    #[test]
    fn reads_the_cap_with_upstream_defaults() {
        assert_eq!(max_concurrent_runs("").unwrap(), 10);
        assert_eq!(max_concurrent_runs("model: x\n").unwrap(), 10);
        assert_eq!(read("max_concurrent_runs: 3"), 3);
        assert_eq!(read("max_concurrent_runs: 0"), 0);
        assert_eq!(read("max_concurrent_runs: -4"), 0);
        assert_eq!(read("max_concurrent_runs: '7'"), 7);
        assert_eq!(read("max_concurrent_runs: nonsense"), 10);
    }
}
