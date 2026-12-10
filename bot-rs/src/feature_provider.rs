use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::media::str_at;

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct SpotifyTrack {
    pub title: String,
    pub artist: String,
    pub duration_ms: u64,
}

/// Converts a Spotify share link or URI into an embed URL.
pub fn spotify_embed_url(url: &str) -> Option<String> {
    let url = reqwest::Url::parse(url).ok()?;
    let mut parts = match url.scheme() {
        "spotify" if url.cannot_be_a_base() => url.path().split(':'),
        "http" | "https" if url.host_str() == Some("open.spotify.com") => {
            url.path().strip_prefix('/')?.split('/')
        }
        _ => return None,
    };
    let first = parts.next()?;
    let kind = if url.scheme() != "spotify" && (first.starts_with("intl-") || first == "embed") {
        parts.next()?
    } else {
        first
    };
    let id = parts
        .next()
        .filter(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric()))?;
    if !["track", "album", "playlist"].contains(&kind) || parts.next().is_some() {
        return None;
    }
    Some(format!("https://open.spotify.com/embed/{kind}/{id}"))
}

/// Spotify audio is DRM-only, so we read title/artist from the public embed page and search YouTube.
pub async fn fetch_spotify(url: &str) -> Result<(String, Vec<SpotifyTrack>)> {
    let embed = spotify_embed_url(url).ok_or_else(|| anyhow!("link Spotify tidak dikenali"))?;
    let html = reqwest::Client::new()
        .get(embed)
        .timeout(std::time::Duration::from_secs(8))
        .header("User-Agent", "Mozilla/5.0")
        .send()
        .await
        .context("send Spotify embed request")?
        .error_for_status()
        .context("Spotify embed error")?
        .text()
        .await
        .context("read Spotify embed")?;
    parse_spotify_embed(&html).ok_or_else(|| anyhow!("Spotify tidak mengembalikan lagu"))
}

pub fn parse_spotify_embed(html: &str) -> Option<(String, Vec<SpotifyTrack>)> {
    let json = html
        .split(r#"<script id="__NEXT_DATA__" type="application/json">"#)
        .nth(1)?
        .split("</script>")
        .next()?;
    let data: Value = serde_json::from_str(json).ok()?;
    let entity = data.pointer("/props/pageProps/state/data/entity")?;
    let name = str_at(entity, "/name").unwrap_or("Spotify").to_string();
    let duration = |v: &Value| v.get("duration").and_then(Value::as_u64).unwrap_or(0);
    let tracks: Vec<SpotifyTrack> = match entity.get("trackList").and_then(Value::as_array) {
        Some(list) if !list.is_empty() => list
            .iter()
            .filter_map(|t| {
                Some(SpotifyTrack {
                    title: str_at(t, "/title")?.to_string(),
                    artist: str_at(t, "/subtitle")
                        .unwrap_or_default()
                        .replace('\u{a0}', " "),
                    duration_ms: duration(t),
                })
            })
            .collect(),
        _ => vec![SpotifyTrack {
            title: str_at(entity, "/title")
                .or_else(|| str_at(entity, "/name"))?
                .to_string(),
            artist: entity
                .get("artists")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|x| str_at(x, "/name"))
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default(),
            duration_ms: duration(entity),
        }],
    };
    (!tracks.is_empty()).then_some((name, tracks))
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Lyrics {
    pub track_name: String,
    pub artist_name: String,
    pub plain_lyrics: Option<String>,
}

pub(crate) async fn fetch_lyrics(title: &str, artist: Option<&str>) -> Result<Option<Lyrics>> {
    let mut request = reqwest::Client::new()
        .get("https://lrclib.net/api/search")
        .header("User-Agent", concat!("SayuBot/", env!("CARGO_PKG_VERSION")))
        .timeout(std::time::Duration::from_secs(8))
        .query(&[("track_name", title)]);
    if let Some(artist) = artist.filter(|name| !name.is_empty()) {
        request = request.query(&[("artist_name", artist)]);
    }
    let matches = request
        .send()
        .await?
        .error_for_status()?
        .json::<Vec<Lyrics>>()
        .await?;
    Ok(matches.into_iter().find(|song| {
        song.plain_lyrics
            .as_deref()
            .is_some_and(|lyrics| !lyrics.trim().is_empty())
    }))
}

pub(crate) async fn mimo_chat(api_key: &str, model: &str, messages: Vec<Value>) -> Result<String> {
    let payload = json!({
        "model": model,
        "messages": messages,
        "max_completion_tokens": 500,
        "thinking": {"type": "disabled"}
    });

    let response = reqwest::Client::new()
        .post("https://token-plan-sgp.xiaomimimo.com/v1/chat/completions")
        .bearer_auth(api_key)
        .timeout(std::time::Duration::from_secs(35))
        .json(&payload)
        .send()
        .await
        .context("send MiMo request")?;

    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        anyhow::bail!("MiMo error {}: {}", status, body);
    }

    let data: Value = response.json().await.context("decode MiMo response")?;
    data.get("choices")
        .and_then(|v| v.as_array())
        .and_then(|v| v.first())
        .and_then(|v| v.get("message"))
        .and_then(|v| v.get("content"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(ToOwned::to_owned)
        .ok_or_else(|| anyhow!("MiMo returned an empty response"))
}
