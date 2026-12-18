use axum::{routing::get, Router};
use tokio::net::TcpListener;

async fn health() -> &'static str {
    "ok"
}

async fn root() -> &'static str {
    "Ledger scaffold is running"
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    tracing_subscriber::fmt::init();

    let app = Router::new()
        .route("/", get(root))
        .route("/health", get(health));

    let listener = TcpListener::bind("0.0.0.0:8080").await?;
    tracing::info!(address = %listener.local_addr()?, "Listening");
    axum::serve(listener, app).await
}
