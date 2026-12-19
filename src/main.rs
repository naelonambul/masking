use masking::{config::Config, server::router};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::INFO)
        .init();
    let config = Config::from_env()?;
    let addr = config.bind_addr;
    let app = router(config)?;
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!(address=%listener.local_addr()?,"Listening");
    axum::serve(listener, app).await?;
    Ok(())
}
