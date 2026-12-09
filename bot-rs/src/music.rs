use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use reqwest::header::{HeaderMap, HeaderValue, AUTHORIZATION};
use reqwest::{Client, Url};
use serde::Deserialize;
use songbird::input::{
    AudioStream, AudioStreamError, ChildContainer, Compose, HttpRequest, Input, YoutubeDl,
};
use symphonia::core::io::{MediaSource, ReadOnlySource};
use tokio::{sync::Semaphore, task::JoinSet};

const MAX_TRACKS: usize = 25;

#[derive(Clone)]
pub struct Lavalink {
    url: Url,
    client: Client,
    headers: HeaderMap,
}

#[derive(Debug)]
pub(crate) struct MusicTrackMeta {
    pub title: String,
    pub url: Option<String>,
    pub requester: String,
    pub duration: Option<Duration>,
    pub thumbnail: Option<String>,
}

type MusicTrack = (Input, MusicTrackMeta);

#[derive(Deserialize)]
#[serde(tag = "loadType", content = "data", rename_all = "lowercase")]
enum LoadResult {
    Track(NodeTrack),
    Playlist { tracks: Vec<NodeTrack> },
    Search(Vec<NodeTrack>),
    Empty {},
    Error {},
}

#[derive(Deserialize)]
struct NodeTrack {
    info: TrackInfo,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TrackInfo {
    identifier: String,
    title: String,
    author: String,
    source_name: String,
    uri: Option<String>,
    length: u64,
    is_stream: bool,
    artwork_url: Option<String>,
}

impl Lavalink {
    pub fn from_env() -> Result<Option<Self>> {
        let Ok(url) = std::env::var("LAVALINK_URL") else {
            return Ok(None);
        };
        if url.trim().is_empty() {
            return Ok(None);
        }
        let url = Url::parse(url.trim()).context("invalid LAVALINK_URL")?;
        if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
            bail!("LAVALINK_URL must be an HTTP(S) URL");
        }
        let password = std::env::var("LAVALINK_SERVER_PASSWORD").unwrap_or_default();
        if password.trim().is_empty() {
            bail!("LAVALINK_SERVER_PASSWORD is required when LAVALINK_URL is set");
        }
        let mut authorization =
            HeaderValue::from_str(&password).context("invalid Lavalink password header")?;
        authorization.set_sensitive(true);
        let mut headers = HeaderMap::new();
        headers.insert(AUTHORIZATION, authorization);
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(4))
            .read_timeout(Duration::from_secs(12))
            .build()?;
        Ok(Some(Self {
            url,
            client,
            headers,
        }))
    }

    async fn load(&self, identifier: &str) -> Result<Vec<TrackInfo>> {
        let result = self
            .client
            .get(self.url.join("/v4/loadtracks")?)
            .headers(self.headers.clone())
            .query(&[("identifier", identifier)])
            .timeout(Duration::from_secs(5))
            .send()
            .await?
            .error_for_status()?
            .json::<LoadResult>()
            .await?;
        let tracks = match result {
            LoadResult::Track(track) => vec![track],
            LoadResult::Playlist { tracks } => tracks,
            LoadResult::Search(tracks) => tracks.into_iter().take(1).collect(),
            LoadResult::Empty {} => Vec::new(),
            LoadResult::Error {} => bail!("Lavalink gagal mencari lagu"),
        };
        Ok(tracks
            .into_iter()
            .take(MAX_TRACKS)
            .map(|track| track.info)
            .collect())
    }

    fn youtube_request(&self, video_id: &str, itag: Option<u32>) -> Option<HttpRequest> {
        if video_id.len() != 11
            || !video_id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        {
            return None;
        }
        let mut url = self.url.join(&format!("/youtube/stream/{video_id}")).ok()?;
        if let Some(itag) = itag {
            url.query_pairs_mut().append_pair("itag", &itag.to_string());
        }
        Some(HttpRequest::new_with_headers(
            self.client.clone(),
            url.into(),
            self.headers.clone(),
        ))
    }

    // The stream endpoint falls back to muxed itag 18 when audio formats are
    // SABR-blocked, which songbird cannot decode, so only audio itags are tried.
    async fn stream_audio(
        &self,
        video_id: &str,
    ) -> Result<Option<AudioStream<Box<dyn MediaSource>>>, AudioStreamError> {
        for itag in [251, 140] {
            let Some(mut request) = self.youtube_request(video_id, Some(itag)) else {
                return Ok(None);
            };
            match request.create_async().await {
                Ok(stream) => return Ok(Some(stream)),
                Err(error @ AudioStreamError::RetryIn(_)) => return Err(error),
                Err(error) => {
                    tracing::warn!(%error, video_id, itag, "Lavalink stream failed")
                }
            }
        }
        Ok(None)
    }

    fn youtube_input(&self, track: &TrackInfo, query: Option<&str>) -> Option<Input> {
        if track.source_name != "youtube" {
            return None;
        }
        Some(Input::Lazy(Box::new(LavalinkInput {
            node: self.clone(),
            video_id: track.identifier.clone(),
            query: query.map(str::to_owned),
        })))
    }

    async fn search(&self, title: &str) -> Result<MusicTrack> {
        for track in self.load(&format!("ytmsearch:{title}")).await? {
            if let Some(input) = self.youtube_input(&track, Some(title)) {
                return Ok((input, track.metadata()));
            }
        }
        bail!("Lagu tidak ditemukan di YouTube Music")
    }
}

