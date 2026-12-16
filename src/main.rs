use std::{env, net::SocketAddr};
use tokio::net::TcpListener;
use tracing::{error, info};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() {
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("youcash=info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();
    let root = env::current_dir().unwrap_or_else(|err| {
        error!(%err, "cannot determine app directory");
        std::process::exit(1)
    });
    let state = youcash::AppState::open(&root).unwrap_or_else(|err| {
        error!(%err, "cannot initialize workspace and database");
        std::process::exit(1)
    });
    let port = match env::var("YOUCASH_PORT") {
        Ok(value) => match value.parse::<u16>() {
            Ok(port) => port,
            Err(err) => {
                error!(value,%err,"YOUCASH_PORT must be a valid port number");
                std::process::exit(2);
            }
        },
        Err(env::VarError::NotPresent) => 3000,
        Err(err) => {
            error!(%err,"could not read YOUCASH_PORT");
            std::process::exit(2);
        }
    };
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let listener = TcpListener::bind(address).await.unwrap_or_else(|err| {
        error!(%address, %err, "failed to bind local server");
        std::process::exit(1)
    });
    info!(%address, "YouCash Studio listening");
    if let Err(err) = axum::serve(listener, youcash::app(state)).await {
        error!(%err, "server stopped with an error");
        std::process::exit(1);
    }
}
