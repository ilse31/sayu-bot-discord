use std::path::PathBuf;

use anyhow::{Context, Result};
use serde_json::json;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VoiceInfo {
    pub key: &'static str,
    pub id: &'static str,
    pub name: &'static str,
    pub emoji: &'static str,
    pub description: &'static str,
}

pub const VOICES: &[VoiceInfo] = &[
    VoiceInfo {
        key: "ardi",
        id: "id-ID-ArdiNeural",
        name: "Ardi",
        emoji: "👨",
        description: "Pria Indonesia (Edge TTS)",
    },
    VoiceInfo {
        key: "gadis",
        id: "id-ID-GadisNeural",
        name: "Gadis",
        emoji: "👩",
        description: "Wanita Indonesia (Edge TTS)",
    },
    VoiceInfo {
        key: "guy",
        id: "en-US-GuyNeural",
        name: "Guy",
        emoji: "👱‍♂️",
        description: "Pria English (US) (Edge TTS)",
    },
    VoiceInfo {
        key: "aria",
        id: "en-US-AriaNeural",
        name: "Aria",
        emoji: "👱‍♀️",
        description: "Wanita English (US) (Edge TTS)",
    },
];

pub fn voice_info(key: &str) -> VoiceInfo {
    VOICES
        .iter()
        .copied()
        .find(|voice| voice.key == key)
        .unwrap_or(VOICES[0])
}

pub async fn generate_tts(text: &str, voice: VoiceInfo, edge_tts_url: &str) -> Result<PathBuf> {
    let bytes = reqwest::Client::new()
        .post(format!(
            "{}/v1/audio/speech",
            edge_tts_url.trim_end_matches('/')
        ))
        .json(&json!({
            "model": "tts-1",
            "input": text,
            "voice": voice.id,
            "response_format": "mp3",
            "speed": 1.0
        }))
        .send()
        .await
        .context("send Edge TTS request")?
        .error_for_status()
        .context("Edge TTS API error")?
        .bytes()
        .await
        .context("read Edge TTS audio")?;

    let file = std::env::temp_dir().join(format!(
        "sayu-tts-{}-{}.mp3",
        std::process::id(),
        chrono::Utc::now().timestamp_millis()
    ));
    tokio::fs::write(&file, bytes)
        .await
        .with_context(|| format!("write {}", file.display()))?;
    Ok(file)
}

pub fn asset_path(file_name: &str) -> Option<PathBuf> {
    let configured = std::env::var("BOT_ASSETS_PATH").unwrap_or_else(|_| "assets".to_string());
    let candidates = [
        PathBuf::from(&configured).join(file_name),
        PathBuf::from("../bot/src/assets").join(file_name),
        PathBuf::from("bot/src/assets").join(file_name),
    ];
    candidates.into_iter().find(|path| path.exists())
}
