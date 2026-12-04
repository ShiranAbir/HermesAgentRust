use std::io;

use saphyr::{Scalar, ScalarStyle, Yaml, YamlLoader};
use saphyr_parser::Parser;

pub(crate) fn document_for(document: &str) -> io::Result<Option<Yaml<'_>>> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "invalid profile YAML");
    let mut loader = YamlLoader::<Yaml<'_>>::default();
    // Python's YAML 1.1 loader distinguishes plain yes/off from quoted strings.
    loader.early_parse(false);
    Parser::new_from_str(document)
        .load(&mut loader, true)
        .map_err(|_| invalid())?;
    if loader.error().is_some() {
        return Err(invalid());
    }
    let mut documents = loader.into_documents().into_iter();
    let root = documents.next();
    if documents.next().is_some() {
        return Err(invalid());
    }
    Ok(root)
}

pub(crate) fn field<'doc, 'input>(
    node: &'doc Yaml<'input>,
    name: &str,
) -> Option<&'doc Yaml<'input>> {
    node.as_mapping()?.iter().find_map(|(key, value)| {
        matches!(scalar(key), Some(Scalar::String(key)) if key == name).then_some(value)
    })
}

pub(crate) fn scalar<'a>(node: &'a Yaml<'_>) -> Option<Scalar<'a>> {
    let Yaml::Representation(text, style, tag) = node else {
        return None;
    };
    if *style == ScalarStyle::Plain && tag.is_none() {
        match text.as_ref() {
            "yes" | "Yes" | "YES" | "on" | "On" | "ON" => return Some(Scalar::Boolean(true)),
            "no" | "No" | "NO" | "off" | "Off" | "OFF" => return Some(Scalar::Boolean(false)),
            _ => {}
        }
    }
    Scalar::parse_from_cow_and_metadata(text.as_ref().into(), *style, tag.as_ref())
}
