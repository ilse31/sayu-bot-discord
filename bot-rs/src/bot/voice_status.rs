//! The status text under a voice channel: `/status`, else the playing song.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex as StdMutex, Weak};

use serenity::model::permissions::Permissions;
use songbird::events::{Event, EventContext, EventHandler as VoiceEventHandler, TrackEvent};
use songbird::Call;

use super::*;

const MAX_STATUS_CHARS: usize = 500;

// Last text sent per channel, so queue edits do not repeat the same request.
static SENT: LazyLock<StdMutex<HashMap<u64, String>>> = LazyLock::new(Default::default);

fn sent() -> std::sync::MutexGuard<'static, HashMap<u64, String>> {
    SENT.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

// Per channel: the permission check only covers the channel it was set in.
fn manual_key(guild_id: GuildId, channel: u64) -> String {
    format!("voice_status:{guild_id}:{channel}")
}

/// Both must be in a channel, the same one, and the user allowed to set it.
fn may_set_status(user: Option<u64>, bot: Option<u64>, permissions: Permissions) -> Option<u64> {
    let channel = bot.filter(|channel| user == Some(*channel))?;
    (permissions.set_voice_channel_status() || permissions.manage_channels()).then_some(channel)
}

fn desired_status(manual: &str, title: Option<&str>) -> String {
    let text = match (manual, title) {
        ("", Some(title)) => format!("🎶 {title}"),
        (manual, _) => manual.to_string(),
    };
    text.chars().take(MAX_STATUS_CHARS).collect()
}

async fn send_status(token: &str, channel: u64, status: &str) -> Result<()> {
    if sent().get(&channel).is_some_and(|last| last == status) {
        return Ok(());
    }
    let response = reqwest::Client::new()
        .put(format!(
            "https://discord.com/api/v10/channels/{channel}/voice-status"
        ))
        .header(reqwest::header::AUTHORIZATION, format!("Bot {token}"))
        .header(reqwest::header::USER_AGENT, "sayu-bot-rs")
        .json(&serde_json::json!({ "status": status }))
        .timeout(Duration::from_secs(10))
        .send()
        .await?;
    if !response.status().is_success() {
        anyhow::bail!(
            "Discord menolak status voice channel: {}",
            response.status()
        );
    }
    sent().insert(channel, status.to_string());
    Ok(())
}

impl Handler {
    /// Writes the status for the channel the bot is in, if it is in one.
    pub(super) async fn refresh_voice_status(
        &self,
        guild_id: GuildId,
        call: &Mutex<Call>,
    ) -> Result<()> {
        let (channel, title) = {
            let call = call.lock().await;
            let Some(channel) = call.current_channel() else {
                return Ok(());
            };
            let title = call
                .queue()
                .current()
                .map(|track| track.data::<MusicTrackMeta>().title.clone());
            (channel.0.get(), title)
        };
        let manual = self.storage.get_setting(&manual_key(guild_id, channel))?;
        let status = desired_status(&manual, title.as_deref());
        send_status(&self.config.token, channel, &status).await
    }

    /// Empties the status and forgets the manual text. Call before leaving.
    pub(super) async fn clear_voice_status(&self, guild_id: GuildId, call: &Mutex<Call>) {
        let Some(channel) = call.lock().await.current_channel() else {
            return;
        };
        let channel = channel.0.get();
        if let Err(error) = self.storage.set_setting(&manual_key(guild_id, channel), "") {
            tracing::warn!(%error, "failed to reset manual voice status");
        }
        if let Err(error) = send_status(&self.config.token, channel, "").await {
            tracing::warn!(%error, "failed to clear voice channel status");
        }
        sent().remove(&channel);
    }

