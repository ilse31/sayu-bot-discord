use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use reqwest::header::{HeaderMap, HeaderValue, AUTHORIZATION, RETRY_AFTER};
use reqwest::{Client, Url};
use serde::Deserialize;
use songbird::input::{AudioStream, AudioStreamError, ChildContainer, Compose, Input, YoutubeDl};
use symphonia::core::io::{MediaSource, ReadOnlySource};
use tokio::{
    io::{AsyncSeekExt, AsyncWriteExt},
    sync::Semaphore,
    task::JoinSet,
};

const MAX_TRACKS: usize = 25;
const MAX_LAVALINK_AUDIO_BYTES: u64 = 128 * 1024 * 1024;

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

    fn youtube_request(&self, video_id: &str, itag: u32) -> Option<reqwest::RequestBuilder> {
        if video_id.len() != 11
            || !video_id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        {
            return None;
        }
        let mut url = self.url.join(&format!("/youtube/stream/{video_id}")).ok()?;
        url.query_pairs_mut().append_pair("itag", &itag.to_string());
        Some(self.client.get(url).headers(self.headers.clone()))
    }

    // The stream endpoint falls back to muxed itag 18 when audio formats are
    // SABR-blocked, which songbird cannot decode, so only audio itags are tried.
    async fn stream_audio(
        &self,
        video_id: &str,
    ) -> Result<Option<AudioStream<Box<dyn MediaSource>>>, AudioStreamError> {
        for itag in [251, 140] {
            let Some(request) = self.youtube_request(video_id, itag) else {
                return Ok(None);
            };
            match fetch_lavalink_audio(request).await {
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

async fn fetch_lavalink_audio(
    request: reqwest::RequestBuilder,
) -> Result<AudioStream<Box<dyn MediaSource>>, AudioStreamError> {
    let fail = |error: anyhow::Error| AudioStreamError::Fail(error.into());
    let response = request
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .context("requesting Lavalink audio")
        .map_err(fail)?;
    if !response.status().is_success() {
        return Err(fail(anyhow!("HTTP {}", response.status())));
    }
    if let Some(retry) = response.headers().get(RETRY_AFTER) {
        let seconds = retry
            .to_str()
            .ok()
            .and_then(|value| value.parse().ok())
            .ok_or_else(|| fail(anyhow!("invalid Retry-After header")))?;
        return Err(AudioStreamError::RetryIn(Duration::from_secs(seconds)));
    }

    // Lavalink's HTTP async deadline can expire while Songbird reads at playback speed.
    let file = download_lavalink_audio(response).await.map_err(fail)?;
    Ok(AudioStream {
        input: Box::new(file),
    })
}

async fn download_lavalink_audio(mut response: reqwest::Response) -> Result<std::fs::File> {
    let expected = response.content_length();
    if expected.is_some_and(|size| size > MAX_LAVALINK_AUDIO_BYTES) {
        bail!("Lavalink audio exceeds the download size limit");
    }
    let mut file = tokio::fs::File::from_std(tempfile::tempfile()?);
    let mut received = 0;
    while let Some(chunk) = response.chunk().await.context("reading Lavalink audio")? {
        received += chunk.len() as u64;
        if received > MAX_LAVALINK_AUDIO_BYTES {
            bail!("Lavalink audio exceeds the download size limit");
        }
        file.write_all(&chunk).await?;
    }
    if received == 0 || expected.is_some_and(|size| received != size) {
        bail!("incomplete Lavalink audio body");
    }
    file.seek(std::io::SeekFrom::Start(0)).await?;
    Ok(file.into_std().await)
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

    #[tokio::test]
    async fn lavalink_falls_back_when_a_successful_response_is_truncated() {
        use tokio::io::{AsyncBufReadExt, BufReader};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let node = Lavalink {
            url: Url::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap(),
            client: Client::new(),
            headers: HeaderMap::new(),
        };
        let server = tokio::spawn(async move {
            for (itag, length, body) in [(251, 10, "cut"), (140, 8, "complete")] {
                let (mut connection, _) = listener.accept().await.unwrap();
                let mut request = BufReader::new(&mut connection);
                let mut line = String::new();
                request.read_line(&mut line).await.unwrap();
                assert!(line.contains(&format!("itag={itag} ")));
                loop {
                    line.clear();
                    let read = request.read_line(&mut line).await.unwrap();
                    if read == 0 || line == "\r\n" {
                        break;
                    }
                }
                let response =
                    format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}");
                connection.write_all(response.as_bytes()).await.unwrap();
                connection.shutdown().await.unwrap();
            }
        });

        let mut stream = node.stream_audio("5F28ye50-Kc").await.unwrap().unwrap();
        let bytes = tokio::task::spawn_blocking(move || {
            let mut bytes = Vec::new();
            stream.input.read_to_end(&mut bytes).unwrap();
            bytes
        })
        .await
        .unwrap();
        assert_eq!(bytes, b"complete");
        server.await.unwrap();
    }

    #[tokio::test]
    #[ignore = "requires a running Lavalink and access to YouTube"]
    async fn teh_hijau_decodes_to_the_end() {
        let node = Lavalink::from_env().unwrap().expect("set LAVALINK_URL");
        let query = "https://www.youtube.com/watch?v=5F28ye50-Kc";
        let (_, tracks) = resolve(Some(&node), query).await.unwrap();
        let (input, metadata) = tracks.into_iter().next().unwrap();
        let expected = metadata.duration.unwrap();
        let mut audio = input
            .make_playable_async(get_codec_registry(), get_probe())
            .await
            .unwrap();
        let decoded = tokio::task::spawn_blocking(move || {
            let parsed = audio.parsed_mut().unwrap();
            let mut seconds = 0.0;
            while let Ok(packet) = parsed.format.next_packet() {
                let samples = parsed.decoder.decode(&packet).unwrap();
                seconds += samples.frames() as f64 / f64::from(samples.spec().rate);
            }
            Duration::from_secs_f64(seconds)
        })
        .await
        .unwrap();
        assert!(
            decoded.abs_diff(expected) < Duration::from_secs(2),
            "decoded {decoded:?} of {expected:?}"
        );
        println!("Decoded {decoded:?} of {expected:?}");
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
