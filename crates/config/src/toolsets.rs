use std::io;

use crate::schema::{Config, Value};

/// Read `platform_toolsets.<platform>` as an explicit list of toolset names.
///
/// `None` means the platform default applies: the key is absent or is not a list.
/// A view over [`Config::platform_toolsets`].
pub fn platform_toolsets(document: &str, platform: &str) -> io::Result<Option<Vec<String>>> {
    let config = Config::parse(document)?;
    let Some(Value::Seq(list)) = config.platform_toolsets.get(platform) else {
        return Ok(None);
    };
    Ok(Some(
        list.iter()
            .filter_map(|item| match item {
                Value::Str(name) => Some(name.trim().to_owned()),
                Value::Int(number) => Some(number.to_string()),
                _ => None,
            })
            .collect(),
    ))
}

#[cfg(test)]
mod tests {
    use super::platform_toolsets;

    #[test]
    fn explicit_lists_are_read_and_other_shapes_use_the_default() {
        let list = "platform_toolsets:\n  api_server: [todo, file]\n";
        assert_eq!(
            platform_toolsets(list, "api_server").unwrap(),
            Some(vec!["todo".to_owned(), "file".to_owned()])
        );
        assert_eq!(
            platform_toolsets("platform_toolsets:\n  api_server: []\n", "api_server").unwrap(),
            Some(Vec::new())
        );
        assert_eq!(platform_toolsets(list, "cli").unwrap(), None);
        assert_eq!(platform_toolsets("model: x\n", "api_server").unwrap(), None);
        assert_eq!(
            platform_toolsets("platform_toolsets:\n  api_server: todo\n", "api_server").unwrap(),
            None
        );
    }
}
