use anyhow::Result;
use arb_bot2::app::ArbBotApp;
use arb_bot2::config::Cli;
use arb_bot2::telemetry;
use clap::Parser;

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let settings = cli.load_settings()?;
    telemetry::init(&settings.observability)?;
    let app = ArbBotApp::bootstrap(settings).await?;
    app.run().await
}
