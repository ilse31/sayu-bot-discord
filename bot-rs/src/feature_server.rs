use std::net::SocketAddr;

use anyhow::{anyhow, Result};
use axum::extract::{DefaultBodyLimit, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::Value;

use crate::feature_provider::{self, Lyrics, SpotifyTrack};

type ApiResult<T> = Result<Json<T>, (StatusCode, &'static str)>;

#[derive(Deserialize)]
struct LyricsQuery {
    title: String,
    artist: Option<String>,
}

#[derive(Deserialize)]
struct SpotifyQuery {
    url: String,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ChatBody {
    Full {
        #[serde(default)]
        model: Option<String>,
        messages: Vec<Value>,
    },
    Legacy(Vec<Value>),
}

impl ChatBody {
    fn split(self) -> (Option<String>, Vec<Value>) {
        match self {
            ChatBody::Full { model, messages } => (model, messages),
            ChatBody::Legacy(messages) => (None, messages),
        }
    }
}

fn respond<T>(result: Result<T>) -> ApiResult<T> {
    result.map(Json).map_err(|error| {
        tracing::warn!(%error, "feature provider request failed");
        (
            StatusCode::BAD_GATEWAY,
            "Layanan fitur sedang tidak tersedia",
        )
    })
}

fn routes(mimo_key: Option<String>) -> Router {
    Router::new()
        .route("/healthz", get(|| async { StatusCode::NO_CONTENT }))
        .route(
            "/lyrics",
            post(|Json(query): Json<LyricsQuery>| async move {
                respond::<Option<Lyrics>>(
                    feature_provider::fetch_lyrics(&query.title, query.artist.as_deref()).await,
                )
            }),
        )
        .route(
            "/spotify",
            post(|Json(query): Json<SpotifyQuery>| async move {
                respond::<(String, Vec<SpotifyTrack>)>(
                    feature_provider::fetch_spotify(&query.url).await,
                )
            }),
        )
        .route(
            "/chat",
            post(
                |State(key): State<Option<String>>, Json(body): Json<ChatBody>| async move {
                    let (model, messages) = body.split();
                    let model = model.unwrap_or_else(|| "mimo-v2.6-flash".to_string());
                    let result = match key.as_deref() {
                        Some(key) => feature_provider::mimo_chat(key, &model, messages).await,
                        None => Err(anyhow!("MIMO_API_KEY belum disetting")),
                    };
                    respond(result)
                },
            )
            .layer(DefaultBodyLimit::max(32 * 1024 * 1024)),
        )
        .with_state(mimo_key)
}

pub async fn serve(addr: SocketAddr) -> Result<()> {
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!(%addr, "feature worker ready");
    axum::serve(listener, routes(std::env::var("MIMO_API_KEY").ok()))
        .with_graceful_shutdown(async {
            #[cfg(unix)]
            if let Ok(mut term) =
                tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            {
                tokio::select! {
                    _ = term.recv() => {},
                    _ = tokio::signal::ctrl_c() => {},
                }
                return;
            }
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn feature_worker_boots_without_discord_and_rejects_invalid_spotify_links() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, routes(None)).await });
        let client = reqwest::Client::new();
        let health = client
            .get(format!("http://{addr}/healthz"))
            .send()
            .await
            .unwrap();
        assert_eq!(health.status(), StatusCode::NO_CONTENT);
        let response = client
            .post(format!("http://{addr}/spotify"))
            .json(&serde_json::json!({"url": "https://example.com/track/one"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
        server.abort();
    }
}