struct LavalinkInput {
    node: Lavalink,
    video_id: String,
    query: Option<String>,
}

#[serenity::async_trait]
impl Compose for LavalinkInput {
    fn create(
        &mut self,
    ) -> std::result::Result<AudioStream<Box<dyn MediaSource>>, AudioStreamError> {
        Err(AudioStreamError::Unsupported)
    }

    async fn create_async(
        &mut self,
    ) -> std::result::Result<AudioStream<Box<dyn MediaSource>>, AudioStreamError> {
        match self.node.stream_audio(&self.video_id).await {
            Ok(Some(stream)) => return Ok(stream),
            Ok(None) => {}
            Err(error) => return Err(error),
        }

        let client = Client::new();
        let mut fallback = if let Some(query) = &self.query {
            if let Ok(tracks) = self.node.load(&format!("ytsearch:{query}")).await {
                if let Some(track) = tracks.iter().find(|track| {
                    track.identifier != self.video_id && track.source_name == "youtube"
                }) {
                    if let Ok(Some(stream)) = self.node.stream_audio(&track.identifier).await {
                        return Ok(stream);
                    }
                }
            }
            YoutubeDl::new_search(client, query.clone())
        } else {
            YoutubeDl::new(
                client,
                format!("https://www.youtube.com/watch?v={}", self.video_id),
            )
        };
        fallback.create_async().await
    }

    fn should_create_async(&self) -> bool {
        true
    }
}

struct SoundCloudInput(YoutubeDl<'static>);

#[serenity::async_trait]
impl Compose for SoundCloudInput {
    fn create(
        &mut self,
    ) -> std::result::Result<AudioStream<Box<dyn MediaSource>>, AudioStreamError> {
        Err(AudioStreamError::Unsupported)
    }

    async fn create_async(
        &mut self,
    ) -> std::result::Result<AudioStream<Box<dyn MediaSource>>, AudioStreamError> {
        let result = self.0.query(1).await?.swap_remove(0);
        if !matches!(result.protocol.as_deref(), Some("m3u8" | "m3u8_native")) {
            return self.0.get_stream(&result).await;
        }

        // SoundCloud HLS segments can be MPEG-TS, which Songbird's probe cannot read.
        let child = Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-loglevel",
                "error",
                "-rw_timeout",
                "12000000",
                "-protocol_whitelist",
                "https,tls,tcp,crypto",
                "-i",
                &result.url,
                "-map",
                "0:a:0",
                "-c:a",
                "pcm_s16le",
                "-f",
                "wav",
                "pipe:1",
            ])
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|error| AudioStreamError::Fail(Box::new(error)))?;
        Ok(AudioStream {
            input: Box::new(ReadOnlySource::new(ChildContainer::from(child))),
        })
    }

    fn should_create_async(&self) -> bool {
        true
    }
}

