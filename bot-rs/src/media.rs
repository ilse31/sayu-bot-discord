use anyhow::{anyhow, Context, Result};
use serde_json::{json, Value};

pub const ANIME_IMAGE_CATEGORIES: [&str; 4] = ["waifu", "neko", "kitsune", "husbando"];

#[derive(Debug, Clone, PartialEq)]
pub struct AnimeImage {
    pub url: String,
    pub artist: Option<String>,
    pub source: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Show {
    pub title: String,
    pub url: String,
    pub score: Option<f64>,
    pub info: String,
    pub image: Option<String>,
}

pub(crate) fn str_at<'a>(value: &'a Value, pointer: &str) -> Option<&'a str> {
    value
        .pointer(pointer)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
}

pub async fn fetch_anime_image(category: &str) -> Result<AnimeImage> {
    if !ANIME_IMAGE_CATEGORIES.contains(&category) {
        return Err(anyhow!("kategori tidak dikenal: {category}"));
    }
    let data: Value = reqwest::Client::new()
        .get(format!("https://nekos.best/api/v2/{category}"))
        .send()
        .await
        .context("send nekos.best request")?
        .error_for_status()
        .context("nekos.best API error")?
        .json()
        .await
        .context("decode nekos.best response")?;
    parse_anime_image(&data).ok_or_else(|| anyhow!("nekos.best tidak mengembalikan gambar"))
}

pub fn parse_anime_image(data: &Value) -> Option<AnimeImage> {
    Some(AnimeImage {
        url: str_at(data, "/results/0/url")?.to_string(),
        artist: str_at(data, "/results/0/artist_name").map(ToOwned::to_owned),
        source: str_at(data, "/results/0/source_url").map(ToOwned::to_owned),
    })
}

const ONGOING_QUERY: &str = "query { Page(perPage: 10) { media(type: ANIME, status: RELEASING, sort: POPULARITY_DESC, isAdult: false) { title { romaji english } averageScore episodes nextAiringEpisode { episode timeUntilAiring } siteUrl coverImage { large } genres } } }";

pub async fn fetch_ongoing_anime() -> Result<Vec<Show>> {
    let data: Value = reqwest::Client::new()
        .post("https://graphql.anilist.co")
        .json(&json!({ "query": ONGOING_QUERY }))
        .send()
        .await
        .context("send AniList request")?
        .error_for_status()
        .context("AniList API error")?
        .json()
        .await
        .context("decode AniList response")?;
    Ok(parse_ongoing(&data))
}

pub fn parse_ongoing(data: &Value) -> Vec<Show> {
    let rows = data
        .pointer("/data/Page/media")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    rows.iter()
        .map(|m| {
            let genres: Vec<&str> = m
                .get("genres")
                .and_then(Value::as_array)
                .map(|g| g.iter().filter_map(Value::as_str).take(3).collect())
                .unwrap_or_default();
            let next = match (
                m.pointer("/nextAiringEpisode/episode")
                    .and_then(Value::as_i64),
                m.pointer("/nextAiringEpisode/timeUntilAiring")
                    .and_then(Value::as_i64),
            ) {
                (Some(ep), Some(secs)) => format!(
                    "Ep {} tayang {}h {}j lagi",
                    ep,
                    secs / 86_400,
                    (secs % 86_400) / 3600
                ),
                _ => "Jadwal belum ada".to_string(),
            };
            Show {
                title: str_at(m, "/title/english")
                    .or_else(|| str_at(m, "/title/romaji"))
                    .unwrap_or("Unknown")
                    .to_string(),
                url: str_at(m, "/siteUrl").unwrap_or_default().to_string(),
                score: m
                    .get("averageScore")
                    .and_then(Value::as_f64)
                    .map(|s| s / 10.0),
                info: format!("{} • {}", genres.join(", "), next),
                image: str_at(m, "/coverImage/large").map(ToOwned::to_owned),
            }
        })
        .collect()
}

pub async fn fetch_dracin(tmdb_key: &str) -> Result<Vec<Show>> {
    let mut request = reqwest::Client::new()
        .get("https://api.themoviedb.org/3/discover/tv")
        .query(&[
            ("with_origin_country", "CN"),
            ("with_original_language", "zh"),
            ("with_genres", "18"),
            ("sort_by", "popularity.desc"),
            ("vote_count.gte", "20"),
            ("language", "id-ID"),
        ]);
    // TMDB v4 read tokens are JWTs; v3 keys go in the query string.
    request = if tmdb_key.starts_with("eyJ") {
        request.bearer_auth(tmdb_key)
    } else {
        request.query(&[("api_key", tmdb_key)])
    };
    let data: Value = request
        .send()
        .await
        .context("send TMDB request")?
        .error_for_status()
        .context("TMDB API error")?
        .json()
        .await
        .context("decode TMDB response")?;
    Ok(parse_dracin(&data))
}

pub fn parse_dracin(data: &Value) -> Vec<Show> {
    let rows = data
        .get("results")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    rows.iter()
        .take(10)
        .filter_map(|tv| {
            let id = tv.get("id").and_then(Value::as_i64)?;
            let title = str_at(tv, "/name").or_else(|| str_at(tv, "/original_name"))?;
            let original = str_at(tv, "/original_name").unwrap_or_default();
            let year = str_at(tv, "/first_air_date")
                .map(|d| d.chars().take(4).collect::<String>())
                .unwrap_or_else(|| "-".into());
            Some(Show {
                title: if original.is_empty() || original == title {
                    title.to_string()
                } else {
                    format!("{title} ({original})")
                },
                url: format!("https://www.themoviedb.org/tv/{id}"),
                score: tv.get("vote_average").and_then(Value::as_f64),
                info: format!("Tayang {year}"),
                image: str_at(tv, "/poster_path")
                    .map(|p| format!("https://image.tmdb.org/t/p/w500{p}")),
            })
        })
        .collect()
}

pub fn format_shows(shows: &[Show]) -> String {
    shows
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let score = s
                .score
                .map(|v| format!("⭐ {v:.1}"))
                .unwrap_or_else(|| "⭐ -".into());
            format!(
                "**{}. [{}]({})**\n{} • {}",
                i + 1,
                s.title,
                s.url,
                score,
                s.info
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

pub use crate::feature_provider::{parse_spotify_embed, spotify_embed_url, SpotifyTrack};

pub async fn fetch_spotify(url: &str) -> Result<(String, Vec<SpotifyTrack>)> {
    if spotify_embed_url(url).is_none() {
        return Err(anyhow!("link Spotify tidak dikenali"));
    }
    match crate::feature_client::call("spotify", &serde_json::json!({"url": url})).await? {
        Some(result) => Ok(result),
        None => crate::feature_provider::fetch_spotify(url).await,
    }
}

pub(crate) async fn fetch_lyrics(
    title: &str,
    artist: Option<&str>,
) -> Result<Option<crate::feature_provider::Lyrics>> {
    match crate::feature_client::call(
        "lyrics",
        &serde_json::json!({"title": title, "artist": artist}),
    )
    .await?
    {
        Some(result) => Ok(result),
        None => crate::feature_provider::fetch_lyrics(title, artist).await,
    }
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    #[ignore = "requires the public LRCLIB API"]
    async fn lrclib_finds_lyrics_by_title_and_artist() {
        let song = super::fetch_lyrics("Negoro Angin", Some("Denny Caknan"))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(song.track_name, "Negoro Angin");
        assert!(song.artist_name.contains("Denny Caknan"));
        assert!(!song.plain_lyrics.unwrap().trim().is_empty());
    }
}
