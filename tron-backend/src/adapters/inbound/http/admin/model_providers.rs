mod automatic_routers;
mod configured;
mod context_blocks;
mod context_layout;
mod handler;
mod presets;
mod routes;

pub use routes::{profile_routes, public_routes, routes};

/// Translate stable framework/plugin localization keys that arrive through
/// provider metadata. Contributor-supplied literal text stays unchanged.
pub(super) fn translate_metadata_text(locale: &str, text: String) -> String {
    if text.starts_with("framework.") || text.starts_with("plugin.") {
        tron_i18n::translate(locale, &text).into_owned()
    } else {
        text
    }
}
