use std::io;

use saphyr::Scalar;

use crate::yaml::{document_for, field, scalar};

/// Read `platform_toolsets.<platform>` as an explicit list of toolset names.
///
/// `None` means the platform default applies: the key is absent or is not a list.
pub fn platform_toolsets(document: &str, platform: &str) -> io::Result<Option<Vec<String>>> {
    let Some(root) = document_for(document)? else {
        return Ok(None);
    };
    let Some(list) = field(&root, "platform_toolsets")
        .and_then(|section| field(section, platform))
        .and_then(|node| node.as_sequence())
    else {
        return Ok(None);
    };
    Ok(Some(
        list.iter()
            .filter_map(|item| match scalar(item) {
                Some(Scalar::String(name)) => Some(name.trim().to_owned()),
                Some(Scalar::Integer(number)) => Some(number.to_string()),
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
