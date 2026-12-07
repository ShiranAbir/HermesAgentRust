use crate::registry::ProviderProfile;

pub static PROFILE: ProviderProfile = ProviderProfile {
    name: "ollama-cloud",
    aliases: &["ollama_cloud"],
    route_as: None,
    base_url: "https://ollama.com/v1",
    key_env: "OLLAMA_API_KEY",
    aux_base_url_env: None,
    route_base_url_env: None,
};
