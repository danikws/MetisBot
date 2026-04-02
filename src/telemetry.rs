use anyhow::Result;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt;

use crate::config::ObservabilityConfig;

pub fn init(config: &ObservabilityConfig) -> Result<()> {
    let env_filter = EnvFilter::try_new(&config.log_filter)?;
    let builder = fmt().with_env_filter(env_filter);

    if config.json_logs {
        builder.json().init();
    } else {
        builder.compact().init();
    }

    Ok(())
}
