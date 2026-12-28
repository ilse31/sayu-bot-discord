//! Shuffle, loop, and the control buttons under `/play`.

use std::collections::HashSet;
use std::sync::{LazyLock, Mutex as StdMutex, Weak};

use rand::seq::SliceRandom;
use songbird::events::{Event, EventContext, EventHandler as VoiceEventHandler, TrackEvent};
use songbird::tracks::LoopState;
use songbird::Call;

use super::*;

pub(super) const CONTROL_PREFIX: &str = "music_ctl:";

// Songbird has no queue loop, so remember which guilds asked for one.
static QUEUE_LOOPS: LazyLock<StdMutex<HashSet<u64>>> = LazyLock::new(Default::default);

fn queue_loops() -> std::sync::MutexGuard<'static, HashSet<u64>> {
    QUEUE_LOOPS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(super) fn forget_loop(guild_id: GuildId) {
    queue_loops().remove(&guild_id.get());
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum LoopMode {
    Off,
    Track,
    Queue,
}

impl LoopMode {
    fn next(self) -> Self {
        match self {
            Self::Off => Self::Track,
            Self::Track => Self::Queue,
            Self::Queue => Self::Off,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Off => "mati",
            Self::Track => "lagu ini",
            Self::Queue => "seluruh antrean",
        }
    }
}

pub(super) fn control_rows() -> Vec<CreateActionRow> {
    let button = |action: &str, emoji: char| {
        CreateButton::new(format!("{CONTROL_PREFIX}{action}"))
            .emoji(emoji)
            .style(serenity::all::ButtonStyle::Secondary)
    };
    vec![
        CreateActionRow::Buttons(vec![
            button("restart", '⏮'),
            button("pause", '⏯'),
            button("skip", '⏭'),
            button("stop", '⏹'),
            button("shuffle", '🔀'),
        ]),
        CreateActionRow::Buttons(vec![
            button("loop", '🔁'),
            button("queue", '📜'),
            button("lyrics", '🎤'),
        ]),
    ]
}

/// Shuffles the waiting songs and leaves the playing one in place.
fn shuffle_waiting(queue: &TrackQueue) -> usize {
    queue.modify_queue(|tracks| {
        let waiting = tracks.len().saturating_sub(1);
        if waiting > 1 {
            tracks.make_contiguous()[1..].shuffle(&mut rand::rng());
        }
        waiting
    })
}

// "Song (Official Video) [HD]" finds nothing on LRCLIB, "Song" does.
fn lyrics_query(title: &str) -> &str {
    let cut = title.find(['(', '[']).unwrap_or(title.len());
    match title[..cut].trim() {
        "" => title,
        clean => clean,
    }
}

/// Puts a finished song back at the end of the queue while queue loop is on.
struct Requeue {
    handler: Handler,
    call: Weak<Mutex<Call>>,
    guild_id: GuildId,
    url: String,
    requester: String,
}

pub(super) fn watch_for_loop(
    handler: &Handler,
    call: &Arc<Mutex<Call>>,
    guild_id: GuildId,
    track: &TrackHandle,
) {
    voice_status::watch_track(handler, call, guild_id, track);
    let meta = track.data::<MusicTrackMeta>();
    let Some(url) = meta.url.clone() else { return };
    let requeue = Requeue {
        handler: handler.clone(),
        call: Arc::downgrade(call),
        guild_id,
        url,
        requester: meta.requester.clone(),
    };
    let _ = track.add_event(Event::Track(TrackEvent::End), requeue);
}

#[async_trait]
impl VoiceEventHandler for Requeue {
    async fn act(&self, context: &EventContext<'_>) -> Option<Event> {
        // Only a song that played to the end repeats; skip, stop and remove do not.
        let finished = matches!(context, EventContext::Track(tracks)
            if tracks.iter().any(|(state, _)| state.playing == PlayMode::End));
        if !finished || !queue_loops().contains(&self.guild_id.get()) {
            return None;
        }
        let handler = self.handler.clone();
        let call = self.call.clone();
        let (guild_id, url, requester) = (self.guild_id, self.url.clone(), self.requester.clone());
        tokio::spawn(async move {
            // A deploy that is draining the queue must not get new songs.
            let Some(_playback) = handler.playback.admit() else {
                return;
            };
            let resolved = crate::music::resolve(handler.lavalink.as_ref(), &url).await;
            let Some(call) = call.upgrade() else { return };
            let (input, mut meta) = match resolved.map(|(_, mut tracks)| tracks.drain(..).next()) {
                Ok(Some(track)) => track,
                Ok(None) => return,
                Err(error) => {
                    tracing::warn!(%error, "queue loop could not load the song again");
                    return;
                }
            };
            meta.requester = requester;
            let mut voice = call.lock().await;
            // `/stop` may have run while the song was loading.
            if !queue_loops().contains(&guild_id.get()) {
                return;
            }
            let track = voice
                .enqueue(songbird::tracks::Track::new_with_data(
                    input,
                    Arc::new(meta),
                ))
                .await;
            watch_for_loop(&handler, &call, guild_id, &track);
        });
        None
    }
}

async fn current_track(ctx: &Context, guild_id: GuildId) -> Result<Option<TrackHandle>> {
    Ok(Handler::music_queue_tracks(ctx, guild_id)
        .await?
        .into_iter()
        .next())
}

async fn loop_mode(guild_id: GuildId, current: &TrackHandle) -> LoopMode {
    if queue_loops().contains(&guild_id.get()) {
        return LoopMode::Queue;
    }
    match current.get_info().await {
        Ok(info) if info.loops == LoopState::Infinite => LoopMode::Track,
        _ => LoopMode::Off,
    }
}

fn set_loop_mode(guild_id: GuildId, current: &TrackHandle, mode: LoopMode) -> Result<()> {
    if mode == LoopMode::Track {
        current.enable_loop()?;
    } else {
        current.disable_loop()?;
    }
    if mode == LoopMode::Queue {
        queue_loops().insert(guild_id.get());
    } else {
        forget_loop(guild_id);
    }
    Ok(())
}

async fn shuffle(ctx: &Context, guild_id: GuildId) -> Result<usize> {
    let manager = songbird::get(ctx)
        .await
        .ok_or_else(|| anyhow!("voice manager is not registered"))?;
    let Some(call) = manager.get(guild_id) else {
        return Ok(0);
    };
    let waiting = shuffle_waiting(call.lock().await.queue());
    Ok(waiting)
}

fn shuffle_message(waiting: usize) -> String {
    if waiting > 1 {
        format!("🔀 **{waiting}** lagu di antrean sudah diacak.")
    } else {
        "❌ Butuh minimal 2 lagu menunggu untuk diacak.".to_string()
    }
}

fn in_voice(ctx: &Context, guild_id: GuildId, user: UserId) -> bool {
    ctx.cache.guild(guild_id).is_some_and(|guild| {
        guild
            .voice_states
            .get(&user)
            .is_some_and(|state| state.channel_id.is_some())
    })
}

impl Handler {
    pub(super) async fn handle_music_shuffle(
        &self,
        ctx: &Context,
        command: &CommandInteraction,
    ) -> Result<()> {
        let guild_id = command
            .guild_id
            .ok_or_else(|| anyhow!("command must be used in a guild"))?;
        if !in_voice(ctx, guild_id, command.user.id) {
            return self
                .respond(ctx, command, "❌ You must be in a voice channel!", true)
                .await;
        }
        let waiting = shuffle(ctx, guild_id).await?;
        self.respond(ctx, command, shuffle_message(waiting), waiting < 2)
            .await
    }

    pub(super) async fn handle_music_loop(
        &self,
        ctx: &Context,
        command: &CommandInteraction,
    ) -> Result<()> {
        let guild_id = command
            .guild_id
            .ok_or_else(|| anyhow!("command must be used in a guild"))?;
        if !in_voice(ctx, guild_id, command.user.id) {
            return self
                .respond(ctx, command, "❌ You must be in a voice channel!", true)
                .await;
        }
        let Some(current) = current_track(ctx, guild_id).await? else {
            return self
                .respond(ctx, command, "❌ There is nothing playing!", true)
                .await;
        };
        let mode = match string_option(&command.data.options, "mode") {
            Some("track") => LoopMode::Track,
            Some("queue") => LoopMode::Queue,
            _ => LoopMode::Off,
        };
        set_loop_mode(guild_id, &current, mode)?;
        self.respond(
            ctx,
            command,
            format!("🔁 Loop: **{}**", mode.label()),
            false,
        )
        .await
    }

    pub(super) async fn handle_music_button(
        &self,
        ctx: &Context,
        component: &ComponentInteraction,
        action: &str,
    ) -> Result<()> {
        let guild_id = component
            .guild_id
            .ok_or_else(|| anyhow!("component must be used in a guild"))?;
        let reply = |content: String| response_message(content, true);
        if action == "queue" {
            let tracks = Self::music_queue_tracks(ctx, guild_id).await?;
            component
                .create_response(
                    &ctx.http,
                    CreateInteractionResponse::Message(
                        music_queue_message(&tracks, 0).ephemeral(true),
                    ),
                )
                .await?;
            return Ok(());
        }
        let current = current_track(ctx, guild_id).await?;
        let error = if !in_voice(ctx, guild_id, component.user.id) {
            Some("❌ You must be in a voice channel!")
        } else if current.is_none() {
            Some("❌ There is nothing playing!")
        } else {
            None
        };
        let (None, Some(current)) = (error, current) else {
            component
                .create_response(&ctx.http, reply(error.unwrap_or_default().to_string()))
                .await?;
            return Ok(());
        };

        if action == "lyrics" {
            let title = current.data::<MusicTrackMeta>().title.clone();
            component.defer_ephemeral(&ctx.http).await?;
            let response = match crate::media::fetch_lyrics(lyrics_query(&title), None).await {
                Ok(Some(song)) => {
                    let lyrics = song.plain_lyrics.unwrap_or_default();
                    let response = EditInteractionResponse::new();
                    if lyrics.encode_utf16().count() <= 4096 {
                        let heading: String = format!("{} — {}", song.track_name, song.artist_name)
                            .chars()
                            .take(256)
                            .collect();
                        response.embed(embed(&heading, &lyrics, 0xa200ff))
                    } else {
                        response.new_attachment(CreateAttachment::bytes(
                            lyrics.into_bytes(),
                            "lirik.txt",
                        ))
                    }
                }
                Ok(None) => EditInteractionResponse::new()
                    .content("Lirik tidak ditemukan. Coba `/lyrics` dengan judul lain."),
                Err(error) => {
                    tracing::warn!(%error, "LRCLIB lyrics lookup failed");
                    EditInteractionResponse::new()
                        .content("❌ Layanan pencarian lirik sedang tidak tersedia.")
                }
            };
            component.edit_response(&ctx.http, response).await?;
            return Ok(());
        }

        let message = match action {
            "restart" => match current.seek_async(Duration::ZERO).await {
                Ok(_) => "⏮️ Lagu diulang dari awal.".to_string(),
                Err(_) => "❌ Lagu ini tidak bisa diulang dari awal.".to_string(),
            },
            "pause" => {
                if current.get_info().await?.playing == PlayMode::Pause {
                    current.play()?;
                    "▶️ Lagu dilanjutkan.".to_string()
                } else {
                    current.pause()?;
                    "⏸️ Lagu dijeda.".to_string()
                }
            }
            "skip" => {
                current.stop()?;
                "⏭️ Lagu dilewati.".to_string()
            }
            "stop" => {
                forget_loop(guild_id);
                if let Some(manager) = songbird::get(ctx).await {
                    if let Some(call) = manager.get(guild_id) {
                        call.lock().await.queue().stop();
                    }
                }
                "⏹️ Stopped the music and cleared the queue!".to_string()
            }
            "shuffle" => shuffle_message(shuffle(ctx, guild_id).await?),
            "loop" => {
                let mode = loop_mode(guild_id, &current).await.next();
                set_loop_mode(guild_id, &current, mode)?;
                format!("🔁 Loop: **{}**", mode.label())
            }
            _ => return Ok(()),
        };
        component.create_response(&ctx.http, reply(message)).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use songbird::{tracks::Track, Driver};

    #[tokio::test]
    async fn shuffle_keeps_the_playing_song_and_every_waiting_song() {
        let mut driver = Driver::default();
        for index in 0..8 {
            let meta = MusicTrackMeta {
                title: format!("Lagu {index}"),
                url: None,
                requester: "1".into(),
                duration: None,
                thumbnail: None,
            };
            driver.enqueue_with_preload(
                Track::new_with_data(Vec::<u8>::new().into(), Arc::new(meta)),
                None,
            );
        }
        let ids = |driver: &Driver| {
            driver
                .queue()
                .current_queue()
                .iter()
                .map(TrackHandle::uuid)
                .collect::<Vec<_>>()
        };
        let before = ids(&driver);
        assert_eq!(shuffle_waiting(driver.queue()), 7);
        let mut after = ids(&driver);
        assert_eq!(after[0], before[0]);
        let mut sorted = before.clone();
        after.sort();
        sorted.sort();
        assert_eq!(after, sorted);
    }

    #[test]
    fn loop_button_cycles_and_lyrics_query_drops_video_suffixes() {
        assert_eq!(LoopMode::Off.next(), LoopMode::Track);
        assert_eq!(LoopMode::Track.next(), LoopMode::Queue);
        assert_eq!(LoopMode::Queue.next(), LoopMode::Off);
        assert_eq!(lyrics_query("Lagu (Official Video) [HD]"), "Lagu");
        assert_eq!(lyrics_query("(Intro)"), "(Intro)");
    }
}