impl TrackInfo {
    fn metadata(self) -> MusicTrackMeta {
        MusicTrackMeta {
            title: self.title,
            url: self.uri,
            requester: String::new(),
            duration: (!self.is_stream && self.length > 0)
                .then(|| Duration::from_millis(self.length)),
            thumbnail: self.artwork_url,
        }
    }
}

async fn resolve_catalog(
    node: Option<&Lavalink>,
    tracks: Vec<(String, MusicTrackMeta)>,
) -> Vec<MusicTrack> {
    let client = Client::new();
    let permits = Arc::new(Semaphore::new(4));
    let mut pending = JoinSet::new();
    for (index, (query, metadata)) in tracks.into_iter().take(MAX_TRACKS).enumerate() {
        let client = client.clone();
        let node = node.cloned();
        let permits = permits.clone();
        pending.spawn(async move {
            let _permit = permits
                .acquire()
                .await
                .expect("catalog semaphore is never closed");
            let input = match node {
                Some(node) => match node.search(&query).await {
                    Ok(track) => Some(track.0),
                    Err(error) => {
                        tracing::warn!(%error, query, "Lavalink catalog search failed");
                        None
                    }
                },
                None => None,
            }
            .unwrap_or_else(|| YoutubeDl::new_search(client, query).into());
            (index, (input, metadata))
        });
    }
    let mut resolved = pending.join_all().await;
    resolved.sort_by_key(|(index, _)| *index);
    resolved.into_iter().map(|(_, track)| track).collect()
}

