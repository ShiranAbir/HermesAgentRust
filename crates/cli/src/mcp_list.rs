use std::io;
use std::path::Path;

use anyhow::{Context, Result};
use saphyr::{Scalar, Yaml, YamlLoader};
use saphyr_parser::Parser;
use serde::Serialize;

#[derive(Debug, Serialize, PartialEq, Eq)]
struct ServerSummary {
    name: String,
    transport: &'static str,
    tools: String,
    enabled: bool,
}

/// List configured MCP servers without starting them or printing configuration values.
pub fn list(profile_root: &Path, json: bool) -> Result<()> {
    let config = crate::profiles::read_config(profile_root)?;
    let servers = configured_servers(&config).context("read MCP server configuration")?;
    if json {
        println!("{}", serde_json::to_string(&servers)?);
    } else if servers.is_empty() {
        println!("No MCP servers configured.");
    } else {
        println!("MCP Servers:");
        for server in servers {
            println!(
                "  {}  {}  {}  {}",
                server.name.escape_debug(),
                server.transport,
                server.tools,
                if server.enabled {
                    "enabled"
                } else {
                    "disabled"
                }
            );
        }
    }
    Ok(())
}

fn configured_servers(config: &str) -> io::Result<Vec<ServerSummary>> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "invalid profile YAML");
    let mut loader = YamlLoader::<Yaml<'_>>::default();
    loader.early_parse(false);
    loader.alias_limit(1024);
    Parser::new_from_str(config)
        .load(&mut loader, true)
        .map_err(|_| invalid())?;
    if loader.error().is_some() {
        return Err(invalid());
    }
    let mut documents = loader.into_documents().into_iter();
    let Some(document) = documents.next() else {
        return Ok(Vec::new());
    };
    if documents.next().is_some() {
        return Err(invalid());
    }
    let Some(mcp) = field(&document, "mcp_servers") else {
        return Ok(Vec::new());
    };
    let Some(entries) = mcp.as_mapping() else {
        return Ok(Vec::new());
    };
    let mut servers = Vec::new();
    for (key, value) in entries {
        let Some(name) = scalar_text(key).map(str::to_owned) else {
            continue;
        };
        let Some(fields) = value.as_mapping() else {
            continue;
        };
        let lookup = |name: &str| {
            fields
                .iter()
                .find_map(|(key, value)| (scalar_text(key) == Some(name)).then_some(value))
        };
        let transport = if lookup("url").is_some() {
            "http"
        } else if lookup("command").is_some() {
            "stdio"
        } else {
            "unknown"
        };
        let enabled = boolish(lookup("enabled"), true) && !boolish(lookup("disabled"), false);
        let (include, exclude) = lookup("tools")
            .and_then(Yaml::as_mapping)
            .map(|tools| {
                let get = |name: &str| {
                    tools
                        .iter()
                        .find_map(|(key, value)| (scalar_text(key) == Some(name)).then_some(value))
                };
                (
                    get("include").and_then(Yaml::as_vec),
                    get("exclude").and_then(Yaml::as_vec),
                )
            })
            .unwrap_or((None, None));
        let tool_summary = if let Some(include) = include {
            format!("{} selected", include.len())
        } else if let Some(exclude) = exclude.filter(|items| !items.is_empty()) {
            format!("-{} excluded", exclude.len())
        } else {
            "all".to_owned()
        };
        servers.push(ServerSummary {
            name,
            transport,
            tools: tool_summary,
            enabled,
        });
    }
    servers.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(servers)
}

fn field<'doc, 'input>(node: &'doc Yaml<'input>, name: &str) -> Option<&'doc Yaml<'input>> {
    node.as_mapping()?
        .iter()
        .find_map(|(key, value)| (scalar_text(key) == Some(name)).then_some(value))
}

fn scalar_text<'a, 'input>(value: &'a Yaml<'input>) -> Option<&'a str> {
    match value {
        Yaml::Representation(text, _, _) => Some(text.as_ref()),
        Yaml::Value(Scalar::String(text)) => Some(text.as_ref()),
        _ => None,
    }
}

fn boolish(value: Option<&Yaml<'_>>, default: bool) -> bool {
    let Some(value) = value else {
        return default;
    };
    let parsed = match value {
        Yaml::Value(value) => value.clone(),
        Yaml::Representation(text, style, tag) => {
            Scalar::parse_from_cow_and_metadata(text.as_ref().into(), *style, tag.as_ref())
                .unwrap_or(Scalar::Null)
        }
        _ => return default,
    };
    match parsed {
        Scalar::Boolean(value) => value,
        Scalar::Integer(value) => value != 0,
        Scalar::FloatingPoint(value) => value.0 != 0.0,
        Scalar::String(value) => match value.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" | "on" => true,
            "false" | "0" | "no" | "off" => false,
            _ => default,
        },
        Scalar::Null => default,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emits_only_safe_summary_fields_and_preserves_python_filter_and_enabled_semantics() {
        let config = r#"
mcp_servers:
  alpha:
    url: https://secret.example/path?token=SECRET
    headers: {Authorization: bearer-secret}
    env: {TOKEN: env-secret}
    tools: {include: []}
  beta:
    command: private-secret-command
    args: [private-secret-arg]
    disabled: yes
    tools: {exclude: [one, two]}
  gamma: {command: x, enabled: false, disabled: false}
"#;
        let servers = configured_servers(config).unwrap();
        assert_eq!(
            servers,
            vec![
                ServerSummary {
                    name: "alpha".into(),
                    transport: "http",
                    tools: "0 selected".into(),
                    enabled: true
                },
                ServerSummary {
                    name: "beta".into(),
                    transport: "stdio",
                    tools: "-2 excluded".into(),
                    enabled: false
                },
                ServerSummary {
                    name: "gamma".into(),
                    transport: "stdio",
                    tools: "all".into(),
                    enabled: false
                },
            ]
        );
        let json = serde_json::to_string(&servers).unwrap();
        for secret in [
            "secret.example",
            "SECRET",
            "bearer-secret",
            "env-secret",
            "private-secret",
        ] {
            assert!(!json.contains(secret));
        }
    }

    #[test]
    fn malformed_or_non_mapping_server_entries_fail_closed_or_are_ignored() {
        assert!(configured_servers("mcp_servers: [broken\n").is_err());
        assert!(
            configured_servers("mcp_servers: {x: command}\n")
                .unwrap()
                .is_empty()
        );
        assert!(configured_servers("mcp_servers: {}\n").unwrap().is_empty());
    }
}
