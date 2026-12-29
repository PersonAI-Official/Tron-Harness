use crate::app::AppState;
use std::time::Duration;

const INITIAL_DELAY: Duration = Duration::from_secs(5);
const SWEEP_INTERVAL: Duration = Duration::from_secs(5 * 60);

/// Refresh the persisted health of enabled external MCP servers on startup
/// and periodically afterwards. The sweep is deliberately silent: explicit
/// triggers still own readiness guides and failure notices.
pub(super) fn start(state: AppState) {
    tokio::spawn(async move {
        tokio::time::sleep(INITIAL_DELAY).await;
        loop {
            let locale = crate::shared::locale::SupportedLocale::default()
                .as_str()
                .to_owned();
            state
                .mcp
                .auto_verify_enabled_servers(None, None, &locale)
                .await;
            tokio::time::sleep(SWEEP_INTERVAL).await;
        }
    });
}
