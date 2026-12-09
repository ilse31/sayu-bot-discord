use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::Router;
use serenity::client::Context;
use serenity::model::channel::ChannelType;
use serenity::model::guild::Guild;
use serenity::model::id::{ChannelId, GuildId};
use tokio::sync::{RwLock, RwLockReadGuard};

use crate::storage::Storage;

const DRAIN_LEASE: Duration = Duration::from_secs(60);

#[derive(Clone, Default)]
pub struct PlaybackGate(Arc<RwLock<Option<Instant>>>);

impl PlaybackGate {
    pub fn admit(&self) -> Option<RwLockReadGuard<'_, Option<Instant>>> {
        let guard = self.0.try_read().ok()?;
        if guard.is_some_and(|until| until > Instant::now()) {
            return None;
        }
        Some(guard)
    }

    async fn drain(&self) {
        *self.0.write().await = Some(Instant::now() + DRAIN_LEASE);
    }

    async fn reopen(&self) {
        *self.0.write().await = None;
    }
}

pub async fn start_control(playback: PlaybackGate, voice: Arc<songbird::Songbird>) -> Result<()> {
    let Ok(port) = std::env::var("VOICE_CONTROL_PORT") else {
        return Ok(());
    };
    let port = port.parse::<u16>()?;
    let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port)).await?;
    let router = Router::new()
        .route("/healthz", get(|| async { StatusCode::NO_CONTENT }))
        .route(
            "/drain",
            post(
                |State((gate, voice)): State<(PlaybackGate, Arc<songbird::Songbird>)>| async move {
                    gate.drain().await;
                    let calls: Vec<_> = voice.iter().map(|(_, call)| call).collect();
                    for call in calls {
                        if !call.lock().await.queue().is_empty() {
                            return StatusCode::CONFLICT;
                        }
                    }
                    StatusCode::NO_CONTENT
                },
            )
            .delete(
                |State((gate, _)): State<(PlaybackGate, Arc<songbird::Songbird>)>| async move {
                    gate.reopen().await;
                    StatusCode::NO_CONTENT
                },
            ),
        )
        .with_state((playback, voice));
    tokio::spawn(async move {
        if let Err(error) = axum::serve(listener, router).await {
            tracing::error!(%error, "voice deployment control stopped");
        }
    });
    Ok(())
}

pub(crate) fn remember_channel(
    storage: &Storage,
    guild: GuildId,
    channel: Option<ChannelId>,
) -> Result<()> {
    let value = channel.map(|id| id.to_string()).unwrap_or_default();
    storage.set_setting(&format!("voice_rejoin:{guild}"), &value)
}

fn saved_channel(storage: &Storage, guild: GuildId) -> Result<Option<ChannelId>> {
    Ok(storage
        .get_setting(&format!("voice_rejoin:{guild}"))?
        .parse::<u64>()
        .ok()
        .filter(|id| *id != 0)
        .map(ChannelId::new))
}

pub(crate) async fn restore_channel(storage: &Storage, ctx: &Context, guild: &Guild) {
    let channel = match saved_channel(storage, guild.id) {
        Ok(Some(channel)) => channel,
        Ok(None) => return,
        Err(error) => {
            tracing::warn!(%error, guild = %guild.id, "failed to read saved voice channel");
            return;
        }
    };
    if !guild
        .channels
        .get(&channel)
        .is_some_and(|channel| matches!(channel.kind, ChannelType::Voice | ChannelType::Stage))
    {
        let _ = remember_channel(storage, guild.id, None);
        return;
    }
    if let Some(manager) = songbird::get(ctx).await {
        if manager.get(guild.id).is_none() {
            match manager.join(guild.id, channel).await {
                Ok(_) => {
                    tracing::info!(guild = %guild.id, %channel, "rejoined saved voice channel")
                }
                Err(error) => {
                    tracing::warn!(guild = %guild.id, %channel, %error, "voice rejoin failed")
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn drain_waits_for_existing_admission_and_blocks_new_plays() {
        let gate = PlaybackGate::default();
        let current = gate.admit().unwrap();
        let drain_gate = gate.clone();
        let drain = tokio::spawn(async move { drain_gate.drain().await });
        tokio::task::yield_now().await;
        assert!(!drain.is_finished());
        drop(current);
        drain.await.unwrap();
        assert!(gate.admit().is_none());
        gate.reopen().await;
        assert!(gate.admit().is_some());
    }

    #[test]
    fn channel_checkpoint_survives_process_restart_and_can_be_cleared() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::new(dir.path()).unwrap();
        let guild = GuildId::new(1);
        let channel = ChannelId::new(2);
        remember_channel(&storage, guild, Some(channel)).unwrap();
        let storage = Storage::new(dir.path()).unwrap();
        assert_eq!(saved_channel(&storage, guild).unwrap(), Some(channel));
        remember_channel(&storage, guild, None).unwrap();
        assert_eq!(saved_channel(&storage, guild).unwrap(), None);
    }
}