pub(crate) async fn resolve(
    node: Option<&Lavalink>,
    query: &str,
) -> Result<(Option<String>, Vec<MusicTrack>)> {
    let query = query.trim();
    if query.is_empty() {
        bail!("Masukkan judul lagu atau link");
    }
    let url = Url::parse(query)
        .ok()
        .filter(|url| matches!(url.scheme(), "http" | "https"));
    let host = url.as_ref().and_then(Url::host_str);
    if host == Some("open.spotify.com") || query.starts_with("spotify:") {
        let (name, tracks) = crate::media::fetch_spotify(query).await?;
        let catalog = tracks
            .into_iter()
            .map(|track| {
                let title = if track.artist.is_empty() {
                    track.title
                } else {
                    format!("{} - {}", track.artist, track.title)
                };
                let metadata = MusicTrackMeta {
                    title: title.clone(),
                    url: None,
                    requester: String::new(),
                    duration: (track.duration_ms > 0)
                        .then(|| Duration::from_millis(track.duration_ms)),
                    thumbnail: None,
                };
                (title, metadata)
            })
            .collect();
        return Ok((Some(name), resolve_catalog(node, catalog).await));
    }
    if host == Some("music.apple.com") {
        let node = node.ok_or_else(|| anyhow!("Apple Music memerlukan Lavalink"))?;
        let catalog = node
            .load(query)
            .await?
            .into_iter()
            .filter(|track| track.source_name == "applemusic")
            .map(|track| {
                (
                    format!("{} - {}", track.author, track.title),
                    track.metadata(),
                )
            })
            .collect();
        return Ok((
            Some("Apple Music".into()),
            resolve_catalog(Some(node), catalog).await,
        ));
    }
    if let Some(node) = node {
        if url.is_none() {
            match node.search(query).await {
                Ok(track) => return Ok((None, vec![track])),
                Err(error) => {
                    tracing::warn!(%error, query, "Lavalink search failed, falling back to yt-dlp")
                }
            }
        } else if matches!(
            host,
            Some(
                "youtube.com"
                    | "www.youtube.com"
                    | "m.youtube.com"
                    | "music.youtube.com"
                    | "youtu.be"
            )
        ) {
            if let Ok(tracks) = node.load(query).await {
                let tracks: Vec<_> = tracks
                    .into_iter()
                    .filter_map(|track| Some((node.youtube_input(&track, None)?, track.metadata())))
                    .collect();
                if !tracks.is_empty() {
                    return Ok((None, tracks));
                }
            }
        }
    }
    let client = Client::new();
    let mut source = if url.is_some() {
        YoutubeDl::new(client, query.to_string())
    } else {
        YoutubeDl::new_search(client, query.to_string())
    };
    let metadata = tokio::time::timeout(Duration::from_secs(15), source.aux_metadata())
        .await
        .context("Pencarian lagu terlalu lama")?
        .map_err(|error| {
            tracing::warn!(%error, "yt-dlp music lookup failed");
            anyhow!("Sumber audio tidak tersedia atau lagu tidak ditemukan")
        })?;
    let input = if matches!(
        host,
        Some("soundcloud.com" | "www.soundcloud.com" | "m.soundcloud.com" | "on.soundcloud.com")
    ) {
        Input::Lazy(Box::new(SoundCloudInput(source)))
    } else {
        source.into()
    };
    Ok((
        None,
        vec![(
            input,
            MusicTrackMeta {
                title: metadata
                    .title
                    .or(metadata.track)
                    .unwrap_or_else(|| query.to_string()),
                url: metadata.source_url,
                requester: String::new(),
                duration: metadata.duration,
                thumbnail: metadata.thumbnail,
            },
        )],
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use songbird::input::codecs::{get_codec_registry, get_probe};

    #[tokio::test]
    async fn bundled_bell_is_playable() {
        let bell = Input::from(include_bytes!("../assets/bell1.mp3").as_slice());
        let audio = bell
            .make_playable_async(get_codec_registry(), get_probe())
            .await
            .unwrap();
        assert!(audio.is_playable());
    }

    #[tokio::test]
    #[ignore = "requires a running Lavalink and access to Spotify and YouTube"]
    async fn spotify_uri_decodes_audio() {
        let node = Lavalink::from_env().unwrap().expect("set LAVALINK_URL");
        assert_public_music_decodes(&node, "spotify:track:4cOdK2wGLETKBW3PvgPWqT").await;
    }

    #[tokio::test]
    #[ignore = "requires a running Lavalink and access to the public music sources"]
    async fn public_music_sources_decode_audio() {
        let _ = tracing_subscriber::fmt::try_init();
        let node = Lavalink::from_env().unwrap().expect("set LAVALINK_URL");
        for query in [
            "raiso ngapusi 2",
            "Rick Astley Never Gonna Give You Up",
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT",
            "https://music.apple.com/us/album/no-pp/1499385858?i=1499385859",
            "https://soundcloud.com/illeniumofficial/illenium-good-things-fall-apart-with-jon-bellion",
        ] {
            assert_public_music_decodes(&node, query).await;
        }
    }

    async fn assert_public_music_decodes(node: &Lavalink, query: &str) {
        let (_, tracks) = resolve(Some(node), query).await.unwrap();
        let (input, metadata) = tracks.into_iter().next().expect(query);
        let mut audio = input
            .make_playable_async(get_codec_registry(), get_probe())
            .await
            .unwrap_or_else(|error| panic!("{query}: {error:?}"));
        tokio::task::spawn_blocking(move || {
            let parsed = audio.parsed_mut().unwrap();
            let packet = parsed.format.next_packet().unwrap();
            assert!(parsed.decoder.decode(&packet).unwrap().frames() > 0);
        })
        .await
        .unwrap();
        println!("Decoded: {}", metadata.title);
    }
}
