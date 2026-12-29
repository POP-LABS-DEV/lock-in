use lockin_relay::author_api::AuthorApp;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();
    let app = AuthorApp::from_env()?;
    let allow = app.allow_summary();
    let file = allow.file.unwrap_or_default();
    if allow.allowed == 0 {
        tracing::warn!(file = %file, "author allow list is empty");
    } else {
        tracing::info!(allowed = allow.allowed, file = %file, "author allow list");
    }
    let addr = std::env::var("LOCKIN_AUTHOR_ADDR")
        .unwrap_or_else(|_| "127.0.0.1:8791".to_owned())
        .parse()?;
    tracing::info!(%addr, "author listening");
    app.listen(addr).await?;
    Ok(())
}
