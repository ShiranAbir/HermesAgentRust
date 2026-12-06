//! Built-in direct providers. To add one, create a module exporting `PROFILE` and list it in
//! [`ALL`].

use crate::registry::ProviderProfile;

mod anthropic;
mod openai;
mod openrouter;

pub static ALL: [&ProviderProfile; 3] =
    [&openai::PROFILE, &anthropic::PROFILE, &openrouter::PROFILE];