    pub(super) async fn handle_status(
        &self,
        ctx: &Context,
        command: &CommandInteraction,
    ) -> Result<()> {
        let guild_id = command
            .guild_id
            .ok_or_else(|| anyhow!("command must be used in a guild"))?;
        let manager = songbird::get(ctx)
            .await
            .ok_or_else(|| anyhow!("voice manager is not registered"))?;
        let Some(call) = manager.get(guild_id) else {
            return self
                .respond(ctx, command, "❌ Masukkan bot dulu dengan `/join`.", true)
                .await;
        };
        let bot_channel = call.lock().await.current_channel().map(|id| id.0.get());
        let (user_channel, permissions) = ctx
            .cache
            .guild(guild_id)
            .map(|guild| {
                let user_channel = guild
                    .voice_states
                    .get(&command.user.id)
                    .and_then(|state| state.channel_id);
                let permissions = user_channel
                    .and_then(|id| guild.channels.get(&id))
                    .zip(command.member.as_deref())
                    .map(|(channel, member)| guild.user_permissions_in(channel, member))
                    .unwrap_or_else(Permissions::empty);
                (user_channel.map(ChannelId::get), permissions)
            })
            .unwrap_or((None, Permissions::empty()));
        let Some(channel) = may_set_status(user_channel, bot_channel, permissions) else {
            return self
                .respond(
                    ctx,
                    command,
                    "❌ Kamu harus berada di voice channel yang sama dengan bot dan punya izin **Set Voice Channel Status**.",
                    true,
                )
                .await;
        };
        let text = string_option(&command.data.options, "teks")
            .unwrap_or_default()
            .trim();
        self.storage
            .set_setting(&manual_key(guild_id, channel), text)?;
        command.defer_ephemeral(&ctx.http).await?;
        let content = match self.refresh_voice_status(guild_id, &call).await {
            Ok(()) if text.is_empty() => {
                "✅ Status manual dihapus. Status sekarang mengikuti lagu.".to_string()
            }
            Ok(()) => format!("✅ Status voice channel: **{text}**"),
            Err(error) => {
                format!("❌ {error}\nPastikan role bot punya izin **Set Voice Channel Status**.")
            }
        };
        command
            .edit_response(&ctx.http, EditInteractionResponse::new().content(content))
            .await?;
        Ok(())
    }
}

/// Refreshes the status after a song ends, is skipped, or fails.
struct StatusOnEnd {
    handler: Handler,
    call: Weak<Mutex<Call>>,
    guild_id: GuildId,
}

pub(super) fn watch_track(
    handler: &Handler,
    call: &Arc<Mutex<Call>>,
    guild_id: GuildId,
    track: &TrackHandle,
) {
    for event in [TrackEvent::End, TrackEvent::Error] {
        let hook = StatusOnEnd {
            handler: handler.clone(),
            call: Arc::downgrade(call),
            guild_id,
        };
        let _ = track.add_event(Event::Track(event), hook);
    }
}

#[async_trait]
impl VoiceEventHandler for StatusOnEnd {
    async fn act(&self, _context: &EventContext<'_>) -> Option<Event> {
        let (handler, call) = (self.handler.clone(), self.call.clone());
        let guild_id = self.guild_id;
        tokio::spawn(async move {
            // Let the queue move on to the next song first.
            tokio::time::sleep(Duration::from_millis(500)).await;
            let Some(call) = call.upgrade() else { return };
            if let Err(error) = handler.refresh_voice_status(guild_id, &call).await {
                tracing::warn!(%error, "failed to update voice channel status");
            }
        });
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_needs_the_same_channel_and_permission() {
        let allowed = Permissions::SET_VOICE_CHANNEL_STATUS;
        assert_eq!(may_set_status(Some(1), Some(1), allowed), Some(1));
        assert_eq!(may_set_status(None, None, allowed), None);
        assert_eq!(may_set_status(Some(2), Some(1), allowed), None);
        assert_eq!(may_set_status(Some(1), Some(1), Permissions::empty()), None);
    }

    #[test]
    fn manual_status_wins_over_the_song_title() {
        assert_eq!(desired_status("", Some("Lagu")), "🎶 Lagu");
        assert_eq!(desired_status("NGETES BOT", Some("Lagu")), "NGETES BOT");
        assert_eq!(desired_status("", None), "");
        assert_eq!(desired_status(&"a".repeat(600), None).len(), 500);
    }
}
