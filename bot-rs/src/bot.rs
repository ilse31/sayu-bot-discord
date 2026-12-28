use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use serenity::async_trait;
use serenity::builder::{
    CreateActionRow, CreateAttachment, CreateButton, CreateEmbed, CreateEmbedFooter,
    CreateInteractionResponse, CreateInteractionResponseFollowup, CreateInteractionResponseMessage,
    CreateMessage, EditInteractionResponse,
};
use serenity::model::application::{
    CommandDataOption, CommandDataOptionValue, CommandInteraction, ComponentInteraction,
    ComponentInteractionDataKind, Interaction, ResolvedTarget,
};
use serenity::model::channel::Message;
use serenity::model::gateway::Ready;
use serenity::model::id::{ChannelId, GuildId, RoleId, UserId};
use serenity::model::voice::VoiceState;
use serenity::prelude::*;
use songbird::tracks::PlayMode;
use songbird::tracks::{TrackHandle, TrackQueue};

use crate::ai::{default_history, generate_response, generate_with_mimo_image};
use crate::config::Config;
use crate::media::{fetch_anime_image, fetch_dracin, fetch_ongoing_anime, format_shows, Show};
use crate::music::{Lavalink, MusicTrackMeta};
use crate::storage::Storage;
use crate::text::{
    format_poll, format_uptime, parse_admin_command, parse_birthday, parse_commits,
    parse_interaction, parse_message_link, parse_poll_options, relative_time, ship_percentage,
    AdminCommand, ChangelogCommit, ParsedInteraction,
};
use crate::weather::{format_weather_message, get_coordinates, get_weather};
use crate::xbox::{
    fetch_deals, fetch_free_games, fetch_gamepass, format_deals, format_free, format_gamepass,
};

#[path = "bot/admin_tools.rs"]
mod admin_tools;
#[path = "bot/music_controls.rs"]
mod music_controls;
#[path = "bot/voice_status.rs"]
mod voice_status;

// Pilihan dibaca dari label tombol vote, jadi teks pilihan tidak perlu disimpan di DB.
fn poll_options(message: &Message) -> Vec<String> {
    message
        .components
        .iter()
        .flat_map(|row| row.components.iter())
        .filter_map(|component| match component {
            serenity::model::application::ActionRowComponent::Button(button) => {
                match &button.data {
                    serenity::model::application::ButtonKind::NonLink { custom_id, .. }
                        if custom_id.starts_with("poll_vote_") =>
                    {
                        button.label.clone()
                    }
                    _ => None,
                }
            }
            _ => None,
        })
        .collect()
}

// Tulis hasil akhir ke embed, hapus tombol, lalu buang data vote.
pub async fn close_poll(
    http: &serenity::http::Http,
    storage: &Storage,
    message: &Message,
) -> Result<()> {
    let message_id = message.id.to_string();
    let options = poll_options(message);
    let counts = storage.poll_counts(&message_id, options.len())?;
    let old = message.embeds.first();
    let title = old.and_then(|embed| embed.title.as_deref()).unwrap_or("");
    let creator = old
        .and_then(|embed| embed.footer.as_ref())
        .and_then(|footer| footer.text.split(" • ").next())
        .unwrap_or("Poll");
    let closed = embed(
        &format!("🔒 [Selesai] {}", title.trim_start_matches("🗳️ ")),
        &format_poll(&options, &counts),
        0x808080,
    )
    .footer(serenity::builder::CreateEmbedFooter::new(format!(
        "{} • ditutup",
        creator
    )));
    message
        .channel_id
        .edit_message(
            http,
            message.id,
            serenity::builder::EditMessage::new()
                .embed(closed)
                .components(vec![]),
        )
        .await?;
    storage.delete_poll(&message_id)
}

#[derive(Clone)]
pub struct Handler {
    pub storage: Storage,
    pub config: Config,
    pub started_at: Instant,
    pub lavalink: Option<Lavalink>,
    pub playback: crate::voice_continuity::PlaybackGate,
}

fn option_value<'a>(
    options: &'a [CommandDataOption],
    name: &str,
) -> Option<&'a CommandDataOptionValue> {
    options
        .iter()
        .find(|option| option.name == name)
        .map(|option| &option.value)
}

fn string_option<'a>(options: &'a [CommandDataOption], name: &str) -> Option<&'a str> {
    match option_value(options, name) {
        Some(CommandDataOptionValue::String(value)) => Some(value),
        _ => None,
    }
}

fn integer_option(options: &[CommandDataOption], name: &str) -> Option<i64> {
    match option_value(options, name) {
        Some(CommandDataOptionValue::Integer(value)) => Some(*value),
        _ => None,
    }
}

fn bool_option(options: &[CommandDataOption], name: &str) -> Option<bool> {
    match option_value(options, name) {
        Some(CommandDataOptionValue::Boolean(value)) => Some(*value),
        _ => None,
    }
}

fn channel_option(options: &[CommandDataOption], name: &str) -> Option<ChannelId> {
    match option_value(options, name) {
        Some(CommandDataOptionValue::Channel(value)) => Some(*value),
        _ => None,
    }
}

fn user_option(options: &[CommandDataOption], name: &str) -> Option<UserId> {
    match option_value(options, name) {
        Some(CommandDataOptionValue::User(value)) => Some(*value),
        _ => None,
    }
}

fn role_option(options: &[CommandDataOption], name: &str) -> Option<RoleId> {
    match option_value(options, name) {
        Some(CommandDataOptionValue::Role(value)) => Some(*value),
        _ => None,
    }
}

fn subcommand(options: &[CommandDataOption]) -> Option<(&str, &[CommandDataOption])> {
    let first = options.first()?;
    match &first.value {
        CommandDataOptionValue::SubCommand(suboptions) => Some((first.name.as_str(), suboptions)),
        CommandDataOptionValue::SubCommandGroup(group) => {
            let nested = group.first()?;
            match &nested.value {
                CommandDataOptionValue::SubCommand(suboptions) => {
                    Some((nested.name.as_str(), suboptions))
                }
                _ => None,
            }
        }
        _ => None,
    }
}

fn embed(title: &str, description: &str, color: u32) -> CreateEmbed {
    CreateEmbed::new()
        .title(title)
        .description(description)
        .colour(color)
}

const QUEUE_PAGE_SIZE: usize = 10;
const QUEUE_PAGE_PREFIX: &str = "music_queue:";
const QUEUE_CLEAR_ID: &str = "music_queue_clear";

const COMMITS_PER_PAGE: usize = 5;
const CHANGELOG_PREFIX: &str = "changelog:";
const CHANGELOG_REPO: &str = "ilse31/sayu-bot-discord";
const CHANGELOG_COLLECTOR_SECS: u64 = 300;

async fn fetch_commits() -> Result<Vec<ChangelogCommit>> {
    let mut request = reqwest::Client::new()
        .get(format!(
            "https://api.github.com/repos/{CHANGELOG_REPO}/commits"
        ))
        .query(&[("per_page", "50")])
        .header(reqwest::header::USER_AGENT, "sayu-bot-rs")
        .header(reqwest::header::ACCEPT, "application/vnd.github.v3+json")
        .timeout(Duration::from_secs(8));
    if let Ok(token) = std::env::var("GITHUB_TOKEN") {
        if !token.is_empty() {
            request = request.bearer_auth(token);
        }
    }
    let data: serde_json::Value = request.send().await?.error_for_status()?.json().await?;
    Ok(parse_commits(&data))
}

fn changelog_view(
    commits: &[ChangelogCommit],
    requested_page: usize,
) -> (CreateEmbed, Vec<CreateActionRow>) {
    let total = commits.len();
    let pages = total.div_ceil(COMMITS_PER_PAGE).max(1);
    let page = requested_page.min(pages - 1);
    let mut view = embed(
        "📝 Changelog",
        &format!("Latest commits from [{CHANGELOG_REPO}](https://github.com/{CHANGELOG_REPO})"),
        0x24292e,
    )
    .footer(CreateEmbedFooter::new(format!(
        "Page {} of {} • {} total commits",
        page + 1,
        pages,
        total
    )))
    .timestamp(serenity::model::Timestamp::now());
    for commit in commits
        .iter()
        .skip(page * COMMITS_PER_PAGE)
        .take(COMMITS_PER_PAGE)
    {
        view = view.field(
            format!("`{}` {}", commit.sha, commit.message),
            format!("👤 {} • 🕐 {}", commit.author, relative_time(&commit.date)),
            false,
        );
    }
    (view, changelog_rows(page, pages))
}

fn changelog_rows(page: usize, pages: usize) -> Vec<CreateActionRow> {
    if pages <= 1 {
        return Vec::new();
    }
    vec![CreateActionRow::Buttons(vec![
        CreateButton::new(format!("{CHANGELOG_PREFIX}0:first"))
            .label("⏮️")
            .style(serenity::all::ButtonStyle::Secondary)
            .disabled(page == 0),
        CreateButton::new(format!("{CHANGELOG_PREFIX}{}:prev", page.saturating_sub(1)))
            .label("◀️")
            .style(serenity::all::ButtonStyle::Primary)
            .disabled(page == 0),
        CreateButton::new("changelog_page")
            .label(format!("{}/{}", page + 1, pages))
            .style(serenity::all::ButtonStyle::Secondary)
            .disabled(true),
        CreateButton::new(format!("{CHANGELOG_PREFIX}{}:next", page + 1))
            .label("▶️")
            .style(serenity::all::ButtonStyle::Primary)
            .disabled(page + 1 == pages),
        CreateButton::new(format!("{CHANGELOG_PREFIX}{}:last", pages - 1))
            .label("⏭️")
            .style(serenity::all::ButtonStyle::Secondary)
            .disabled(page + 1 == pages),
    ])]
}

fn changelog_target_page(custom_id: &str) -> Option<usize> {
    custom_id
        .strip_prefix(CHANGELOG_PREFIX)?
        .split(':')
        .next()?
        .parse()
        .ok()
}

struct LogicInfo {
    name: &'static str,
    color: u32,
    emoji: &'static str,
    desc: &'static str,
    model: &'static str,
}

fn logic_info(logic: &str) -> LogicInfo {
    match logic {
        "pro" => LogicInfo {
            name: "Pro",
            color: 0x1f1f1f,
            emoji: "🧠",
            desc: "MiMo Pro — reasoning & kreatif",
            model: "mimo-v2.6-pro",
        },
        _ => LogicInfo {
            name: "Flash",
            color: 0xff6900,
            emoji: "⚡",
            desc: "MiMo Flash — cepat & ringan (default)",
            model: "mimo-v2.6-flash",
        },
    }
}

fn logic_activity(logic: &str) -> &'static str {
    match logic {
        "pro" => "🧠 MiMo Pro",
        _ => "🧠 MiMo Flash",
    }
}

fn music_queue_message(
    tracks: &[TrackHandle],
    requested_page: usize,
) -> CreateInteractionResponseMessage {
    let Some(current) = tracks.first() else {
        return CreateInteractionResponseMessage::new()
            .content("🎵 Antrean lagu kosong.")
            .embeds(Vec::new())
            .components(Vec::new());
    };
    let waiting = tracks.len() - 1;
    let pages = waiting.div_ceil(QUEUE_PAGE_SIZE).max(1);
    let page = requested_page.min(pages - 1);
    let start = 1 + page * QUEUE_PAGE_SIZE;
    let mut lines = vec![format!(
        "🎶 **Sedang diputar** {}",
        music_queue_line(current)
    )];
    lines.extend(
        tracks
            .iter()
            .enumerate()
            .skip(start)
            .take(QUEUE_PAGE_SIZE)
            .map(|(number, track)| format!("**{number}.** {}", music_queue_line(track))),
    );
    let mut queue_embed =
        embed("📜 Antrean Lagu", &lines.join("\n"), 0xa200ff).footer(CreateEmbedFooter::new(
            format!("{waiting} lagu menunggu • Halaman {}/{pages}", page + 1),
        ));
    if let Some(thumbnail) = &current.data::<MusicTrackMeta>().thumbnail {
        queue_embed = queue_embed.thumbnail(thumbnail);
    }
    let mut components = Vec::new();
    if pages > 1 {
        components.push(CreateActionRow::Buttons(vec![
            CreateButton::new(format!("{QUEUE_PAGE_PREFIX}{}", page.saturating_sub(1)))
                .label("Sebelumnya")
                .disabled(page == 0),
            CreateButton::new(format!("{QUEUE_PAGE_PREFIX}{}", page + 1))
                .label("Berikutnya")
                .disabled(page + 1 == pages),
        ]));
    }
    components.push(CreateActionRow::Buttons(vec![CreateButton::new(
        QUEUE_CLEAR_ID,
    )
    .label("Kosongkan antrean")
    .emoji('🗑')
    .style(serenity::all::ButtonStyle::Danger)
    .disabled(waiting == 0)]));
    CreateInteractionResponseMessage::new()
        .embed(queue_embed)
        .components(components)
}

fn now_playing_text(line: &str, position: Duration, paused: bool) -> String {
    let state = if paused {
        "⏸️ **Dijeda**"
    } else {
        "🎶 **Sedang diputar**"
    };
    let seconds = position.as_secs();
    format!(
        "{state}\n{line}\nPosisi: `{}:{:02}`",
        seconds / 60,
        seconds % 60
    )
}

fn music_queue_line(track: &TrackHandle) -> String {
    let meta = track.data::<MusicTrackMeta>();
    let title = meta.title.replace(['\n', '\r'], " ");
    let mut chars = title.chars();
    let mut title: String = chars.by_ref().take(72).collect();
    if chars.next().is_some() {
        title.push('…');
    }
    let title = serenity::utils::MessageBuilder::new()
        .push_safe(title)
        .build();
    let title = match meta.url.as_deref() {
        Some(url) if url.len() <= 150 && !title.contains(['[', ']']) => {
            format!("[{title}](<{url}>)")
        }
        _ => title,
    };
    let duration = meta.duration.map_or_else(
        || "?".to_string(),
        |duration| {
            let seconds = duration.as_secs();
            format!("{}:{:02}", seconds / 60, seconds % 60)
        },
    );
    format!("{title} • `{duration}` • <@{}>", meta.requester)
}

fn remove_queued_song(
    queue: &TrackQueue,
    number: usize,
    requester: &str,
    is_dj: bool,
) -> Result<TrackHandle, &'static str> {
    if number == 0 {
        return Err("Masukkan nomor lagu dari `/queue`.");
    }
    // Songbird can advance the queue during playback, so check and remove under its queue lock.
    let removed = queue.modify_queue(|tracks| {
        let track = tracks
            .get(number)
            .ok_or("Nomor lagu tidak ada di antrean saat ini.")?;
        if !is_dj && track.data::<MusicTrackMeta>().requester != requester {
            return Err("Hanya peminta lagu atau anggota dengan role DJ yang bisa menghapusnya.");
        }
        Ok(tracks
            .remove(number)
            .expect("track checked under queue lock")
            .handle())
    })?;
    let _ = removed.stop();
    Ok(removed)
}

pub fn may_clear_queue<S: AsRef<str>>(
    requesters: &[S],
    requester: &str,
    can_clear_all: bool,
) -> bool {
    can_clear_all || requesters.iter().all(|name| name.as_ref() == requester)
}

fn clear_queued_songs(
    queue: &TrackQueue,
    requester: &str,
    can_clear_all: bool,
) -> Result<usize, &'static str> {
    // Songbird can advance the queue during playback, so mutate under its queue lock.
    // Index 0 is the currently playing track and must keep playing.
    queue.modify_queue(|tracks| {
        if tracks.len() <= 1 {
            return Err("Antrean lagu kosong.");
        }
        let requesters = tracks
            .iter()
            .skip(1)
            .map(|track| track.data::<MusicTrackMeta>().requester.clone())
            .collect::<Vec<_>>();
        if !may_clear_queue(&requesters, requester, can_clear_all) {
            return Err("Hanya pemilik semua lagu di antrean, anggota role DJ, atau admin yang bisa mengosongkan antrean.");
        }
        let removed = tracks.split_off(1);
        let count = removed.len();
        for track in removed {
            let _ = track.handle().stop();
        }
        Ok(count)
    })
}

fn response_message(content: impl Into<String>, ephemeral: bool) -> CreateInteractionResponse {
    CreateInteractionResponse::Message(
        CreateInteractionResponseMessage::new()
            .content(content)
            .ephemeral(ephemeral),
    )
}

fn response_embed(
    title: &str,
    description: &str,
    color: u32,
    ephemeral: bool,
) -> CreateInteractionResponse {
    CreateInteractionResponse::Message(
        CreateInteractionResponseMessage::new()
            .embed(embed(title, description, color))
            .ephemeral(ephemeral),
    )
}

fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{} Bytes", bytes);
    }
    let units = ["KB", "MB", "GB"];
    let mut size = bytes as f64;
    let mut unit = "Bytes";
    for next in units {
        if size < 1024.0 {
            break;
        }
        size /= 1024.0;
        unit = next;
    }
    format!("{:.2} {}", size, unit)
}

fn voice_duration(seconds: i64) -> String {
    let hours = seconds / 3600;
    let minutes = (seconds % 3600) / 60;
    if hours > 0 {
        format!("{}h {}m", hours, minutes)
    } else {
        format!("{}m", minutes)
    }
}

impl Handler {
    async fn respond(
        &self,
        ctx: &Context,
        command: &CommandInteraction,
        content: impl Into<String>,
        ephemeral: bool,
    ) -> Result<()> {
        command
            .create_response(&ctx.http, response_message(content, ephemeral))
            .await?;
        Ok(())
    }

    async fn respond_embed(
        &self,
        ctx: &Context,
        command: &CommandInteraction,
        title: &str,
        description: &str,
        color: u32,
        ephemeral: bool,
    ) -> Result<()> {
        command
            .create_response(
                &ctx.http,
                response_embed(title, description, color, ephemeral),
            )
            .await?;
        Ok(())
    }

    fn ai_model(&self, guild_id: Option<GuildId>) -> &'static str {
        crate::ai::model_for_logic(&self.logic_for(guild_id))
    }

    fn logic_for(&self, guild_id: Option<GuildId>) -> String {
        let guild = guild_id.map(|id| id.to_string()).unwrap_or_default();
        self.storage
            .guild_logic(&guild)
            .unwrap_or_else(|_| "flash".to_string())
    }

    fn is_owner(&self, user: UserId) -> bool {
        let owner = self.config.admin_id.as_deref().unwrap_or_default();
        !owner.is_empty() && owner == user.to_string()
    }

    async fn unimplemented(&self, ctx: &Context, command: &CommandInteraction) -> Result<()> {
        self.respond(
            ctx,
            command,
            format!("⚠️ `/{}` belum di-port ke Rust. Core bot, analytics, weather, xbox, AI chat, dan moderation utility sudah aktif.", command.data.name),
            true,
        ).await
    }

    async fn handle_ping(&self, ctx: &Context, command: &CommandInteraction) -> Result<()> {
        self.respond_embed(
            ctx,
            command,
            "🏓 Pong!",
            "Bot Rust aktif dan merespon.",
            0x00ff88,
            false,
        )
        .await
    }

    async fn handle_botinfo(&self, ctx: &Context, command: &CommandInteraction) -> Result<()> {
        let uptime = format_uptime(self.started_at.elapsed().as_millis() as u64);
        let guilds = ctx.cache.guild_count();
        let text = format!(
            "🌐 Servers: `{}`\n⏰ Uptime: `{}`\n🦀 Runtime: `Rust + Serenity {}`\n💾 Storage: `SQLite`",
            guilds,
            uptime,
            env!("CARGO_PKG_VERSION")
        );
        self.respond_embed(ctx, command, "📊 Sayu Bot Info", &text, 0xa200ff, false)
            .await
    }

    async fn handle_clearchat(&self, ctx: &Context, command: &CommandInteraction) -> Result<()> {
        let guild_id = command
            .guild_id
            .ok_or_else(|| anyhow!("command must be used in a guild"))?;
        let deleted = self.storage.clear_chat_history(&guild_id.to_string())?;
        let text = format!(
            "Memori percakapan AI server ini telah dihapus. `{}` entri berhasil dihapus.",
            deleted
        );
        self.respond_embed(
            ctx,
            command,
            "🗑️ Chat History Cleared",
            &text,
            0x00ff88,
            false,
        )
        .await
    }

    async fn handle_auditlog(&self, ctx: &Context, command: &CommandInteraction) -> Result<()> {
        let Some((action, options)) = subcommand(&command.data.options) else {
            return self
                .respond(ctx, command, "❌ Subcommand auditlog tidak valid.", true)
                .await;
        };
        let guild_id = command
            .guild_id
            .ok_or_else(|| anyhow!("command must be used in a guild"))?
            .to_string();

        match action {
            "enable" => {
                let channel =
                    channel_option(options, "channel").ok_or_else(|| anyhow!("missing channel"))?;
                self.storage
                    .set_audit_log_channel(&guild_id, &channel.to_string())?;
                self.respond_embed(
                    ctx,
                    command,
                    "✅ Audit Log Enabled",
                    &format!("Audit logs akan dikirim ke <#{}>.", channel),
                    0x00ff88,
                    false,
                )
                .await
            }
            "disable" => {
                if self.storage.disable_audit_log(&guild_id)? {
                    self.respond_embed(
                        ctx,
                        command,
                        "🛑 Audit Log Disabled",
                        "Audit logging dimatikan.",
                        0xff5555,
                        false,
                    )
                    .await
                } else {
                    self.respond(ctx, command, "❌ Audit log memang sudah tidak aktif.", true)
                        .await
                }
            }
            "status" => {
                let channel = self.storage.get_audit_log_channel(&guild_id)?;
                let text = match channel {
                    Some(channel) => format!("Status: ✅ Enabled\nChannel: <#{}>", channel),
                    None => "Status: ❌ Disabled\nChannel: None".to_string(),
                };
                self.respond_embed(ctx, command, "📋 Audit Log Status", &text, 0xffaa00, true)
                    .await
            }
            _ => {
                self.respond(ctx, command, "❌ Subcommand auditlog tidak dikenal.", true)
                    .await
            }
        }
    }

    async fn handle_weather(&self, ctx: &Context, command: &CommandInteraction) -> Result<()> {
        let Some((action, options)) = subcommand(&command.data.options) else {
            return self
                .respond(ctx, command, "❌ Subcommand weather tidak valid.", true)
                .await;
        };
        let guild_id = command
            .guild_id
            .ok_or_else(|| anyhow!("command must be used in a guild"))?
            .to_string();

        match action {
            "now" => {
                let region =
                    string_option(options, "wilayah").ok_or_else(|| anyhow!("missing wilayah"))?;
                command.defer(&ctx.http).await?;
                let content = match get_weather(region).await {
                    Ok(Some(report)) => format_weather_message(&report),
                    Ok(None) => format!(
                        "❌ Lokasi `{}` tidak ditemukan. Coba nama kota lain.",
                        region
                    ),
                    Err(error) => format!("❌ Gagal mengambil data cuaca: {}", error),
                };
                command
                    .edit_response(&ctx.http, EditInteractionResponse::new().content(content))
                    .await?;
                Ok(())
            }
            "set" => {
                let channel =
                    channel_option(options, "channel").ok_or_else(|| anyhow!("missing channel"))?;
                let region =
                    string_option(options, "wilayah").ok_or_else(|| anyhow!("missing wilayah"))?;
                let hour = integer_option(options, "jam").unwrap_or(6).clamp(0, 23);
                command.defer_ephemeral(&ctx.http).await?;
                let content = match get_coordinates(region).await {
                    Ok(Some(location)) => {
                        self.storage.save_weather_config(
                            &guild_id,
                            &channel.to_string(),
                            &location.name,
                            location.latitude,
                            location.longitude,
                            hour,
                        )?;
                        format!("✅ Laporan cuaca untuk **{}** akan dikirim ke <#{}> setiap hari jam **{}:00**.", location.name, channel, hour)
                    }
                    Ok(None) => format!("❌ Lokasi `{}` tidak ditemukan.", region),
                    Err(error) => format!("❌ Gagal validasi lokasi: {}", error),
                };
                command
                    .edit_response(&ctx.http, EditInteractionResponse::new().content(content))
                    .await?;
                Ok(())
            }
            "stop" => {
                if self.storage.get_weather_config(&guild_id)?.is_none() {
                    return self
                        .respond(
                            ctx,
                            command,
                            "⚠️ Tidak ada update cuaca yang aktif di server ini.",
                            true,
                        )
                        .await;
                }
                self.storage.disable_weather(&guild_id)?;
                self.respond(
                    ctx,
                    command,
                    "✅ Update cuaca harian telah dihentikan.",
                    true,
                )
                .await
            }
            _ => {
                self.respond(ctx, command, "❌ Subcommand weather tidak dikenal.", true)
                    .await
            }
        }
    }

    async fn send_show_list(
        &self,
        ctx: &Context,
        command: &CommandInteraction,
        title: &str,
        color: u32,
        result: Result<Vec<Show>>,
    ) -> Result<()> {
        let response = match result {
            Ok(shows) if !shows.is_empty() => {
                let mut list = embed(title, &format_shows(&shows), color);
                if let Some(image) = shows[0].image.as_deref() {
                    list = list.thumbnail(image);
                }
                EditInteractionResponse::new().embed(list)
            }
            Ok(_) => EditInteractionResponse::new().content("⚠️ Tidak ada data untuk saat ini."),
            Err(error) => EditInteractionResponse::new()
                .content(format!("❌ Gagal mengambil data: {}", error)),
        };
        command.edit_response(&ctx.http, response).await?;
        Ok(())
    }

    async fn handle_anime(&self, ctx: &Context, command: &CommandInteraction) -> Result<()> {
        let Some((action, options)) = subcommand(&command.data.options) else {
            return self
                .respond(ctx, command, "❌ Subcommand anime tidak valid.", true)
                .await;
        };
        command.defer(&ctx.http).await?;
        if action == "ongoing" {
            return self
                .send_show_list(
                    ctx,
                    command,
                    "📺 Anime Ongoing Populer (AniList)",
                    0x02a9ff,
                    fetch_ongoing_anime().await,
                )
                .await;
        }
        let category = string_option(options, "kategori").unwrap_or("waifu");
        let response = match fetch_anime_image(category).await {
            Ok(image) => {
                let mut photo = CreateEmbed::new()
                    .title(format!("🌸 {}", category))
                    .image(&image.url)
                    .colour(0xff77aa);
                if let Some(artist) = image.artist {
                    photo = photo.description(match image.source {
                        Some(source) => format!("🎨 [{}]({})", artist, source),
                        None => format!("🎨 {}", artist),
                    });
                }
                EditInteractionResponse::new().embed(photo)
            }
            Err(error) => EditInteractionResponse::new()
                .content(format!("❌ Gagal mengambil foto: {}", error)),
        };
        command.edit_response(&ctx.http, response).await?;
        Ok(())
    }

    async fn handle_dracin(&self, ctx: &Context, command: &CommandInteraction) -> Result<()> {
        let Some(key) = self.config.tmdb_key.as_deref() else {
            return self
                .respond(
                    ctx,
                    command,
                    "⚠️ `TMDB_API_KEY` belum diatur di .env.",
                    true,
                )
                .await;
        };
        command.defer(&ctx.http).await?;
        self.send_show_list(
            ctx,
            command,
            "🎬 Dracin Populer (TMDB)",
            0xe50914,
            fetch_dracin(key).await,
        )
        .await
    }

    async fn handle_xbox(&self, ctx: &Context, command: &CommandInteraction) -> Result<()> {
        let Some((action, options)) = subcommand(&command.data.options) else {
            return self
                .respond(ctx, command, "❌ Subcommand xbox tidak valid.", true)
                .await;
        };
        let guild_id = command
            .guild_id
            .ok_or_else(|| anyhow!("command must be used in a guild"))?
            .to_string();

        match action {
            "set" => {
                let channel =
                    channel_option(options, "channel").ok_or_else(|| anyhow!("missing channel"))?;
                let role = role_option(options, "role");
                let deals = bool_option(options, "deals").unwrap_or(true);
                let free = bool_option(options, "free").unwrap_or(true);
                let gamepass = bool_option(options, "gamepass").unwrap_or(true);
                if !deals && !free && !gamepass {
                    return self
                        .respond(ctx, command, "❌ Minimal pilih satu tipe notifikasi.", true)
                        .await;
                }
                self.storage.save_xbox_config(
                    &guild_id,
                    &channel.to_string(),
                    role.map(|id| id.to_string()).as_deref(),
                    deals,
                    free,
                    gamepass,
                )?;
                self.respond_embed(
                    ctx,
                    command,
                    "✅ Xbox Notifications Configured",
                    &format!("Notifikasi Xbox aktif di <#{}>.", channel),
                    0x107c10,
                    false,
                )
                .await
            }
            "stop" => {
                if self.storage.get_xbox_config(&guild_id)?.is_none() {
                    return self
                        .respond(
                            ctx,
                            command,
                            "⚠️ Tidak ada notifikasi Xbox yang aktif di server ini.",
                            true,
                        )
                        .await;
                }
                self.storage.disable_xbox(&guild_id)?;
                self.respond(
                    ctx,
                    command,
                    "✅ Notifikasi Xbox telah dihentikan untuk server ini.",
                    true,
                )
                .await
            }
            "status" => {
                let Some(config) = self.storage.get_xbox_config(&guild_id)? else {
                    return self
                        .respond(
                            ctx,
                            command,
                            "⚠️ Tidak ada notifikasi Xbox yang aktif di server ini.",
                            true,
                        )
                        .await;
                };
                let text = format!(
                    "Channel: <#{}>\nRole: {}\nDeals: {}\nFree: {}\nGame Pass: {}",
                    config.channel_id,
                    config
                        .role_id
                        .map(|id| format!("<@&{}>", id))
                        .unwrap_or_else(|| "None".to_string()),
                    if config.enable_deals { "✅" } else { "❌" },
                    if config.enable_free { "✅" } else { "❌" },
                    if config.enable_gamepass { "✅" } else { "❌" },
                );
                self.respond_embed(
                    ctx,
                    command,
                    "🎮 Xbox Notification Status",
                    &text,
                    0x107c10,
                    true,
                )
                .await
            }
            "now" => {
                let kind = string_option(options, "type").unwrap_or("deals");
                command.defer(&ctx.http).await?;
                let content = match kind {
                    "free" => fetch_free_games().await.map(|games| {
                        format!("🆓 **Xbox Free Play Days**\n{}", format_free(&games))
                    }),
                    "gamepass" => fetch_gamepass().await.map(|(new_games, leaving)| {
                        format!(
                            "🎯 **Xbox Game Pass Update**\n{}",
                            format_gamepass(&new_games, &leaving)
                        )
                    }),
                    _ => fetch_deals()
                        .await
                        .map(|games| format!("🎮 **Xbox Deals**\n{}", format_deals(&games))),
                }
                .unwrap_or_else(|error| format!("❌ Gagal mengambil data Xbox: {}", error));
                command
                    .edit_response(&ctx.http, EditInteractionResponse::new().content(content))
                    .await?;
                Ok(())
            }
            _ => {
                self.respond(ctx, command, "❌ Subcommand xbox tidak dikenal.", true)
                    .await
            }
        }
    }

    async fn handle_analytics(&self, ctx: &Context, command: &CommandInteraction) -> Result<()> {
        let Some((action, options)) = subcommand(&command.data.options) else {
            return self
                .respond(ctx, command, "❌ Subcommand analytics tidak valid.", true)
                .await;
        };
        let guild_id = command
            .guild_id
            .ok_or_else(|| anyhow!("command must be used in a guild"))?
            .to_string();

        if !Self::may_run_analytics(command, action) {
            return self
                .respond(ctx, command, "❌ Kamu tidak punya izin untuk ini.", true)
                .await;
        }

        match action {
            "seed" | "clear" | "preview" => {
                let guild = command
                    .guild_id
                    .ok_or_else(|| anyhow!("command must be used in a guild"))?;
                self.handle_analytics_test(ctx, command, guild, action, options)
                    .await
            }
            "setup" => {
                let channel =
                    channel_option(options, "channel").ok_or_else(|| anyhow!("missing channel"))?;
                let day = integer_option(options, "hari").unwrap_or(0).clamp(0, 6);
                let hour = integer_option(options, "jam").unwrap_or(9).clamp(0, 23);
                self.storage
                    .save_analytics_config(&guild_id, &channel.to_string(), day, hour)?;
                self.respond_embed(
                    ctx,
                    command,
                    "✅ Analytics Setup Complete",
                    &format!(
                        "Weekly report akan dikirim ke <#{}> pada hari `{}` jam `{}`:00.",
                        channel, day, hour
                    ),
                    0x00a8ff,
                    false,
                )
                .await
            }
            "stats" => {
                let stats = self
                    .storage
                    .get_user_stats(&guild_id, &command.user.id.to_string())?;
                let text = format!(
                    "💬 Messages: `{}`\n🎙️ Voice Time: `{}`",
                    stats.messages,
                    voice_duration(stats.voice_seconds)
                );
                self.respond_embed(ctx, command, "📊 Stats Minggu Ini", &text, 0x00a8ff, false)
                    .await
            }
            "leaderboard" => {
                let rows = self.storage.weekly_leaderboard(&guild_id)?;
                if rows.is_empty() {
                    return self
                        .respond_embed(
                            ctx,
                            command,
                            "🏆 Leaderboard Minggu Ini",
                            "Belum ada data minggu ini.",
                            0xffaa00,
                            false,
                        )
                        .await;
                }
                let medals = ["🥇", "🥈", "🥉", "4️⃣", "5️⃣", "6️⃣", "7️⃣", "8️⃣", "9️⃣", "🔟"];
                let text = rows
                    .iter()
                    .enumerate()
                    .map(|(index, row)| {
                        format!(
                            "{} <@{}> • {} msg • {}",
                            medals[index],
                            row.user_id,
                            row.messages,
                            voice_duration(row.voice_seconds)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                self.respond_embed(
                    ctx,
                    command,
                    "🏆 Leaderboard Minggu Ini",
                    &text,
                    0x00a8ff,
                    false,
                )
                .await
            }
            "report" => {
                command.defer(&ctx.http).await?;
                let embed = crate::report::build_weekly_report(
                    &self.storage,
                    self.config.mimo_key.as_deref(),
                    &guild_id,
                )
                .await?;
                command
                    .edit_response(&ctx.http, EditInteractionResponse::new().embed(embed))
                    .await?;
                Ok(())
            }
            "stop" => {
                self.storage.disable_analytics(&guild_id)?;
                self.respond(ctx, command, "✅ Weekly report telah dihentikan.", true)
                    .await
            }
            _ => self.unimplemented(ctx, command).await,
        }
    }

    async fn try_embedez_tiktok(&self, url: &str) -> Result<Option<String>> {
        let Some(key) = self.config.embedez_key.as_deref() else {
            return Ok(None);
        };
        let data: serde_json::Value = reqwest::Client::new()
            .get("https://embedez.com/api/v1/providers/combined")
            .query(&[("q", url)])
            .bearer_auth(key)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        if !data
            .get("success")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false)
        {
            anyhow::bail!("EmbedEZ API failed");
        }
        let Some(embed_link) = data
            .pointer("/data/content/link")
            .and_then(serde_json::Value::as_str)
        else {
            anyhow::bail!("EmbedEZ response did not include an embed link");
        };
        let embed_link = embed_link
            .replace("https://www.tiktok.com", "https://d.tiktokez.com")
            .replace("https://tiktok.com", "https://d.tiktokez.com")
            .replace("https://vm.tiktok.com", "https://d.tiktokez.com");
        let title = data
            .pointer("/data/content/title")
            .or_else(|| data.pointer("/data/content/description"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();
        let username = data
            .pointer("/data/user/displayName")
            .or_else(|| data.pointer("/data/user/name"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or("Unknown");
        let views = data
            .pointer("/data/content/statistics/views")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or_default();
        let likes = data
            .pointer("/data/content/statistics/likes")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or_default();
        let truncated = title.chars().take(150).collect::<String>();
        Ok(Some(format!(
            "{}\n\n**@{}**\n{}\n-# 👁 {} • ❤️ {}\n\n🔗 [Original]({})",
            embed_link, username, truncated, views, likes, url
        )))
    }

    async fn handle_download(&self, ctx: &Context, command: &CommandInteraction) -> Result<()> {
        let url =
            string_option(&command.data.options, "url").ok_or_else(|| anyhow!("missing url"))?;
        let audio_only = bool_option(&command.data.options, "audio").unwrap_or(false);
        command.defer(&ctx.http).await?;

        if url.contains("tiktok.com") && !audio_only {
            match self.try_embedez_tiktok(url).await {
                Ok(Some(content)) => {
                    command
                        .edit_response(&ctx.http, EditInteractionResponse::new().content(content))
                        .await?;
                    return Ok(());
                }
                Ok(None) => {}
                Err(error) => {
                    tracing::warn!(error = %error, "EmbedEZ TikTok lookup failed; falling back to yt-dlp")
                }
            }
        }

        let temp_dir = std::env::temp_dir();
        let prefix = format!("sayu-dl-{}-{}", std::process::id(), command.id.get());
        let output_template = temp_dir.join(format!("{}.%(ext)s", prefix));
        let output_template = output_template.to_string_lossy().to_string();

        let mut info_command = tokio::process::Command::new("yt-dlp");
        info_command
            .arg("--dump-json")
            .arg("--no-playlist")
            .arg(url);
        let info = match tokio::time::timeout(Duration::from_secs(30), info_command.output()).await
        {
            Ok(Ok(output)) if output.status.success() => {
                serde_json::from_slice::<serde_json::Value>(&output.stdout).ok()
            }
            _ => None,
        };

        let mut download = tokio::process::Command::new("yt-dlp");
        if audio_only {
            download.args(["-x", "--audio-format", "mp3", "--max-filesize", "8M"]);
        } else {
            download.args([
                "-f",
                "bestvideo[filesize<8M]+bestaudio/best[filesize<8M]/best",
                "--merge-output-format",
                "mp4",
            ]);
        }
        download.args(["-o", &output_template, "--no-playlist", url]);
        let output = tokio::time::timeout(Duration::from_secs(120), download.output()).await??;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            command
                .edit_response(
                    &ctx.http,
                    EditInteractionResponse::new().content(format!(
                        "❌ Download gagal: {}",
                        stderr.chars().take(500).collect::<String>()
                    )),
                )
                .await?;
            return Ok(());
        }

        let mut downloaded = None;
        let mut entries = tokio::fs::read_dir(&temp_dir).await?;
        while let Some(entry) = entries.next_entry().await? {
            if entry.file_name().to_string_lossy().starts_with(&prefix) {
                downloaded = Some(entry.path());
                break;
            }
        }
        let Some(path) = downloaded else {
            command
                .edit_response(
                    &ctx.http,
                    EditInteractionResponse::new()
                        .content("❌ Download gagal - file tidak ditemukan."),
                )
                .await?;
            return Ok(());
        };

        let size = tokio::fs::metadata(&path).await?.len();
        if size > 8 * 1024 * 1024 {
            let _ = tokio::fs::remove_file(&path).await;
            command
                .edit_response(
                    &ctx.http,
                    EditInteractionResponse::new().content(format!(
                        "❌ File terlalu besar ({:.1}MB). Max 8MB untuk upload Discord.",
                        size as f64 / 1024.0 / 1024.0
                    )),
                )
                .await?;
            return Ok(());
        }

        let caption = info
            .as_ref()
            .and_then(|info| info.get("title").or_else(|| info.get("description")))
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();
        let platform = info
            .as_ref()
            .and_then(|info| info.get("extractor"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or("unknown");
        let description = if caption.is_empty() {
            format!("🔗 [Source]({})", url)
        } else {
            format!(
                "{}\n\n🔗 [Source]({})",
                caption.chars().take(200).collect::<String>(),
                url
            )
        };
        let file_name = if audio_only { "audio.mp3" } else { "video.mp4" };
        let bytes = tokio::fs::read(&path).await?;
        let attachment = CreateAttachment::bytes(bytes, file_name);
        let response_embed = CreateEmbed::new()
            .title(format!("📥 {}", platform))
            .description(description)
            .colour(0xa200ff)
            .footer(serenity::builder::CreateEmbedFooter::new(format!(
                "{:.1}MB",
                size as f64 / 1024.0 / 1024.0
            )));
        command
            .edit_response(
                &ctx.http,
                EditInteractionResponse::new()
                    .embed(response_embed)
                    .new_attachment(attachment),
            )
            .await?;
        let _ = tokio::fs::remove_file(&path).await;
        Ok(())
    }

    fn create_database_backup(&self) -> Result<std::path::PathBuf> {
        use std::io::Write;

        let backup_dir = self.storage.data_dir().join("backups");
        std::fs::create_dir_all(&backup_dir)?;
        let filename = format!(
            "backup-{}.zip",
            chrono::Local::now().format("%Y%m%d-%H%M%S")
        );
        let backup_path = backup_dir.join(&filename);
        let file = std::fs::File::create(&backup_path)?;
        let mut zip = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);

        for entry in std::fs::read_dir(self.storage.data_dir())? {
            let path = entry?.path();
            if !path.is_file() {
                continue;
            }
            let extension = path
                .extension()
                .and_then(|value| value.to_str())
                .unwrap_or_default();
            if extension != "db" && extension != "json" {
                continue;
            }
            let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
                continue;
            };
            zip.start_file(name, options)?;
            zip.write_all(&std::fs::read(&path)?)?;
        }
        zip.finish()?;
        Ok(backup_path)
    }

    async fn handle_dbbackup(&self, ctx: &Context, command: &CommandInteraction) -> Result<()> {
        let owner = self.config.admin_id.as_deref().unwrap_or_default();
        if owner.is_empty() || owner != command.user.id.to_string() {
            return self
                .respond_embed(
                    ctx,
                    command,
                    "🔒 Access Denied",
                    "Command ini hanya bisa diakses oleh Bot Owner.",
                    0xff0000,
                    true,
                )
                .await;
        }
        let Some((action, _options)) = subcommand(&command.data.options) else {
            return self
                .respond(ctx, command, "❌ Subcommand dbbackup tidak valid.", true)
                .await;
        };
        command.defer_ephemeral(&ctx.http).await?;

        match action {
            "stats" => {
                let mut total_size = 0_u64;
                let mut files = Vec::new();
                for entry in std::fs::read_dir(self.storage.data_dir())? {
                    let path = entry?.path();
                    if !path.is_file() {
                        continue;
                    }
                    let extension = path
                        .extension()
                        .and_then(|value| value.to_str())
                        .unwrap_or_default();
                    if extension != "db" && extension != "json" {
                        continue;
                    }
                    let size = path.metadata()?.len();
                    total_size += size;
                    files.push(format!(
                        "`{}` - {}",
                        path.file_name()
                            .and_then(|value| value.to_str())
                            .unwrap_or("unknown"),
                        format_bytes(size)
                    ));
                }
                files.sort();
                let text = format!(
                    "🌐 Guilds: `{}`\n💬 Messages: `{}`\n🎙️ Voice Sessions: `{}`\n💾 Total Size: `{}`\n\n📁 **Database Files**\n{}",
                    self.storage.analytics_guild_count()?,
                    self.storage.message_count()?,
                    self.storage.completed_voice_sessions()?,
                    format_bytes(total_size),
                    if files.is_empty() { "No database files".to_string() } else { files.join("\n") },
                );
                command
                    .edit_response(
                        &ctx.http,
                        EditInteractionResponse::new().embed(embed(
                            "📊 Database Statistics",
                            &text,
                            0xa200ff,
                        )),
                    )
                    .await?;
            }
            "download" => {
                command
                    .edit_response(
                        &ctx.http,
                        EditInteractionResponse::new().content("📦 Creating backup..."),
                    )
                    .await?;
                let path = self.create_database_backup()?;
                let size = path.metadata()?.len();
                if size > 25 * 1024 * 1024 {
                    command.edit_response(&ctx.http, EditInteractionResponse::new().content(format!("❌ Backup file too large ({}). Maximum is 25MB.\n\nBackup saved at: `{}`", format_bytes(size), path.display()))).await?;
                    return Ok(());
                }
                let attachment = CreateAttachment::path(&path).await?;
                let file_name = path
                    .file_name()
                    .and_then(|value| value.to_str())
                    .unwrap_or("backup.zip")
                    .to_string();
                let response_embed = embed("✅ Database Backup Complete", &format!("📁 File: `{}`\n💾 Size: `{}`\n\nBackup includes all `.db` and `.json` files from data directory.", file_name, format_bytes(size)), 0x00ff00);
                command
                    .edit_response(
                        &ctx.http,
                        EditInteractionResponse::new()
                            .embed(response_embed)
                            .new_attachment(attachment),
                    )
                    .await?;
            }
            "list" => {
                let backup_dir = self.storage.data_dir().join("backups");
                let mut backups = Vec::new();
                if backup_dir.exists() {
                    for entry in std::fs::read_dir(&backup_dir)? {
                        let path = entry?.path();
                        if path.extension().and_then(|value| value.to_str()) != Some("zip") {
                            continue;
                        }
                        let metadata = path.metadata()?;
                        let modified = metadata
                            .modified()
                            .ok()
                            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                            .map(|duration| duration.as_secs())
                            .unwrap_or_default();
                        backups.push((
                            modified,
                            path.file_name()
                                .and_then(|value| value.to_str())
                                .unwrap_or("unknown")
                                .to_string(),
                            metadata.len(),
                        ));
                    }
                }
                backups.sort_by_key(|(modified, _, _)| std::cmp::Reverse(*modified));
                let text = if backups.is_empty() {
                    "📁 No backups found. Use `/dbbackup download` to create one.".to_string()
                } else {
                    backups
                        .iter()
                        .take(10)
                        .enumerate()
                        .map(|(index, (_, name, size))| {
                            format!("{}. `{}` - {}", index + 1, name, format_bytes(*size))
                        })
                        .collect::<Vec<_>>()
                        .join("\n")
                };
                command
                    .edit_response(
                        &ctx.http,
                        EditInteractionResponse::new().embed(embed(
                            "📦 Available Backups",
                            &text,
                            0xa200ff,
                        )),
                    )
                    .await?;
            }
            _ => {
                command
                    .edit_response(
                        &ctx.http,
                        EditInteractionResponse::new()
                            .content("❌ Subcommand dbbackup tidak dikenal."),
                    )
                    .await?;
            }
        }
        Ok(())
    }

    async fn handle_send(&self, ctx: &Context, command: &CommandInteraction) -> Result<()> {
        let channel = channel_option(&command.data.options, "channel")
            .ok_or_else(|| anyhow!("missing channel"))?;
        let message = string_option(&command.data.options, "pesan");
        let attachment = match option_value(&command.data.options, "gambar") {
            Some(CommandDataOptionValue::Attachment(id)) => {
                command.data.resolved.attachments.get(id)
            }
            _ => None,
        };
        if message.is_none() && attachment.is_none() {
            return self
                .respond(
                    ctx,
                    command,
                    "❌ Harus ada pesan atau gambar yang dikirim!",
                    true,
                )
                .await;
        }

        let mut outgoing = CreateMessage::new();
        if let Some(message) = message {
            outgoing = outgoing.content(message);
        }
        if let Some(attachment) = attachment {
            let file = CreateAttachment::url(&ctx.http, &attachment.url).await?;
            outgoing = outgoing.add_file(file);
        }
        channel.send_message(&ctx.http, outgoing).await?;
        self.respond(
            ctx,
            command,
            format!("✅ Pesan berhasil dikirim ke <#{}>.", channel),
            true,
        )
        .await
    }

    async fn handle_role(
        &self,
        ctx: &Context,
        command: &CommandInteraction,
        add: bool,
    ) -> Result<()> {
        let user = user_option(&command.data.options, "target")
            .ok_or_else(|| anyhow!("missing target"))?;
        let role =
            role_option(&command.data.options, "role").ok_or_else(|| anyhow!("missing role"))?;
        let guild_id = command
            .guild_id
            .ok_or_else(|| anyhow!("command must be used in a guild"))?;
        let member = guild_id.member(&ctx.http, user).await?;
        if add {
            member.add_role(&ctx.http, role).await?;
            self.respond(
                ctx,
                command,
                format!("✅ Berhasil memberikan role <@&{}> ke <@{}>.", role, user),
                true,
            )
            .await
        } else {
            member.remove_role(&ctx.http, role).await?;
            self.respond(
                ctx,
                command,
                format!("✅ Berhasil menghapus role <@&{}> dari <@{}>.", role, user),
                true,
            )
            .await
        }
    }

    async fn handle_context_siapo(
        &self,
        ctx: &Context,
        command: &CommandInteraction,
    ) -> Result<()> {
        command.defer_ephemeral(&ctx.http).await?;
        let Some(ResolvedTarget::Message(message)) = command.data.target() else {
            command
                .edit_response(
                    &ctx.http,
                    EditInteractionResponse::new().content("❌ Target message tidak ditemukan."),
                )
                .await?;
            return Ok(());
        };
        let path = crate::voice::asset_path("siapo.png")
            .ok_or_else(|| anyhow!("siapo.png asset is missing"))?;
        let file = CreateAttachment::path(&path).await?;
        message
            .channel_id
            .send_message(
                &ctx.http,
                CreateMessage::new()
                    .add_file(file)
                    .reference_message(message),
            )
            .await?;
        command
            .edit_response(
                &ctx.http,
                EditInteractionResponse::new().content("✅ Siapo sent!"),
            )
            .await?;
        Ok(())
    }

    async fn handle_reply_context(
        &self,
        ctx: &Context,
        command: &CommandInteraction,
    ) -> Result<()> {
        let Some(ResolvedTarget::Message(message)) = command.data.target() else {
            return self
                .respond(ctx, command, "❌ Target message tidak ditemukan.", true)
                .await;
        };
        let input = serenity::builder::CreateInputText::new(
            serenity::model::application::InputTextStyle::Paragraph,
            "Pesan Reply",
            "reply_content",
        )
        .placeholder("Ketik pesan untuk reply... (bisa @mention atau #channel)")
        .max_length(2000);
        let modal = serenity::builder::CreateModal::new(
            format!("reply_modal_{}_{}", message.channel_id, message.id),
            "Reply as Bot",
        )
        .components(vec![serenity::builder::CreateActionRow::InputText(input)]);
        command
            .create_response(&ctx.http, CreateInteractionResponse::Modal(modal))
            .await?;
        Ok(())
    }

    async fn handle_reply_modal(
        &self,
        ctx: &Context,
        modal: &serenity::model::application::ModalInteraction,
    ) -> Result<()> {
        let Some(ids) = modal.data.custom_id.strip_prefix("reply_modal_") else {
            return Ok(());
        };
        let mut parts = ids.split('_');
        let channel = parts
            .next()
            .and_then(|id| id.parse::<u64>().ok())
            .map(ChannelId::new)
            .ok_or_else(|| anyhow!("invalid reply modal channel id"))?;
        let target_message = parts
            .next()
            .and_then(|id| id.parse::<u64>().ok())
            .map(serenity::model::id::MessageId::new)
            .ok_or_else(|| anyhow!("invalid reply modal message id"))?;
        let content = modal
            .data
            .components
            .iter()
            .flat_map(|row| row.components.iter())
            .find_map(|component| match component {
                serenity::model::application::ActionRowComponent::InputText(input)
                    if input.custom_id == "reply_content" =>
                {
                    input.value.clone()
                }
                _ => None,
            })
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| anyhow!("reply content is empty"))?;
        channel
            .send_message(
                &ctx.http,
                CreateMessage::new()
                    .content(content)
                    .reference_message((channel, target_message)),
            )
            .await?;
        modal
            .create_response(&ctx.http, response_message("✅ Reply sent!", true))
            .await?;
        Ok(())
    }

    async fn play_voice_file(
        &self,
        ctx: &Context,
        guild_id: GuildId,
        path: std::path::PathBuf,
        cleanup_seconds: u64,
    ) -> Result<()> {
        let manager = songbird::get(ctx)
            .await
            .ok_or_else(|| anyhow!("voice manager is not registered"))?;
        let call = manager
            .get(guild_id)
            .ok_or_else(|| anyhow!("bot is not connected to voice"))?;
        {
            let mut handler = call.lock().await;
            handler.play_input(songbird::input::File::new(path.clone()).into());
        }
        if path.starts_with(std::env::temp_dir()) {
            tokio::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_secs(cleanup_seconds)).await;
                let _ = tokio::fs::remove_file(path).await;
            });
        }
        Ok(())
    }

    async fn generate_guild_tts(
        &self,
        guild_id: GuildId,
        text: &str,
    ) -> Result<std::path::PathBuf> {
        let key = self.storage.get_voice_key(&guild_id.to_string())?;
        crate::voice::generate_tts(
            text,
            crate::voice::voice_info(&key),
            &self.config.edge_tts_url,
        )
        .await
    }

    async fn handle_say(&self, ctx: &Context, command: &CommandInteraction) -> Result<()> {
        let guild_id = command
            .guild_id
            .ok_or_else(|| anyhow!("command must be used in a guild"))?;
        let text = string_option(&command.data.options, "pesan")
            .ok_or_else(|| anyhow!("missing pesan"))?;
        let manager = songbird::get(ctx)
            .await
            .ok_or_else(|| anyhow!("voice manager is not registered"))?;
        if manager.get(guild_id).is_none() {
            return self
                .respond(
                    ctx,
                    command,
                    "❌ Bot harus berada di voice channel terlebih dahulu! Gunakan `/join` dulu.",
                    true,
                )
                .await;
        }
        command.defer_ephemeral(&ctx.http).await?;
        let content = match self.generate_guild_tts(guild_id, text).await {
            Ok(file) => match self.play_voice_file(ctx, guild_id, file, 20).await {
                Ok(()) => format!("🔊 Bot: \"{}\"", text),
                Err(error) => format!("❌ Gagal memutar TTS: {}", error),
            },
            Err(error) => format!("❌ Gagal memproses TTS: {}", error),
        };
        command
            .edit_response(&ctx.http, EditInteractionResponse::new().content(content))
            .await?;
        Ok(())
    }

    async fn handle_changevoice(&self, ctx: &Context, command: &CommandInteraction) -> Result<()> {
        let guild_id = command
            .guild_id
            .ok_or_else(|| anyhow!("command must be used in a guild"))?;
        let current = crate::voice::voice_info(&self.storage.get_voice_key(&guild_id.to_string())?);
        let options = crate::voice::VOICES
            .iter()
            .map(|voice| {
                serenity::builder::CreateSelectMenuOption::new(
                    format!("{} {} ({})", voice.emoji, voice.name, voice.description),
                    voice.key,
                )
                .default_selection(voice.key == current.key)
            })
            .collect::<Vec<_>>();
        let menu = serenity::builder::CreateSelectMenu::new(
            "voice_select",
            serenity::builder::CreateSelectMenuKind::String { options },
        )
        .placeholder("Pilih suara...");
        let row = serenity::builder::CreateActionRow::SelectMenu(menu);
        let response = CreateInteractionResponseMessage::new()
            .content(format!(
                "🎙️ **Pilih Suara TTS**\nSuara saat ini: {} **{}**",
                current.emoji, current.name
            ))
            .components(vec![row])
            .ephemeral(true);
        command
            .create_response(&ctx.http, CreateInteractionResponse::Message(response))
            .await?;
        Ok(())
    }

    async fn handle_voice_select(
        &self,
        ctx: &Context,
        interaction: &ComponentInteraction,
        selected: &str,
    ) -> Result<()> {
        let guild_id = interaction
            .guild_id
            .ok_or_else(|| anyhow!("select must be used in a guild"))?;
        let voice = crate::voice::voice_info(selected);
        self.storage
            .set_voice_key(&guild_id.to_string(), voice.key)?;
        interaction
            .create_response(
                &ctx.http,
                CreateInteractionResponse::UpdateMessage(
                    CreateInteractionResponseMessage::new()
                        .content(format!(
                            "✅ Suara TTS berhasil diubah menjadi {} **{}** ({})!",
                            voice.emoji, voice.name, voice.description
                        ))
                        .components(vec![]),
                ),
            )
            .await?;
        Ok(())
    }

    async fn handle_voicewelcome(&self, ctx: &Context, command: &CommandInteraction) -> Result<()> {
        let guild_id = command
            .guild_id
            .ok_or_else(|| anyhow!("command must be used in a guild"))?;
        let enabled =
            string_option(&command.data.options, "status").unwrap_or("disable") == "enable";
        self.storage
            .set_bot_welcome(&guild_id.to_string(), enabled)?;
        self.respond(
            ctx,
            command,
            format!(
                "✅ Bot Voice Welcome berhasil **{}**.\nBot akan {} saat join voice channel.",
                if enabled { "diaktifkan" } else { "dimatikan" },
                if enabled {
                    "berkata \"Sayu from ngawi is here!\""
                } else {
                    "diam"
                },
            ),
            true,
        )
        .await
    }

    async fn handle_changebell(&self, ctx: &Context, command: &CommandInteraction) -> Result<()> {
        let guild_id = command
            .guild_id
            .ok_or_else(|| anyhow!("command must be used in a guild"))?;
        let file_name = string_option(&command.data.options, "filename")
            .ok_or_else(|| anyhow!("missing filename"))?;
        if crate::voice::asset_path(file_name).is_none() {
            let assets = std::env::var("BOT_ASSETS_PATH").unwrap_or_else(|_| "assets".to_string());
            let files = std::fs::read_dir(&assets)
                .ok()
                .into_iter()
                .flatten()
                .filter_map(|entry| entry.ok())
                .filter_map(|entry| entry.file_name().to_str().map(ToOwned::to_owned))
                .filter(|name| name.ends_with(".mp3"))
                .collect::<Vec<_>>();
            let list = if files.is_empty() {
                "(Tidak ada file MP3 di folder assets)".to_string()
            } else {
                files
                    .iter()
                    .map(|file| format!("• {}", file))
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            return self.respond(ctx, command, format!("❌ File **{}** tidak ditemukan di folder assets!\n\n📂 File MP3 yang tersedia:\n{}", file_name, list), true).await;
        }
        self.storage
            .set_bell_file_name(&guild_id.to_string(), file_name)?;
        self.respond(ctx, command, format!("✅ Bell berhasil diubah menjadi **{}**\n🔔 Bell akan diputar sebelum voice welcome dimulai.", file_name), true).await
    }

    async fn handle_offbell(&self, ctx: &Context, command: &CommandInteraction) -> Result<()> {
        let guild_id = command
            .guild_id
            .ok_or_else(|| anyhow!("command must be used in a guild"))?;
        let enabled = string_option(&command.data.options, "status").unwrap_or("off") == "on";
        self.storage
            .set_bell_enabled(&guild_id.to_string(), enabled)?;
        self.respond(
            ctx,
            command,
            format!(
                "✅ Bell peringatan berhasil **{}**.\n{}",
                if enabled { "diaktifkan" } else { "dimatikan" },
                if enabled {
                    "🔔 Voice welcome akan memainkan bel sebelum TTS."
                } else {
                    "🔇 Voice welcome hanya akan memainkan TTS tanpa bel."
                },
            ),
            true,
        )
        .await
    }

    async fn handle_testbell(&self, ctx: &Context, command: &CommandInteraction) -> Result<()> {
        let guild_id = command
            .guild_id
            .ok_or_else(|| anyhow!("command must be used in a guild"))?;
        let file_name = string_option(&command.data.options, "filename")
            .map(ToOwned::to_owned)
            .unwrap_or(self.storage.get_bell_file_name(&guild_id.to_string())?);
        let Some(path) = crate::voice::asset_path(&file_name) else {
            return self
                .respond(
                    ctx,
                    command,
                    format!("❌ File **{}** tidak ditemukan!", file_name),
                    true,
                )
                .await;
        };
        let manager = songbird::get(ctx)
            .await
            .ok_or_else(|| anyhow!("voice manager is not registered"))?;
        if manager.get(guild_id).is_none() {
            return self
                .respond(
                    ctx,
                    command,
                    "❌ Bot tidak terhubung ke voice channel!",
                    true,
                )
                .await;
        }
        command.defer_ephemeral(&ctx.http).await?;
        self.play_voice_file(ctx, guild_id, path, 1).await?;
        command
            .edit_response(
                &ctx.http,
                EditInteractionResponse::new()
                    .content(format!("✅ Bell **{}** sedang dimainkan!", file_name)),
            )
            .await?;
        Ok(())
    }

    fn mention_ids(text: &str, role: bool) -> Vec<String> {
        text.split_whitespace()
            .filter_map(|token| {
                let token = token.trim_matches(|c| c == ',' || c == '.' || c == '!' || c == '?');
                let prefix = if role {
                    "<@&"
                } else if token.starts_with("<@!") {
                    "<@!"
                } else {
                    "<@"
                };
                let inner = token.strip_prefix(prefix)?.strip_suffix('>')?;
                if inner.chars().all(|c| c.is_ascii_digit()) {
                    Some(inner.to_string())
                } else {
                    None
                }
            })
            .collect()
    }

    async fn handle_voicelock(&self, ctx: &Context, command: &CommandInteraction) -> Result<()> {
        let guild_id = command
            .guild_id
            .ok_or_else(|| anyhow!("command must be used in a guild"))?;
        let channel = channel_option(&command.data.options, "channel")
            .ok_or_else(|| anyhow!("missing channel"))?;
        let action = string_option(&command.data.options, "action")
            .ok_or_else(|| anyhow!("missing action"))?;
        let allowed_text = string_option(&command.data.options, "allowed").unwrap_or_default();
        let users = Self::mention_ids(allowed_text, false);
        let roles = Self::mention_ids(allowed_text, true);
        let guild = guild_id.to_string();
        let channel_string = channel.to_string();

        match action {
            "lock" => {
                self.storage
                    .lock_voice_channel(&guild, &channel_string, &users, &roles)?;
                let allowed = if users.is_empty() && roles.is_empty() {
                    "Tidak ada (semua yang join baru di-block)".to_string()
                } else {
                    users
                        .iter()
                        .map(|id| format!("<@{}>", id))
                        .chain(roles.iter().map(|id| format!("<@&{}>", id)))
                        .collect::<Vec<_>>()
                        .join(", ")
                };
                self.respond_embed(ctx, command, "🔒 Voice Channel Locked", &format!("Member yang sudah ada tetap bisa stay.\nOrang baru yang mencoba join akan di-disconnect otomatis.\n\n🔊 Channel: <#{}>\n✅ Allowed to Join: {}", channel, allowed), 0xff5555, false).await
            }
            "unlock" => {
                if self.storage.unlock_voice_channel(&guild, &channel_string)? {
                    self.respond_embed(
                        ctx,
                        command,
                        "🔓 Voice Channel Unlocked",
                        &format!("<#{}> sekarang bisa diakses semua orang.", channel),
                        0x00ff88,
                        false,
                    )
                    .await
                } else {
                    self.respond(
                        ctx,
                        command,
                        format!("❌ <#{}> tidak sedang di-lock!", channel),
                        true,
                    )
                    .await
                }
            }
            "status" => {
                let Some(info) = self.storage.get_voice_lock(&guild, &channel_string)? else {
                    return self
                        .respond(
                            ctx,
                            command,
                            format!("🔓 <#{}> **tidak di-lock**.", channel),
                            true,
                        )
                        .await;
                };
                let allowed = if info.allowed_users.is_empty() && info.allowed_roles.is_empty() {
                    "Tidak ada (semua di-kick)".to_string()
                } else {
                    info.allowed_users
                        .iter()
                        .map(|id| format!("<@{}>", id))
                        .chain(info.allowed_roles.iter().map(|id| format!("<@&{}>", id)))
                        .collect::<Vec<_>>()
                        .join(", ")
                };
                let text = format!(
                    "🔊 Channel: <#{}>\n⏰ Locked Since: <t:{}:R>\n✅ Allowed: {}",
                    channel,
                    info.locked_at / 1000,
                    allowed
                );
                self.respond_embed(ctx, command, "🔒 Voice Lock Status", &text, 0xffaa00, true)
                    .await
            }
            "add" | "remove" => {
                if users.is_empty() && roles.is_empty() {
                    return self
                        .respond(
                            ctx,
                            command,
                            "❌ Harus mention user/role yang mau diubah!",
                            true,
                        )
                        .await;
                }
                let add = action == "add";
                if !self.storage.update_voice_lock_whitelist(
                    &guild,
                    &channel_string,
                    &users,
                    &roles,
                    add,
                )? {
                    return self
                        .respond(
                            ctx,
                            command,
                            format!("❌ <#{}> tidak sedang di-lock!", channel),
                            true,
                        )
                        .await;
                }
                let changed = users
                    .iter()
                    .map(|id| format!("<@{}>", id))
                    .chain(roles.iter().map(|id| format!("<@&{}>", id)))
                    .collect::<Vec<_>>()
                    .join(", ");
                self.respond_embed(
                    ctx,
                    command,
                    if add {
                        "➕ Added to Whitelist"
                    } else {
                        "➖ Removed from Whitelist"
                    },
                    &format!("🔊 Channel: <#{}>\n✅ Changed: {}", channel, changed),
                    0x00aaff,
                    false,
                )
                .await
            }
            _ => {
                self.respond(ctx, command, "❌ Action voicelock tidak dikenal.", true)
                    .await
            }
        }
    }

    fn sound_path(&self, filename: &str) -> Option<std::path::PathBuf> {
        let uploaded = self.storage.sounds_dir().join(filename);
        if uploaded.exists() {
            Some(uploaded)
        } else {
            crate::voice::asset_path(filename)
        }
    }

    async fn handle_uploadsound(&self, ctx: &Context, command: &CommandInteraction) -> Result<()> {
        let guild_id = command
            .guild_id
            .ok_or_else(|| anyhow!("command must be used in a guild"))?;
        let attachment = match option_value(&command.data.options, "file") {
            Some(CommandDataOptionValue::Attachment(id)) => {
                command.data.resolved.attachments.get(id)
            }
            _ => None,
        }
        .ok_or_else(|| anyhow!("missing file"))?;
        let name =
            string_option(&command.data.options, "name").ok_or_else(|| anyhow!("missing name"))?;
        let description = string_option(&command.data.options, "description").unwrap_or_default();
        let allowed = ["audio/mpeg", "audio/wav", "audio/ogg", "audio/mp3"];
        if !allowed.contains(&attachment.content_type.as_deref().unwrap_or_default())
            || attachment.size > 20 * 1024 * 1024
        {
            return self
                .respond(
                    ctx,
                    command,
                    "❌ Tipe file harus MP3/WAV/OGG dan ukuran max 20MB.",
                    true,
                )
                .await;
        }
        if self.storage.get_sounds(&guild_id.to_string())?.len() >= 50 {
            return self
                .respond(
                    ctx,
                    command,
                    "⚠️ Soundboard hanya mendukung max 50 sounds per server.",
                    true,
                )
                .await;
        }
        command.defer_ephemeral(&ctx.http).await?;
        let extension = attachment.filename.rsplit('.').next().unwrap_or("mp3");
        let safe_name = name
            .split_whitespace()
            .collect::<Vec<_>>()
            .join("_")
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect::<String>();
        let filename = format!(
            "{}_{}.{}",
            safe_name,
            chrono::Utc::now().timestamp_millis(),
            extension
        );
        let bytes = reqwest::get(&attachment.url)
            .await?
            .error_for_status()?
            .bytes()
            .await?;
        std::fs::create_dir_all(self.storage.sounds_dir())?;
        tokio::fs::write(self.storage.sounds_dir().join(&filename), bytes).await?;
        let sound = self.storage.add_sound(
            &guild_id.to_string(),
            &filename,
            name,
            &command.user.id.to_string(),
            description,
        )?;
        let content = format!(
            "✅ Sound berhasil diupload!\n**Nama:** {}\n**File:** `{}`\n**ID:** `{}`",
            sound.name, sound.filename, sound.id
        );
        command
            .edit_response(&ctx.http, EditInteractionResponse::new().content(content))
            .await?;
        Ok(())
    }

    async fn handle_soundboard(&self, ctx: &Context, command: &CommandInteraction) -> Result<()> {
        let guild_id = command
            .guild_id
            .ok_or_else(|| anyhow!("command must be used in a guild"))?;
        let sounds = self.storage.get_sounds(&guild_id.to_string())?;
        let Some((action, _)) = subcommand(&command.data.options) else {
            return self
                .respond(ctx, command, "❌ Subcommand soundboard tidak valid.", true)
                .await;
        };
        if action == "list" {
            if sounds.is_empty() {
                return self.respond_embed(ctx, command, "🎧 Soundboard", "Belum ada sounds yang diupload.\n\nGunakan `/uploadsound` untuk menambah sounds ke soundboard!", 0x3498db, true).await;
            }
            let text = sounds
                .iter()
                .take(25)
                .map(|sound| {
                    format!(
                        "🔊 **{}** — plays: `{}` — {}",
                        sound.name,
                        sound.play_count,
                        if sound.description.is_empty() {
                            "No description"
                        } else {
                            &sound.description
                        }
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");
            return self
                .respond_embed(
                    ctx,
                    command,
                    "🎧 Soundboard - Available Sounds",
                    &text,
                    0xa200ff,
                    true,
                )
                .await;
        }

        if sounds.is_empty() {
            return self
                .respond(
                    ctx,
                    command,
                    "⚠️ Belum ada sounds di soundboard. Gunakan `/uploadsound` dulu.",
                    true,
                )
                .await;
        }
        let user_channel = ctx.cache.guild(guild_id).and_then(|guild| {
            guild
                .voice_states
                .get(&command.user.id)
                .and_then(|state| state.channel_id)
        });
        if user_channel.is_none() {
            return self
                .respond(
                    ctx,
                    command,
                    "❌ Kamu harus berada di voice channel untuk mainkan sound!",
                    true,
                )
                .await;
        }
        let options = sounds
            .iter()
            .take(25)
            .map(|sound| {
                serenity::builder::CreateSelectMenuOption::new(&sound.name, &sound.id).description(
                    format!(
                        "{} plays - {}",
                        sound.play_count,
                        if sound.description.is_empty() {
                            "No desc"
                        } else {
                            &sound.description
                        }
                    )
                    .chars()
                    .take(100)
                    .collect::<String>(),
                )
            })
            .collect::<Vec<_>>();
        let menu = serenity::builder::CreateSelectMenu::new(
            "soundboard_select",
            serenity::builder::CreateSelectMenuKind::String { options },
        )
        .placeholder("Pilih sound untuk dimainkan...");
        command
            .create_response(
                &ctx.http,
                CreateInteractionResponse::Message(
                    CreateInteractionResponseMessage::new()
                        .content("🎧 Pilih sound yang ingin dimainkan:")
                        .components(vec![serenity::builder::CreateActionRow::SelectMenu(menu)])
                        .ephemeral(true),
                ),
            )
            .await?;
        Ok(())
    }

    async fn handle_soundboard_select(
        &self,
        ctx: &Context,
        interaction: &ComponentInteraction,
        sound_id: &str,
    ) -> Result<()> {
        let guild_id = interaction
            .guild_id
            .ok_or_else(|| anyhow!("select must be used in a guild"))?;
        let sounds = self.storage.get_sounds(&guild_id.to_string())?;
        let Some(sound) = sounds.iter().find(|sound| sound.id == sound_id) else {
            interaction
                .create_response(
                    &ctx.http,
                    response_message("❌ Sound tidak ditemukan", true),
                )
                .await?;
            return Ok(());
        };
        let Some(channel) = ctx.cache.guild(guild_id).and_then(|guild| {
            guild
                .voice_states
                .get(&interaction.user.id)
                .and_then(|state| state.channel_id)
        }) else {
            interaction
                .create_response(
                    &ctx.http,
                    response_message("❌ Kamu harus berada di voice channel!", true),
                )
                .await?;
            return Ok(());
        };
        interaction.defer_ephemeral(&ctx.http).await?;
        let manager = songbird::get(ctx)
            .await
            .ok_or_else(|| anyhow!("voice manager is not registered"))?;
        if manager.get(guild_id).is_none() {
            manager.join(guild_id, channel).await?;
        }
        let Some(path) = self.sound_path(&sound.filename) else {
            interaction
                .edit_response(
                    &ctx.http,
                    EditInteractionResponse::new()
                        .content("❌ File sound tidak ditemukan di disk."),
                )
                .await?;
            return Ok(());
        };
        self.play_voice_file(ctx, guild_id, path, 1).await?;
        self.storage
            .record_sound_playback(&guild_id.to_string(), &sound.id)?;
        interaction
            .edit_response(
                &ctx.http,
                EditInteractionResponse::new().content(format!("🎵 Memutar: **{}**", sound.name)),
            )
            .await?;
        Ok(())
    }

    async fn handle_soundboarddelete(
        &self,
        ctx: &Context,
        command: &CommandInteraction,
    ) -> Result<()> {
        let guild_id = command
            .guild_id
            .ok_or_else(|| anyhow!("command must be used in a guild"))?;
        let sound_id = string_option(&command.data.options, "soundname")
            .ok_or_else(|| anyhow!("missing soundname"))?;
        let Some(sound) = self.storage.delete_sound(&guild_id.to_string(), sound_id)? else {
            return self.respond(ctx, command, "❌ Sound tidak ditemukan. Gunakan ID sound dari `/soundboard list` atau upload response.", true).await;
        };
        let path = self.storage.sounds_dir().join(&sound.filename);
        if path.exists() {
            let _ = std::fs::remove_file(path);
        }
        self.respond(
            ctx,
            command,
            format!("✅ Sound **{}** berhasil dihapus.", sound.name),
            true,
        )
        .await
    }

    async fn handle_play(&self, ctx: &Context, command: &CommandInteraction) -> Result<()> {
        let Some(_playback) = self.playback.admit() else {
            return self
                .respond(
                    ctx,
                    command,
                    "Bot sedang menunggu antrean selesai untuk update.",
                    true,
                )
                .await;
        };
        let guild_id = command
            .guild_id
            .ok_or_else(|| anyhow!("command must be used in a guild"))?;
        let query = string_option(&command.data.options, "query")
            .ok_or_else(|| anyhow!("missing query"))?;
        let voice_channel = ctx.cache.guild(guild_id).and_then(|guild| {
            guild
                .voice_states
                .get(&command.user.id)
                .and_then(|state| state.channel_id)
        });
        let Some(channel) = voice_channel else {
            return self
                .respond(
                    ctx,
                    command,
                    "❌ You must be in a voice channel to use this command!",
                    true,
                )
                .await;
        };

        command.defer(&ctx.http).await?;
        let (collection, tracks) = match crate::music::resolve(self.lavalink.as_ref(), query).await
        {
            Ok((collection, tracks)) if !tracks.is_empty() => (collection, tracks),
            result => {
                let message = match result {
                    Err(error) => error.to_string(),
                    Ok(_) => "Tidak ada lagu yang bisa ditambahkan".into(),
                };
                command
                    .edit_response(
                        &ctx.http,
                        EditInteractionResponse::new().content(format!("❌ {message}")),
                    )
                    .await?;
                return Ok(());
            }
        };
        let manager = songbird::get(ctx)
            .await
            .ok_or_else(|| anyhow!("voice manager is not registered"))?;
        let call = match manager.join(guild_id, channel).await {
            Ok(call) => call,
            Err(error) => {
                command
                    .edit_response(
                        &ctx.http,
                        EditInteractionResponse::new()
                            .content(format!("❌ Gagal join voice channel: {}", error)),
                    )
                    .await?;
                return Ok(());
            }
        };

        let added = tracks.len();
        let first = &tracks[0].1;
        let title: String = first.title.chars().take(300).collect();
        let duration = first.duration;
        let thumbnail = first.thumbnail.clone();
        let requester = command.user.id.to_string();
        let (queue_len, was_empty) = {
            let mut handler = call.lock().await;
            let was_empty = handler.queue().is_empty();
            for (input, mut metadata) in tracks {
                metadata.requester.clone_from(&requester);
                let preload = metadata
                    .duration
                    .map(|d| d.saturating_sub(Duration::from_secs(5)));
                let track = handler.enqueue_with_preload(
                    songbird::tracks::Track::new_with_data(input, Arc::new(metadata)),
                    preload,
                );
                music_controls::watch_for_loop(self, &call, guild_id, &track);
            }
            (handler.queue().len(), was_empty)
        };

        // A missing permission must not fail /play, so only log it.
        if let Err(error) = self.refresh_voice_status(guild_id, &call).await {
            tracing::warn!(%error, "failed to update voice channel status");
        }

        let description = match collection {
            Some(name) if added > 1 => {
                let name: String = name.chars().take(300).collect();
                format!("Menambahkan **{added}** lagu dari **{name}**")
            }
            _ if added > 1 => format!("Menambahkan **{added}** lagu. Lagu pertama: **{title}**"),
            _ => format!("**{title}**"),
        };
        let mut response_embed = CreateEmbed::new()
            .title(if was_empty {
                "🎶 Now Playing"
            } else {
                "➕ Added to Queue"
            })
            .description(description)
            .colour(0xa200ff)
            .field("Requested by", format!("<@{}>", command.user.id), true)
            .field("Queue", format!("{queue_len} song(s)"), true);
        if let Some(duration) = duration.filter(|_| added == 1) {
            let seconds = duration.as_secs();
            response_embed = response_embed.field(
                "Duration",
                format!("{}:{:02}", seconds / 60, seconds % 60),
                true,
            );
        }
        if let Some(thumbnail) = thumbnail {
            response_embed = response_embed.thumbnail(thumbnail);
        }
        command
            .edit_response(
                &ctx.http,
                EditInteractionResponse::new()
                    .embed(response_embed)
                    .components(music_controls::control_rows()),
            )
            .await?;
        Ok(())
    }

    async fn handle_lyrics(&self, ctx: &Context, command: &CommandInteraction) -> Result<()> {
        let title = string_option(&command.data.options, "judul")
            .unwrap_or_default()
            .trim();
        if title.is_empty() {
            return self
                .respond(ctx, command, "❌ Masukkan judul lagu.", true)
                .await;
        }
        let artist = string_option(&command.data.options, "artis").map(str::trim);

        command.defer(&ctx.http).await?;
        let response = EditInteractionResponse::new();
        let response = match crate::media::fetch_lyrics(title, artist).await {
            Ok(Some(song)) => {
                let heading: String = format!("{} — {}", song.track_name, song.artist_name)
                    .chars()
                    .take(256)
                    .collect();
                let embed = CreateEmbed::new()
                    .title(heading)
                    .colour(0xa200ff)
                    .footer(serenity::builder::CreateEmbedFooter::new("Sumber: LRCLIB"));
                let lyrics = song.plain_lyrics.unwrap_or_default();
                if lyrics.encode_utf16().count() <= 4096 {
                    response.embed(embed.description(lyrics))
                } else {
                    response
                        .embed(embed)
                        .new_attachment(CreateAttachment::bytes(lyrics.into_bytes(), "lirik.txt"))
                }
            }
            Ok(None) => response.content("Lirik tidak ditemukan. Coba judul atau artis lain."),
            Err(error) => {
                tracing::warn!(%error, "LRCLIB lyrics lookup failed");
                response.content("❌ Layanan pencarian lirik sedang tidak tersedia.")
            }
        };
        command.edit_response(&ctx.http, response).await?;
        Ok(())
    }

    async fn music_queue_tracks(ctx: &Context, guild_id: GuildId) -> Result<Vec<TrackHandle>> {
        let manager = songbird::get(ctx)
            .await
            .ok_or_else(|| anyhow!("voice manager is not registered"))?;
        let Some(call) = manager.get(guild_id) else {
            return Ok(Vec::new());
        };
        let tracks = call.lock().await.queue().current_queue();
        Ok(tracks)
    }

    async fn handle_music_queue(&self, ctx: &Context, command: &CommandInteraction) -> Result<()> {
        let guild_id = command
            .guild_id
            .ok_or_else(|| anyhow!("command must be used in a guild"))?;
        let tracks = Self::music_queue_tracks(ctx, guild_id).await?;
        command
            .create_response(
                &ctx.http,
                CreateInteractionResponse::Message(
                    music_queue_message(&tracks, 0).ephemeral(tracks.is_empty()),
                ),
            )
            .await?;
        Ok(())
    }

    async fn handle_music_queue_page(
        &self,
        ctx: &Context,
        component: &ComponentInteraction,
        page: usize,
    ) -> Result<()> {
        let guild_id = component
            .guild_id
            .ok_or_else(|| anyhow!("component must be used in a guild"))?;
        let tracks = Self::music_queue_tracks(ctx, guild_id).await?;
        component
            .create_response(
                &ctx.http,
                CreateInteractionResponse::UpdateMessage(music_queue_message(&tracks, page)),
            )
            .await?;
        Ok(())
    }

    async fn handle_music_queue_clear(
        &self,
        ctx: &Context,
        component: &ComponentInteraction,
    ) -> Result<()> {
        let guild_id = component
            .guild_id
            .ok_or_else(|| anyhow!("component must be used in a guild"))?;
        let manager = songbird::get(ctx)
            .await
            .ok_or_else(|| anyhow!("voice manager is not registered"))?;
        let Some(call) = manager.get(guild_id) else {
            return component
                .create_response(&ctx.http, response_message("🎵 Antrean lagu kosong.", true))
                .await
                .map_err(Into::into);
        };
        let is_dj = ctx.cache.guild(guild_id).is_some_and(|guild| {
            component.member.as_ref().is_some_and(|member| {
                member.roles.iter().any(|id| {
                    guild
                        .roles
                        .get(id)
                        .is_some_and(|role| role.name.eq_ignore_ascii_case("DJ"))
                })
            })
        });
        let can_manage = component
            .member
            .as_ref()
            .and_then(|member| member.permissions)
            .is_some_and(|permissions| permissions.manage_guild());
        let requester = component.user.id.to_string();
        let removed = {
            let handler = call.lock().await;
            clear_queued_songs(handler.queue(), &requester, is_dj || can_manage)
        };
        match removed {
            Ok(count) => {
                let tracks = Self::music_queue_tracks(ctx, guild_id).await?;
                component
                    .create_response(
                        &ctx.http,
                        CreateInteractionResponse::UpdateMessage(music_queue_message(&tracks, 0)),
                    )
                    .await?;
                let _ = component
                    .create_followup(
                        &ctx.http,
                        CreateInteractionResponseFollowup::new()
                            .content(format!("🗑️ **{count}** lagu dihapus dari antrean."))
                            .ephemeral(true),
                    )
                    .await;
                Ok(())
            }
            Err(message) => {
                component
                    .create_response(&ctx.http, response_message(message, true))
                    .await?;
                Ok(())
            }
        }
    }

    async fn handle_music_remove(&self, ctx: &Context, command: &CommandInteraction) -> Result<()> {
        let guild_id = command
            .guild_id
            .ok_or_else(|| anyhow!("command must be used in a guild"))?;
        let number = integer_option(&command.data.options, "nomor")
            .and_then(|value| usize::try_from(value).ok())
            .unwrap_or_default();
        let manager = songbird::get(ctx)
            .await
            .ok_or_else(|| anyhow!("voice manager is not registered"))?;
        let Some(call) = manager.get(guild_id) else {
            return self
                .respond(ctx, command, "🎵 Antrean lagu kosong.", true)
                .await;
        };
        let is_dj = ctx.cache.guild(guild_id).is_some_and(|guild| {
            command.member.as_ref().is_some_and(|member| {
                member.roles.iter().any(|id| {
                    guild
                        .roles
                        .get(id)
                        .is_some_and(|role| role.name.eq_ignore_ascii_case("DJ"))
                })
            })
        });
        let requester = command.user.id.to_string();
        let removed = {
            let handler = call.lock().await;
            remove_queued_song(handler.queue(), number, &requester, is_dj)
        };
        match removed {
            Ok(track) => {
                let message = format!(
                    "✅ Lagu #{number} dihapus dari antrean. {}",
                    music_queue_line(&track)
                );
                self.respond(ctx, command, &message, true).await
            }
            Err(message) => self.respond(ctx, command, message, true).await,
        }
    }

    async fn handle_music_skip(&self, ctx: &Context, command: &CommandInteraction) -> Result<()> {
        let guild_id = command
            .guild_id
            .ok_or_else(|| anyhow!("command must be used in a guild"))?;
        let manager = songbird::get(ctx)
            .await
            .ok_or_else(|| anyhow!("voice manager is not registered"))?;
        let skipped = match manager.get(guild_id) {
            Some(call) => {
                let handler = call.lock().await;
                let title = handler
                    .queue()
                    .current()
                    .map(|track| track.data::<MusicTrackMeta>().title.clone());
                title.filter(|_| handler.queue().skip().is_ok())
            }
            None => None,
        };
        match skipped {
            Some(title) => {
                self.respond(ctx, command, &format!("⏭️ Skipped **{}**", title), false)
                    .await
            }
            None => {
                self.respond(ctx, command, "❌ There is nothing playing!", true)
                    .await
            }
        }
    }

    async fn handle_music_pause(
        &self,
        ctx: &Context,
        command: &CommandInteraction,
        pause: bool,
    ) -> Result<()> {
        let guild_id = command
            .guild_id
            .ok_or_else(|| anyhow!("command must be used in a guild"))?;
        let voice_channel = ctx.cache.guild(guild_id).and_then(|guild| {
            guild
                .voice_states
                .get(&command.user.id)
                .and_then(|state| state.channel_id)
        });
        if voice_channel.is_none() {
            return self
                .respond(ctx, command, "❌ You must be in a voice channel!", true)
                .await;
        }
        let Some(current) = Self::music_queue_tracks(ctx, guild_id)
            .await?
            .into_iter()
            .next()
        else {
            return self
                .respond(ctx, command, "❌ There is nothing playing!", true)
                .await;
        };
        let (result, message) = if pause {
            (
                current.pause(),
                "⏸️ Lagu dijeda. Pakai `/resume` untuk melanjutkan.",
            )
        } else {
            (current.play(), "▶️ Lagu dilanjutkan.")
        };
        if result.is_err() {
            return self
                .respond(ctx, command, "❌ Lagu sudah selesai diputar.", true)
                .await;
        }
        self.respond(ctx, command, message, false).await
    }

    async fn handle_music_now_playing(
        &self,
        ctx: &Context,
        command: &CommandInteraction,
    ) -> Result<()> {
        let guild_id = command
            .guild_id
            .ok_or_else(|| anyhow!("command must be used in a guild"))?;
        let tracks = Self::music_queue_tracks(ctx, guild_id).await?;
        let state = match tracks.first() {
            Some(current) => current.get_info().await.ok().map(|info| (current, info)),
            None => None,
        };
        let Some((current, info)) = state else {
            return self
                .respond(ctx, command, "❌ There is nothing playing!", true)
                .await;
        };
        let text = now_playing_text(
            &music_queue_line(current),
            info.position,
            info.playing == PlayMode::Pause,
        );
        self.respond_embed(ctx, command, "🎵 Now Playing", &text, 0xa200ff, false)
            .await
    }

    async fn handle_music_stop(&self, ctx: &Context, command: &CommandInteraction) -> Result<()> {
        let guild_id = command
            .guild_id
            .ok_or_else(|| anyhow!("command must be used in a guild"))?;
        let voice_channel = ctx.cache.guild(guild_id).and_then(|guild| {
            guild
                .voice_states
                .get(&command.user.id)
                .and_then(|state| state.channel_id)
        });
        if voice_channel.is_none() {
            return self
                .respond(ctx, command, "❌ You must be in a voice channel!", true)
                .await;
        }
        let manager = songbird::get(ctx)
            .await
            .ok_or_else(|| anyhow!("voice manager is not registered"))?;
        let Some(call) = manager.get(guild_id) else {
            return self
                .respond(ctx, command, "❌ There is nothing playing!", true)
                .await;
        };
        {
            let handler = call.lock().await;
            handler.queue().stop();
        }
        music_controls::forget_loop(guild_id);
        self.respond(
            ctx,
            command,
            "⏹️ Stopped the music and cleared the queue!",
            false,
        )
        .await
    }

    async fn handle_join(&self, ctx: &Context, command: &CommandInteraction) -> Result<()> {
        let guild_id = command
            .guild_id
            .ok_or_else(|| anyhow!("command must be used in a guild"))?;
        let selected = channel_option(&command.data.options, "channel");
        let user_channel = ctx.cache.guild(guild_id).and_then(|guild| {
            guild
                .voice_states
                .get(&command.user.id)
                .and_then(|state| state.channel_id)
        });
        let Some(channel) = selected.or(user_channel) else {
            return self
                .respond(
                    ctx,
                    command,
                    "❌ Pilih voice channel atau masuk ke voice channel terlebih dahulu!",
                    true,
                )
                .await;
        };
        command.defer_ephemeral(&ctx.http).await?;
        let manager = songbird::get(ctx)
            .await
            .ok_or_else(|| anyhow!("voice manager is not registered"))?;
        let result = manager.join(guild_id, channel).await;
        let content = match result {
            Ok(_) => format!("✅ Berhasil join ke <#{}>!", channel),
            Err(error) => format!("❌ Gagal join ke voice channel: {}", error),
        };
        command
            .edit_response(&ctx.http, EditInteractionResponse::new().content(content))
            .await?;
        Ok(())
    }

    async fn handle_leave(&self, ctx: &Context, command: &CommandInteraction) -> Result<()> {
        let guild_id = command
            .guild_id
            .ok_or_else(|| anyhow!("command must be used in a guild"))?;
        let manager = songbird::get(ctx)
            .await
            .ok_or_else(|| anyhow!("voice manager is not registered"))?;
        if manager.get(guild_id).is_none() {
            return self
                .respond(
                    ctx,
                    command,
                    "❌ Bot tidak sedang berada di voice channel manapun!",
                    true,
                )
                .await;
        }
        if let Some(call) = manager.get(guild_id) {
            self.clear_voice_status(guild_id, &call).await;
        }
        manager.remove(guild_id).await?;
        music_controls::forget_loop(guild_id);
        crate::voice_continuity::remember_channel(&self.storage, guild_id, None)?;
        self.respond(
            ctx,
            command,
            "✅ Bot telah keluar dari voice channel.",
            true,
        )
        .await
    }

    async fn handle_cmd(&self, ctx: &Context, command: &CommandInteraction) -> Result<()> {
        let embed = embed(
            "📋 Sayu Bot Commands",
            "Command utama yang sudah aktif di Rust rewrite.",
            0xa200ff,
        )
        .field("🛡️ Admin", "`/auditlog` `/clearchat` `/changebio` `/changepfp` `/giverole` `/takerole` `/weather-admin`\nMention admin: `mute` `unmute` `kick` `ban` `hapus` `server info` `member count`", false)
        .field("🎉 Fun", "Mention bot: `gampar` `slap` `kiss` `hug` `pat` `duel` `ship` `roast` `pp` `sehat?`\nSlash/context: `/siapo?` `Reply as Bot` `/replybot` `/send` `/dl`", false)
        .field("🎵 Voice/Music", "`/play` `/skip` `/pause` `/resume` `/nowplaying` `/shuffle` `/loop` `/status` `/queue` `/remove` `/stop` `/join` `/leave` `/say` `/soundboard` `/voicelock` `/voicechat` `/changevoice` `/voicewelcome` `/offbell` `/testbell`", false)
        .field("📊 Utility", "`/ping` `/botinfo` `/dashboard` `/analytics` `/weather` `/xbox` `/anime` `/dracin` `/poll` `/birthday` `/chatdb` `/dbbackup` `/changelog`", false)
        .field("🤖 AI Chat", "Mention @bot + pesan apapun\n`/logic` ganti model AI • `/logiccheck` cek model aktif", false);
        command
            .create_response(
                &ctx.http,
                CreateInteractionResponse::Message(
                    CreateInteractionResponseMessage::new().embed(embed),
                ),
            )
            .await?;
        Ok(())
    }

    async fn handle_birthday(&self, ctx: &Context, command: &CommandInteraction) -> Result<()> {
        let Some((action, options)) = subcommand(&command.data.options) else {
            return self
                .respond(ctx, command, "❌ Subcommand tidak valid.", true)
                .await;
        };
        let Some(guild) = command.guild_id else {
            return self
                .respond(ctx, command, "❌ Command ini hanya bisa di server.", true)
                .await;
        };
        let guild_id = guild.to_string();
        let can_manage = command
            .member
            .as_ref()
            .and_then(|member| member.permissions)
            .is_some_and(|permissions| permissions.manage_guild());
        let target = user_option(options, "user").unwrap_or(command.user.id);
        let is_self = target == command.user.id;
        if (action == "channel" || !is_self) && !can_manage {
            return self
                .respond(ctx, command, "❌ Butuh permission Manage Server.", true)
                .await;
        }
        let whose = if is_self {
            "Ulang tahunmu".to_string()
        } else {
            format!("Ulang tahun <@{}>", target)
        };
        match action {
            "set" => {
                let today = chrono::Local::now().date_naive();
                let Some((day, month, year)) = parse_birthday(
                    string_option(options, "tanggal").unwrap_or(""),
                    chrono::Datelike::year(&today),
                ) else {
                    return self
                        .respond(
                            ctx,
                            command,
                            "❌ Format tanggal salah. Contoh: `17-08` atau `17-08-1995`.",
                            true,
                        )
                        .await;
                };
                self.storage
                    .set_birthday(&guild_id, &target.to_string(), day, month, year)?;
                let year_text = year.map(|year| format!("-{}", year)).unwrap_or_default();
                let mut content = format!(
                    "✅ {} disimpan: **{:02}-{:02}{}** 🎂",
                    whose, day, month, year_text
                );
                if !self.storage.has_birthday_config(&guild_id)? {
                    content.push_str(
                        "\n⚠️ Channel ucapan belum diatur. Minta admin pakai `/birthday channel`.",
                    );
                }
                self.respond(ctx, command, content, true).await
            }
            "remove" => {
                let content = match self
                    .storage
                    .remove_birthday(&guild_id, &target.to_string())?
                {
                    Some(role) => {
                        if let Some(role) = role.and_then(|role| role.parse::<u64>().ok()) {
                            let _ = ctx
                                .http
                                .remove_member_role(
                                    guild,
                                    target,
                                    RoleId::new(role),
                                    Some("Data ulang tahun dihapus"),
                                )
                                .await;
                        }
                        format!("✅ {} dihapus.", whose)
                    }
                    None => format!("ℹ️ {} belum tersimpan.", whose),
                };
                self.respond(ctx, command, content, true).await
            }
            "list" => {
                let today = chrono::Local::now().date_naive();
                let (this_year, key) = (
                    chrono::Datelike::year(&today),
                    (
                        chrono::Datelike::month(&today),
                        chrono::Datelike::day(&today),
                    ),
                );
                let mut list = self.storage.guild_birthdays(&guild_id)?;
                // Urut dari yang paling dekat: tanggal yang sudah lewat tahun ini ditaruh di belakang.
                list.sort_by_key(|(_, day, month, _)| ((*month, *day) < key, *month, *day));
                let description = if list.is_empty() {
                    "Belum ada yang menyimpan ulang tahun. Pakai `/birthday set`.".to_string()
                } else {
                    list.iter()
                        .take(20)
                        .map(|(user, day, month, year)| {
                            // Umur yang akan dicapai di ulang tahun berikutnya.
                            let age = year.map(|year| {
                                let next = if (*month, *day) < key {
                                    this_year + 1
                                } else {
                                    this_year
                                };
                                format!(" (ke-{})", next - year)
                            });
                            format!(
                                "`{:02}-{:02}` <@{}>{}",
                                day,
                                month,
                                user,
                                age.unwrap_or_default()
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("\n")
                };
                self.respond_embed(
                    ctx,
                    command,
                    "🎂 Ulang Tahun Terdekat",
                    &description,
                    0xff69b4,
                    false,
                )
                .await
            }
            "channel" => {
                let channel =
                    channel_option(options, "channel").ok_or_else(|| anyhow!("missing channel"))?;
                let hour = integer_option(options, "jam").unwrap_or(7).clamp(0, 23);
                let role = role_option(options, "role");
                self.storage.set_birthday_config(
                    &guild_id,
                    &channel.to_string(),
                    hour,
                    role.map(|role| role.to_string()).as_deref(),
                )?;
                let role_text = role
                    .map(|role| format!("\nRole <@&{}> diberikan selama hari ulang tahun (role bot harus di atasnya).", role))
                    .unwrap_or_default();
                self.respond(
                    ctx,
                    command,
                    format!(
                        "✅ Ucapan ulang tahun dikirim ke <#{}> setiap jam **{:02}:00**.{}",
                        channel, hour, role_text
                    ),
                    true,
                )
                .await
            }
            _ => {
                self.respond(ctx, command, "❌ Subcommand tidak valid.", true)
                    .await
            }
        }
    }

    async fn handle_poll(&self, ctx: &Context, command: &CommandInteraction) -> Result<()> {
        let question = string_option(&command.data.options, "pertanyaan").unwrap_or("");
        let Some(options) =
            parse_poll_options(string_option(&command.data.options, "pilihan").unwrap_or(""))
        else {
            return self
                .respond(
                    ctx,
                    command,
                    "❌ Pilihan harus 2-5, pisahkan dengan `|` atau koma.",
                    true,
                )
                .await;
        };
        let hours = integer_option(&command.data.options, "durasi")
            .unwrap_or(24)
            .clamp(1, 168);
        let ends_at = chrono::Utc::now().timestamp() + hours * 3600;
        let vote_buttons = options
            .iter()
            .enumerate()
            .map(|(i, option)| {
                serenity::builder::CreateButton::new(format!("poll_vote_{}", i)).label(option)
            })
            .collect();
        let control_buttons = vec![
            serenity::builder::CreateButton::new("poll_voters")
                .label("Lihat voter")
                .emoji('👥')
                .style(serenity::all::ButtonStyle::Secondary),
            serenity::builder::CreateButton::new("poll_close")
                .label("Tutup poll")
                .emoji('🔒')
                .style(serenity::all::ButtonStyle::Danger),
        ];
        let poll_embed = embed(
            &format!("🗳️ {}", question.chars().take(240).collect::<String>()),
            &format_poll(&options, &vec![0; options.len()]),
            0xa200ff,
        )
        .field("⏰ Berakhir", format!("<t:{}:R>", ends_at), true)
        .footer(serenity::builder::CreateEmbedFooter::new(format!(
            "Poll oleh {} • klik lagi untuk batal vote",
            command.user.name
        )));
        command
            .create_response(
                &ctx.http,
                CreateInteractionResponse::Message(
                    CreateInteractionResponseMessage::new()
                        .embed(poll_embed)
                        .components(vec![
                            serenity::builder::CreateActionRow::Buttons(vote_buttons),
                            serenity::builder::CreateActionRow::Buttons(control_buttons),
                        ]),
                ),
            )
            .await?;
        let message = command.get_response(&ctx.http).await?;
        self.storage.create_poll(
            &message.id.to_string(),
            &message.channel_id.to_string(),
            &command.user.id.to_string(),
            ends_at,
        )?;
        Ok(())
    }

    async fn handle_poll_button(
        &self,
        ctx: &Context,
        interaction: &ComponentInteraction,
        action: &str,
    ) -> Result<()> {
        let message_id = interaction.message.id.to_string();
        let ephemeral = |content: String| response_message(content, true);
        let Some((creator_id, ends_at)) = self.storage.get_poll(&message_id)? else {
            interaction
                .create_response(&ctx.http, ephemeral("🔒 Poll ini sudah ditutup.".into()))
                .await?;
            return Ok(());
        };
        let options = poll_options(&interaction.message);
        if ends_at <= chrono::Utc::now().timestamp() {
            close_poll(&ctx.http, &self.storage, &interaction.message).await?;
            interaction
                .create_response(&ctx.http, ephemeral("⏰ Poll ini sudah berakhir.".into()))
                .await?;
            return Ok(());
        }
        match action {
            "poll_voters" => {
                let voters = self.storage.poll_voters(&message_id)?;
                let content = options
                    .iter()
                    .enumerate()
                    .map(|(i, option)| {
                        let names: Vec<String> = voters
                            .iter()
                            .filter(|(_, choice)| *choice == i)
                            .map(|(user, _)| format!("<@{}>", user))
                            .collect();
                        format!(
                            "**{}** ({}): {}",
                            option,
                            names.len(),
                            if names.is_empty() {
                                "-".to_string()
                            } else {
                                names.join(", ")
                            }
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                interaction
                    .create_response(&ctx.http, ephemeral(content.chars().take(1900).collect()))
                    .await?;
            }
            "poll_close" => {
                let can_manage = interaction
                    .member
                    .as_ref()
                    .and_then(|member| member.permissions)
                    .is_some_and(|permissions| permissions.manage_messages());
                if interaction.user.id.to_string() != creator_id && !can_manage {
                    interaction
                        .create_response(
                            &ctx.http,
                            ephemeral("❌ Hanya pembuat poll atau mod yang bisa menutup.".into()),
                        )
                        .await?;
                    return Ok(());
                }
                close_poll(&ctx.http, &self.storage, &interaction.message).await?;
                interaction
                    .create_response(&ctx.http, CreateInteractionResponse::Acknowledge)
                    .await?;
            }
            _ => {
                let choice = action
                    .strip_prefix("poll_vote_")
                    .and_then(|index| index.parse::<usize>().ok())
                    .filter(|choice| *choice < options.len())
                    .ok_or_else(|| anyhow!("invalid poll button {}", action))?;
                let counts = self.storage.vote_poll(
                    &message_id,
                    &interaction.user.id.to_string(),
                    choice,
                    options.len(),
                )?;
                let old = interaction
                    .message
                    .embeds
                    .first()
                    .cloned()
                    .unwrap_or_default();
                let updated = CreateEmbed::from(old).description(format_poll(&options, &counts));
                interaction
                    .create_response(
                        &ctx.http,
                        CreateInteractionResponse::UpdateMessage(
                            CreateInteractionResponseMessage::new().embed(updated),
                        ),
                    )
                    .await?;
            }
        }
        Ok(())
    }

    async fn handle_changebio(&self, ctx: &Context, command: &CommandInteraction) -> Result<()> {
        // The profile is shared by every server, so a server admin is not enough.
        if !self.is_owner(command.user.id) {
            return self
                .respond(
                    ctx,
                    command,
                    "❌ Hanya owner bot yang bisa mengubah profil bot.",
                    true,
                )
                .await;
        }
        let bio = string_option(&command.data.options, "bio").unwrap_or("");
        command.defer_ephemeral(&ctx.http).await?;
        let response = reqwest::Client::new()
            .patch("https://discord.com/api/v10/applications/@me")
            .bearer_auth(&self.config.token)
            .header(reqwest::header::USER_AGENT, "sayu-bot-rs")
            .json(&serde_json::json!({ "description": bio }))
            .send()
            .await?;
        let content = if response.status().is_success() {
            if bio.is_empty() {
                "✅ Bio bot berhasil dihapus!".to_string()
            } else {
                format!("✅ Bio bot berhasil diganti menjadi:\n> {}", bio)
            }
        } else {
            format!(
                "❌ Gagal mengganti bio. Discord API status: {}",
                response.status()
            )
        };
        command
            .edit_response(&ctx.http, EditInteractionResponse::new().content(content))
            .await?;
        Ok(())
    }

    async fn handle_changepfp(&self, ctx: &Context, command: &CommandInteraction) -> Result<()> {
        // The profile is shared by every server, so a server admin is not enough.
        if !self.is_owner(command.user.id) {
            return self
                .respond(
                    ctx,
                    command,
                    "❌ Hanya owner bot yang bisa mengubah profil bot.",
                    true,
                )
                .await;
        }
        let attachment = match option_value(&command.data.options, "gambar") {
            Some(CommandDataOptionValue::Attachment(id)) => {
                command.data.resolved.attachments.get(id)
            }
            _ => None,
        }
        .ok_or_else(|| anyhow!("missing gambar"))?;
        let valid_types = ["image/png", "image/jpeg", "image/gif", "image/webp"];
        if !valid_types.contains(&attachment.content_type.as_deref().unwrap_or_default()) {
            return self
                .respond(
                    ctx,
                    command,
                    "❌ File harus berupa gambar (PNG, JPG, GIF, atau WEBP)!",
                    true,
                )
                .await;
        }
        if attachment.size > 8 * 1024 * 1024 {
            return self
                .respond(
                    ctx,
                    command,
                    "❌ Ukuran file terlalu besar! Maksimal 8MB.",
                    true,
                )
                .await;
        }
        command.defer_ephemeral(&ctx.http).await?;
        let file = CreateAttachment::url(&ctx.http, &attachment.url).await?;
        let mut current_user = ctx.http.get_current_user().await?;
        current_user
            .edit(
                &ctx.http,
                serenity::builder::EditProfile::new().avatar(&file),
            )
            .await?;
        command
            .edit_response(
                &ctx.http,
                EditInteractionResponse::new().content("✅ Foto profil bot berhasil diganti!"),
            )
            .await?;
        Ok(())
    }

    async fn handle_changelog(&self, ctx: &Context, command: &CommandInteraction) -> Result<()> {
        command.defer_ephemeral(&ctx.http).await?;
        let commits = match fetch_commits().await {
            Ok(commits) if !commits.is_empty() => commits,
            Ok(_) => {
                command
                    .edit_response(
                        &ctx.http,
                        EditInteractionResponse::new().content("❌ Tidak ada commits ditemukan."),
                    )
                    .await?;
                return Ok(());
            }
            Err(error) => {
                tracing::warn!(error = %error, "changelog fetch failed");
                command
                    .edit_response(
                        &ctx.http,
                        EditInteractionResponse::new().content(
                            "❌ Tidak ada commits ditemukan atau gagal mengambil data dari GitHub.",
                        ),
                    )
                    .await?;
                return Ok(());
            }
        };
        let pages = commits.len().div_ceil(COMMITS_PER_PAGE).max(1);
        let (view, components) = changelog_view(&commits, 0);
        if let Err(error) = command
            .edit_response(
                &ctx.http,
                EditInteractionResponse::new()
                    .embed(view)
                    .components(components),
            )
            .await
        {
            tracing::warn!(%error, "changelog response failed");
            command
                .edit_response(
                    &ctx.http,
                    EditInteractionResponse::new().content("❌ Gagal menampilkan changelog."),
                )
                .await?;
            return Ok(());
        }
        if pages > 1 {
            if let Ok(message) = command.get_response(&ctx.http).await {
                let http = ctx.http.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_secs(CHANGELOG_COLLECTOR_SECS)).await;
                    let Ok(current) = http.get_message(message.channel_id, message.id).await else {
                        return;
                    };
                    let disabled = current
                        .components
                        .into_iter()
                        .map(|row| {
                            serenity::builder::CreateActionRow::Buttons(
                                row.components
                                    .into_iter()
                                    .filter_map(|component| match component {
                                        serenity::model::application::ActionRowComponent::Button(
                                            button,
                                        ) => {
                                            match button.data {
                                                serenity::model::application::ButtonKind::NonLink {
                                                    custom_id,
                                                    style,
                                                } => {
                                                    let mut rebuilt = CreateButton::new(custom_id)
                                                        .label(
                                                            button.label.clone().unwrap_or_default(),
                                                        )
                                                        .style(style)
                                                        .disabled(true);
                                                    if let Some(emoji) = button.emoji.clone() {
                                                        rebuilt = rebuilt.emoji(emoji);
                                                    }
                                                    Some(rebuilt)
                                                }
                                                _ => None,
                                            }
                                        }
                                        _ => None,
                                    })
                                    .collect(),
                            )
                        })
                        .collect::<Vec<_>>();
                    let _ = message
                        .channel_id
                        .edit_message(
                            &http,
                            message.id,
                            serenity::builder::EditMessage::new().components(disabled),
                        )
                        .await;
                });
            }
        }
        Ok(())
    }

    async fn handle_changelog_page(
        &self,
        ctx: &Context,
        component: &ComponentInteraction,
        page: usize,
    ) -> Result<()> {
        let commits = fetch_commits().await?;
        if commits.is_empty() {
            return component
                .create_response(
                    &ctx.http,
                    response_message("❌ Tidak ada commits ditemukan.", true),
                )
                .await
                .map_err(Into::into);
        }
        let (view, components) = changelog_view(&commits, page);
        component
            .create_response(
                &ctx.http,
                CreateInteractionResponse::UpdateMessage(
                    CreateInteractionResponseMessage::new()
                        .embed(view)
                        .components(components),
                ),
            )
            .await?;
        Ok(())
    }

    async fn handle_logic(&self, ctx: &Context, command: &CommandInteraction) -> Result<()> {
        let selected = match string_option(&command.data.options, "model") {
            Some("pro") => "pro",
            Some("flash") => "flash",
            _ => {
                return self
                    .respond(ctx, command, "❌ Pilihan model tidak valid.", true)
                    .await;
            }
        };
        let guild_id = command
            .guild_id
            .ok_or_else(|| anyhow!("command must be used in a guild"))?;
        let previous = self.logic_for(Some(guild_id));
        self.storage
            .set_guild_logic(&guild_id.to_string(), selected)?;
        let prev_info = logic_info(&previous);
        let info = logic_info(selected);
        let guild_name = command
            .guild_id
            .and_then(|guild_id| ctx.cache.guild(guild_id))
            .map(|guild| guild.name.clone())
            .unwrap_or_default();
        let reply = embed(
            &format!("{} Logic Changed: {}", info.emoji, info.name),
            info.desc,
            info.color,
        )
        .field("Sebelumnya", prev_info.name, true)
        .field("Sekarang", info.name, true)
        .footer(CreateEmbedFooter::new(format!("Server: {guild_name}")));
        command
            .create_response(
                &ctx.http,
                CreateInteractionResponse::Message(
                    CreateInteractionResponseMessage::new().embed(reply),
                ),
            )
            .await?;
        Ok(())
    }

    async fn handle_logiccheck(&self, ctx: &Context, command: &CommandInteraction) -> Result<()> {
        let logic = self.logic_for(command.guild_id);
        let info = logic_info(&logic);
        let guild_name = command
            .guild_id
            .and_then(|guild_id| ctx.cache.guild(guild_id))
            .map(|guild| guild.name.clone())
            .unwrap_or_default();
        let reply = CreateEmbed::new()
            .colour(info.color)
            .title(format!("{} Current Logic: {}", info.emoji, info.name))
            .field("🤖 Model", format!("`{}`", info.model), true)
            .field("🏢 Provider", "Xiaomi MiMo", true)
            .field("🏠 Server", guild_name, true)
            .footer(CreateEmbedFooter::new("Use /logic to change"))
            .timestamp(serenity::model::Timestamp::now());
        command
            .create_response(
                &ctx.http,
                CreateInteractionResponse::Message(
                    CreateInteractionResponseMessage::new()
                        .embed(reply)
                        .ephemeral(true),
                ),
            )
            .await?;
        Ok(())
    }

    async fn handle_voicechat(&self, ctx: &Context, command: &CommandInteraction) -> Result<()> {
        let Some(status) = string_option(&command.data.options, "status") else {
            return self
                .respond(ctx, command, "❌ Pilihan status tidak valid.", true)
                .await;
        };
        // Songbird cannot decrypt incoming DAVE audio yet, so do not claim to listen.
        let message = if status == "enable" {
            "⚠️ **Voice Chat AI belum tersedia.**\nBot belum bisa mendengarkan suara di voice channel. Untuk ngobrol, mention Sayu di chat, atau pakai `/say` supaya pesanmu diucapkan."
        } else {
            "🔇 Voice Chat AI memang tidak aktif: bot tidak mendengarkan suara di voice channel."
        };
        self.respond(ctx, command, message, true).await
    }

    async fn handle_chatdb(&self, ctx: &Context, command: &CommandInteraction) -> Result<()> {
        let guild_id = command
            .guild_id
            .map(|id| id.to_string())
            .unwrap_or_default();
        let stats = self.storage.chat_database_stats(&guild_id)?;
        let guild_text = match (stats.guild_messages, stats.guild_last_active_ms) {
            (Some(count), Some(last_active)) => format!(
                "`{}` messages • last active <t:{}:R>",
                count,
                last_active / 1000
            ),
            _ => "Belum ada data".to_string(),
        };
        let embed = embed(
            "📊 Chat History Database",
            "Statistik memori percakapan AI (per-server)",
            0x00aaff,
        )
        .field(
            "🏠 Total Servers",
            format!("`{}`", stats.total_servers),
            true,
        )
        .field(
            "📝 Total Messages",
            format!("`{}`", stats.total_messages),
            true,
        )
        .field(
            "💾 Database Size",
            format!("`{:.2} KB`", stats.database_size_bytes as f64 / 1024.0),
            true,
        )
        .field("📊 Server Ini", guild_text, false)
        .footer(serenity::builder::CreateEmbedFooter::new(
            "Database: chat_history.db | Use /clearchat to reset",
        ));
        command
            .create_response(
                &ctx.http,
                CreateInteractionResponse::Message(
                    CreateInteractionResponseMessage::new().embed(embed),
                ),
            )
            .await?;
        Ok(())
    }

    async fn handle_weather_admin(
        &self,
        ctx: &Context,
        command: &CommandInteraction,
    ) -> Result<()> {
        let Some((action, options)) = subcommand(&command.data.options) else {
            return self
                .respond(
                    ctx,
                    command,
                    "❌ Subcommand weather-admin tidak valid.",
                    true,
                )
                .await;
        };
        let guild = command
            .guild_id
            .ok_or_else(|| anyhow!("command must be used in a guild"))?
            .to_string();
        match action {
            "list" => {
                let mut configs = self.storage.all_weather_configs_raw()?;
                configs.retain(|config| config.guild_id == guild);
                if configs.is_empty() {
                    return self
                        .respond_embed(
                            ctx,
                            command,
                            "🌤️ Weather Configurations",
                            "Tidak ada konfigurasi cuaca.",
                            0xffaa00,
                            true,
                        )
                        .await;
                }
                let text = configs
                    .iter()
                    .take(20)
                    .map(|config| {
                        format!(
                            "{} <#{}> • **{}** • {}:00",
                            if config.enabled { "✅" } else { "❌" },
                            config.channel_id,
                            config.location,
                            config.send_hour
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                self.respond_embed(
                    ctx,
                    command,
                    "🌤️ Weather Configurations",
                    &text,
                    0xff9f43,
                    true,
                )
                .await
            }
            "remove" => {
                let location = string_option(options, "location")
                    .ok_or_else(|| anyhow!("missing location"))?;
                let changed = self.storage.disable_weather_by_location(&guild, location)?;
                let content = if changed > 0 {
                    format!(
                        "✅ Berhasil menghapus `{}` konfigurasi cuaca yang cocok dengan `{}`.",
                        changed, location
                    )
                } else {
                    format!(
                        "⚠️ Tidak ada konfigurasi aktif yang cocok dengan `{}`.",
                        location
                    )
                };
                self.respond(ctx, command, content, true).await
            }
            _ => {
                self.respond(
                    ctx,
                    command,
                    "❌ Subcommand weather-admin tidak dikenal.",
                    true,
                )
                .await
            }
        }
    }

    async fn handle_replybot(&self, ctx: &Context, command: &CommandInteraction) -> Result<()> {
        let link = string_option(&command.data.options, "message_link")
            .ok_or_else(|| anyhow!("missing message_link"))?;
        let reply_content = string_option(&command.data.options, "pesan");
        let attachment = match option_value(&command.data.options, "gambar") {
            Some(CommandDataOptionValue::Attachment(id)) => {
                command.data.resolved.attachments.get(id)
            }
            _ => None,
        };
        if reply_content.is_none() && attachment.is_none() {
            return self
                .respond(
                    ctx,
                    command,
                    "❌ Harus ada pesan atau gambar yang dikirim!",
                    true,
                )
                .await;
        }
        let Some((guild, channel, target_message)) = parse_message_link(link) else {
            return self
                .respond(ctx, command, "❌ Link pesan tidak valid!", true)
                .await;
        };
        if command.guild_id.map(|id| id.get()) != Some(guild) {
            return self
                .respond(
                    ctx,
                    command,
                    "❌ Link pesan harus dari server yang sama!",
                    true,
                )
                .await;
        }
        command.defer_ephemeral(&ctx.http).await?;
        let channel_id = ChannelId::new(channel);
        let target = channel_id
            .message(
                &ctx.http,
                serenity::model::id::MessageId::new(target_message),
            )
            .await?;
        let mut outgoing = CreateMessage::new().reference_message(&target);
        if let Some(content) = reply_content {
            outgoing = outgoing.content(content);
        }
        if let Some(attachment) = attachment {
            outgoing = outgoing.add_file(CreateAttachment::url(&ctx.http, &attachment.url).await?);
        }
        channel_id.send_message(&ctx.http, outgoing).await?;
        command
            .edit_response(
                &ctx.http,
                EditInteractionResponse::new().content(format!(
                    "✅ Reply berhasil dikirim ke pesan di <#{}>.",
                    channel
                )),
            )
            .await?;
        Ok(())
    }

    async fn handle_command(&self, ctx: &Context, command: CommandInteraction) {
        let _ = self.storage.update_user_cache(
            &command.user.id.to_string(),
            &command.user.name,
            command.user.global_name.as_deref(),
            Some(&command.user.face()),
        );
        if let Some(guild_id) = command.guild_id {
            let _ = self.storage.log_event(
                &guild_id.to_string(),
                &command.user.id.to_string(),
                "command",
                &command.data.name,
            );
        }

        let result = match command.data.name.as_str() {
            "ping" => self.handle_ping(ctx, &command).await,
            "botinfo" => self.handle_botinfo(ctx, &command).await,
            "dashboard" => self.handle_dashboard(ctx, &command).await,
            "shuffle" => self.handle_music_shuffle(ctx, &command).await,
            "loop" => self.handle_music_loop(ctx, &command).await,
            "status" => self.handle_status(ctx, &command).await,
            "clearchat" => self.handle_clearchat(ctx, &command).await,
            "logic" => self.handle_logic(ctx, &command).await,
            "logiccheck" => self.handle_logiccheck(ctx, &command).await,
            "voicechat" => self.handle_voicechat(ctx, &command).await,
            "auditlog" => self.handle_auditlog(ctx, &command).await,
            "weather" => self.handle_weather(ctx, &command).await,
            "xbox" => self.handle_xbox(ctx, &command).await,
            "anime" => self.handle_anime(ctx, &command).await,
            "dracin" => self.handle_dracin(ctx, &command).await,
            "analytics" => self.handle_analytics(ctx, &command).await,
            "poll" => self.handle_poll(ctx, &command).await,
            "birthday" => self.handle_birthday(ctx, &command).await,
            "dl" => self.handle_download(ctx, &command).await,
            "send" => self.handle_send(ctx, &command).await,
            "cmd" => self.handle_cmd(ctx, &command).await,
            "changebio" => self.handle_changebio(ctx, &command).await,
            "changepfp" => self.handle_changepfp(ctx, &command).await,
            "changelog" => self.handle_changelog(ctx, &command).await,
            "chatdb" => self.handle_chatdb(ctx, &command).await,
            "dbbackup" => self.handle_dbbackup(ctx, &command).await,
            "weather-admin" => self.handle_weather_admin(ctx, &command).await,
            "replybot" => self.handle_replybot(ctx, &command).await,
            "play" => self.handle_play(ctx, &command).await,
            "lyrics" => self.handle_lyrics(ctx, &command).await,
            "queue" => self.handle_music_queue(ctx, &command).await,
            "remove" => self.handle_music_remove(ctx, &command).await,
            "stop" => self.handle_music_stop(ctx, &command).await,
            "pause" => self.handle_music_pause(ctx, &command, true).await,
            "resume" => self.handle_music_pause(ctx, &command, false).await,
            "nowplaying" => self.handle_music_now_playing(ctx, &command).await,
            "skip" => self.handle_music_skip(ctx, &command).await,
            "join" => self.handle_join(ctx, &command).await,
            "leave" => self.handle_leave(ctx, &command).await,
            "say" => self.handle_say(ctx, &command).await,
            "changevoice" => self.handle_changevoice(ctx, &command).await,
            "voicewelcome" => self.handle_voicewelcome(ctx, &command).await,
            "changebell" => self.handle_changebell(ctx, &command).await,
            "offbell" => self.handle_offbell(ctx, &command).await,
            "testbell" => self.handle_testbell(ctx, &command).await,
            "voicelock" => self.handle_voicelock(ctx, &command).await,
            "soundboard" => self.handle_soundboard(ctx, &command).await,
            "uploadsound" => self.handle_uploadsound(ctx, &command).await,
            "soundboarddelete" => self.handle_soundboarddelete(ctx, &command).await,
            "giverole" => self.handle_role(ctx, &command, true).await,
            "takerole" => self.handle_role(ctx, &command, false).await,
            "siapo?" => self.handle_context_siapo(ctx, &command).await,
            "Reply as Bot" => self.handle_reply_context(ctx, &command).await,
            _ => self.unimplemented(ctx, &command).await,
        };

        if let Err(error) = result {
            tracing::error!(command = %command.data.name, error = %error, "command failed");
            let _ = command
                .create_response(
                    &ctx.http,
                    response_message("❌ Terjadi error saat menjalankan command.", true),
                )
                .await;
        }
    }

    async fn handle_roast_user(
        &self,
        ctx: &Context,
        message: &Message,
        target: &serenity::model::user::User,
    ) -> Result<()> {
        let prompt = format!(
            "Kamu adalah Rudy (Bad Rudy). Buatkan roasting kasar dan toxic untuk seseorang bernama \"{}\".\nRoasting harus:\n- Kasar dan toxic bahasa Inggris ataupun Indonesia\n- Max 2-3 kalimat\n- Bisa sindir nama/username-nya",
            target.name
        );
        let roast = generate_response(
            self.config.mimo_key.as_deref(),
            self.ai_model(message.guild_id),
            &prompt,
            &serde_json::json!([]),
        )
        .await?;
        let response_embed = embed("🔥 ROASTED!", &roast, 0xff6b6b).thumbnail(target.face());
        message
            .channel_id
            .send_message(
                &ctx.http,
                CreateMessage::new()
                    .embed(response_embed)
                    .reference_message(message),
            )
            .await?;
        Ok(())
    }

    async fn handle_pp_roast(
        &self,
        ctx: &Context,
        message: &Message,
        bot_id: UserId,
    ) -> Result<()> {
        let target = message
            .mentions
            .iter()
            .find(|user| user.id != bot_id)
            .cloned()
            .or_else(|| {
                message
                    .referenced_message
                    .as_ref()
                    .map(|referenced| referenced.author.clone())
            })
            .unwrap_or_else(|| message.author.clone());
        let avatar_url = target.static_face().replace(".webp?", ".png?");
        let image = reqwest::get(&avatar_url).await?.bytes().await?;
        let prompt = "Lihat gambar ini (ini adalah foto profil Discord seseorang). Berikan komentar roasting yang lucu, pedas ngena banget atau pujian hanya untuk cewek, tapi kalo fotonya cewek sarkasin kalo dia halu, karena yang pake pp cewek pasti aslinya cowok. Roastingnya yang unik dalam Bahasa Indonesia gaul/santai. Komentarnya harus sangat spesifik dengan visual yang ada di gambar. Dan kalo pp anime, roasting sampe tuh wibu mau touch some grass. Jangan terlalu panjang, cukup 3 sampai 20 kata yang ngena. Gunakan gaya bahasa seperti anak muda Indonesia (wok, bjir, wkwk, dll). Jika gambarnya default discord (polos), katakan sesuatu tentang betapa membosankannya usernya.";
        let key = self
            .config
            .mimo_key
            .as_deref()
            .ok_or_else(|| anyhow!("MIMO_API_KEY belum disetting"))?;
        let roast = generate_with_mimo_image(
            key,
            self.ai_model(message.guild_id),
            prompt,
            &image,
            "image/png",
        )
        .await?;
        let response_embed = CreateEmbed::new()
            .description(roast)
            .image(avatar_url)
            .color(0xa200ff);
        message
            .channel_id
            .send_message(
                &ctx.http,
                CreateMessage::new()
                    .embed(response_embed)
                    .reference_message(message),
            )
            .await?;
        Ok(())
    }

    async fn handle_ai_chat(&self, ctx: &Context, message: &Message, cleaned: &str) -> Result<()> {
        let guild_id = message
            .guild_id
            .ok_or_else(|| anyhow!("AI chat only works in guilds"))?;
        let history_key = guild_id.to_string();
        let mut history = self
            .storage
            .load_chat_history(&history_key)?
            .unwrap_or_else(default_history);

        if history
            .as_array()
            .map(|items| items.len().saturating_sub(2))
            .unwrap_or(0)
            >= 30
        {
            let conversation = history
                .as_array()
                .map(|items| {
                    items
                        .iter()
                        .skip(2)
                        .filter_map(|item| {
                            let role = if item.get("role").and_then(serde_json::Value::as_str)
                                == Some("user")
                            {
                                "User"
                            } else {
                                "Rudy"
                            };
                            item.get("parts")?
                                .as_array()?
                                .first()?
                                .get("text")?
                                .as_str()
                                .map(|text| format!("{}: {}", role, text))
                        })
                        .collect::<Vec<_>>()
                        .join("\n")
                })
                .unwrap_or_default();
            let summary_prompt = format!("Ringkas percakapan berikut dalam 2-3 kalimat singkat, fokus pada topik utama dan konteks penting yang perlu diingat. Jangan gunakan bullet points, cukup paragraf singkat.\n\nPercakapan:\n{}\n\nRingkasan:", conversation);
            match generate_response(
                self.config.mimo_key.as_deref(),
                self.ai_model(message.guild_id),
                &summary_prompt,
                &serde_json::json!([]),
            )
            .await
            {
                Ok(summary) => {
                    history = default_history();
                    if let Some(items) = history.as_array_mut() {
                        items.push(serde_json::json!({"role":"user","parts":[{"text":format!("[Konteks percakapan sebelumnya: {}]", summary)}]}));
                        items.push(serde_json::json!({"role":"model","parts":[{"text":"oke, gua inget percakapan tadi. lanjut aja buruan."}]}));
                    }
                }
                Err(error) => {
                    tracing::warn!(error = %error, "chat history summarization failed");
                    let mut reset = default_history().as_array().cloned().unwrap_or_default();
                    if let Some(items) = history.as_array() {
                        reset.extend(items.iter().skip(items.len().saturating_sub(10)).cloned());
                    }
                    history = serde_json::Value::Array(reset);
                }
            }
        }

        let response = generate_response(
            self.config.mimo_key.as_deref(),
            self.ai_model(message.guild_id),
            cleaned,
            &history,
        )
        .await
        .unwrap_or_else(|error| {
            tracing::warn!(error = %error, "AI response failed");
            "❌ AI-nya lagi error. Coba lagi bentar.".to_string()
        });

        if let Some(items) = history.as_array_mut() {
            items.push(serde_json::json!({"role":"user","parts":[{"text":cleaned}]}));
            items.push(serde_json::json!({"role":"model","parts":[{"text":response}]}));
        }
        self.storage.save_chat_history(&history_key, &history)?;
        message.reply(&ctx.http, &response).await?;
        Ok(())
    }

    async fn handle_fun_interaction(
        &self,
        ctx: &Context,
        message: &Message,
        interaction: ParsedInteraction,
    ) -> Result<()> {
        let author = &message.author.name;
        let text = match interaction {
            ParsedInteraction::Action { action, target } => {
                let templates: &[&str] = match action.as_str() {
                    "kiss" => &[
                        "💋 **{author}** kissed **{target}**~",
                        "😘 **{author}** gave **{target}** a sweet kiss!",
                    ],
                    "hug" => &[
                        "🤗 **{author}** hugged **{target}** tightly!",
                        "🫂 **{target}** received a big hug from **{author}**!",
                    ],
                    "pat" => &[
                        "🫳 **{author}** pats **{target}** gently.",
                        "😊 **{target}** got a wholesome pat from **{author}**.",
                    ],
                    _ => &[
                        "🖐️ **{author}** nampar **{target}** sampe melayang!",
                        "💥 PLAK! **{author}** gampar **{target}** tanpa ampun!",
                    ],
                };
                let index = (chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default() as usize)
                    % templates.len();
                // Kalau user mengincar dirinya sendiri, bot yang jadi pelaku.
                let author_text = if target.parse::<u64>().ok() == Some(message.author.id.get()) {
                    format!("<@{}>", ctx.cache.current_user().id)
                } else {
                    author.to_string()
                };
                templates[index]
                    .replace("{author}", &author_text)
                    .replace("{target}", &format!("<@{}>", target))
            }
            ParsedInteraction::Duel { target } => {
                let outcomes = [
                    format!("⚔️ **{}** menang duel melawan <@{}>! GG!", author, target),
                    format!("😵 **{}** kalah duel dari <@{}>! Lemah!", author, target),
                    format!(
                        "🤝 Duel antara **{}** dan <@{}> berakhir seri!",
                        author, target
                    ),
                ];
                let index = (chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default() as usize)
                    % outcomes.len();
                outcomes[index].clone()
            }
            ParsedInteraction::Ship { first, second } => {
                let percentage = ship_percentage(&first, &second);
                let filled = ((percentage as usize) + 5) / 10;
                let bar = "█".repeat(filled) + &"░".repeat(10 - filled);
                format!(
                    "💕 **Love Calculator**\n<@{}> ❤️ <@{}>\n`{}` **{}%**",
                    first, second, bar, percentage
                )
            }
        };
        message.reply(&ctx.http, text).await?;
        Ok(())
    }

    fn member_has_permission(
        ctx: &Context,
        guild_id: GuildId,
        member: &serenity::model::guild::Member,
        permission: serenity::model::Permissions,
    ) -> bool {
        ctx.cache
            .guild(guild_id)
            .map(|guild| guild.member_permissions(member).contains(permission))
            .unwrap_or(false)
    }

    async fn ensure_permission(
        &self,
        ctx: &Context,
        message: &Message,
        guild_id: GuildId,
        permission: serenity::model::Permissions,
        action: &str,
    ) -> Result<bool> {
        let author_member = guild_id.member(&ctx.http, message.author.id).await?;
        if Self::member_has_permission(ctx, guild_id, &author_member, permission) {
            return Ok(true);
        }
        message
            .reply(
                &ctx.http,
                format!("❌ Kamu tidak punya izin untuk {}.", action),
            )
            .await?;
        Ok(false)
    }

    fn format_moderation_duration(seconds: u64) -> String {
        let minutes = seconds / 60;
        let hours = minutes / 60;
        let days = hours / 24;
        if days > 0 {
            format!("{} hari", days)
        } else if hours > 0 {
            format!("{} jam", hours)
        } else if minutes > 0 {
            format!("{} menit", minutes)
        } else {
            format!("{} detik", seconds)
        }
    }

    async fn handle_admin_command(
        &self,
        ctx: &Context,
        message: &Message,
        admin: AdminCommand,
    ) -> Result<()> {
        let guild_id = message
            .guild_id
            .ok_or_else(|| anyhow!("moderation only works in guilds"))?;
        match admin {
            AdminCommand::ServerInfo => {
                let Some(guild) = ctx.cache.guild(guild_id).map(|guild| guild.clone()) else {
                    message
                        .reply(&ctx.http, "❌ Data server belum tersedia di cache.")
                        .await?;
                    return Ok(());
                };
                let text = format!(
                    "👑 Owner: <@{}>\n👥 Members: `{}`\n📅 Dibuat: <t:{}:R>\n💬 Channels: `{}`\n🎭 Roles: `{}`\n😀 Emojis: `{}`\nID: `{}`",
                    guild.owner_id,
                    guild.member_count,
                    guild.id.created_at().unix_timestamp(),
                    guild.channels.len(),
                    guild.roles.len(),
                    guild.emojis.len(),
                    guild.id,
                );
                message
                    .channel_id
                    .send_message(
                        &ctx.http,
                        CreateMessage::new()
                            .embed(embed(
                                &format!("📊 Info Server: {}", guild.name),
                                &text,
                                0x3498db,
                            ))
                            .reference_message(message),
                    )
                    .await?;
            }
            AdminCommand::MemberCount => {
                let Some(guild) = ctx.cache.guild(guild_id).map(|guild| guild.clone()) else {
                    message
                        .reply(&ctx.http, "❌ Data server belum tersedia di cache.")
                        .await?;
                    return Ok(());
                };
                let humans = guild
                    .members
                    .values()
                    .filter(|member| !member.user.bot)
                    .count();
                let bots = guild
                    .members
                    .values()
                    .filter(|member| member.user.bot)
                    .count();
                message
                    .reply(
                        &ctx.http,
                        format!(
                    "👥 **{}** memiliki **{}** anggota.\n├ 🧑 Manusia: **{}**\n└ 🤖 Bot: **{}**",
                    guild.name, guild.member_count, humans, bots
                ),
                    )
                    .await?;
            }
            AdminCommand::Mute {
                target,
                duration_seconds,
            } => {
                if !self
                    .ensure_permission(
                        ctx,
                        message,
                        guild_id,
                        serenity::model::Permissions::MODERATE_MEMBERS,
                        "mute member",
                    )
                    .await?
                {
                    return Ok(());
                }
                let mut member = guild_id.member(&ctx.http, UserId::new(target)).await?;
                let until = serenity::model::Timestamp::from_unix_timestamp(
                    chrono::Utc::now().timestamp() + duration_seconds as i64,
                )?;
                member
                    .disable_communication_until_datetime(&ctx.http, until)
                    .await?;
                message
                    .reply(
                        &ctx.http,
                        format!(
                            "🔇 <@{}> telah di-mute selama **{}**.",
                            target,
                            Self::format_moderation_duration(duration_seconds)
                        ),
                    )
                    .await?;
            }
            AdminCommand::Unmute { target } => {
                if !self
                    .ensure_permission(
                        ctx,
                        message,
                        guild_id,
                        serenity::model::Permissions::MODERATE_MEMBERS,
                        "unmute member",
                    )
                    .await?
                {
                    return Ok(());
                }
                let mut member = guild_id.member(&ctx.http, UserId::new(target)).await?;
                member.enable_communication(&ctx.http).await?;
                message
                    .reply(&ctx.http, format!("🔊 <@{}> telah di-unmute.", target))
                    .await?;
            }
            AdminCommand::Kick { target } => {
                if !self
                    .ensure_permission(
                        ctx,
                        message,
                        guild_id,
                        serenity::model::Permissions::KICK_MEMBERS,
                        "kick member",
                    )
                    .await?
                {
                    return Ok(());
                }
                let member = guild_id.member(&ctx.http, UserId::new(target)).await?;
                member
                    .kick_with_reason(&ctx.http, &format!("Di-kick oleh {}", message.author.tag()))
                    .await?;
                message
                    .reply(
                        &ctx.http,
                        format!("👢 <@{}> telah di-kick dari server.", target),
                    )
                    .await?;
            }
            AdminCommand::Ban { target } => {
                if !self
                    .ensure_permission(
                        ctx,
                        message,
                        guild_id,
                        serenity::model::Permissions::BAN_MEMBERS,
                        "ban member",
                    )
                    .await?
                {
                    return Ok(());
                }
                guild_id
                    .ban_with_reason(
                        &ctx.http,
                        UserId::new(target),
                        0,
                        &format!("Di-ban oleh {}", message.author.tag()),
                    )
                    .await?;
                message
                    .reply(
                        &ctx.http,
                        format!("🔨 <@{}> telah di-ban dari server.", target),
                    )
                    .await?;
            }
            AdminCommand::Purge { amount } => {
                if !self
                    .ensure_permission(
                        ctx,
                        message,
                        guild_id,
                        serenity::model::Permissions::MANAGE_MESSAGES,
                        "menghapus pesan",
                    )
                    .await?
                {
                    return Ok(());
                }
                let _ = message.delete(&ctx.http).await;
                let messages = message
                    .channel_id
                    .messages(
                        &ctx.http,
                        serenity::builder::GetMessages::new().limit(amount as u8),
                    )
                    .await?;
                let ids: Vec<_> = messages.iter().map(|msg| msg.id).collect();
                if !ids.is_empty() {
                    message.channel_id.delete_messages(&ctx.http, ids).await?;
                }
                let confirmation = message
                    .channel_id
                    .say(
                        &ctx.http,
                        format!("🗑️ Berhasil menghapus **{}** pesan.", amount),
                    )
                    .await?;
                let http = ctx.http.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                    let _ = confirmation.delete(&http).await;
                });
            }
        }
        Ok(())
    }

    async fn handle_message(&self, ctx: &Context, message: Message) {
        if message.author.bot || message.content.is_empty() {
            return;
        }

        if let Some(guild_id) = message.guild_id {
            let display_name = message
                .member
                .as_ref()
                .and_then(|member| member.nick.as_deref())
                .or(message.author.global_name.as_deref());
            let avatar = message.author.face();
            let _ = self.storage.update_user_cache(
                &message.author.id.to_string(),
                &message.author.name,
                display_name,
                Some(&avatar),
            );
            let _ = self.storage.track_message(
                &guild_id.to_string(),
                &message.author.id.to_string(),
                &message.channel_id.to_string(),
                &message.content,
            );
        }

        let bot_id = ctx.cache.current_user().id;
        let mention_plain = format!("<@{}>", bot_id);
        let mention_nick = format!("<@!{}>", bot_id);
        if !message.content.contains(&mention_plain) && !message.content.contains(&mention_nick) {
            return;
        }

        let cleaned = message
            .content
            .replace(&mention_plain, "")
            .replace(&mention_nick, "")
            .trim()
            .to_string();
        if cleaned.is_empty() {
            return;
        }

        let target = message
            .mentions
            .iter()
            .find(|user| user.id != bot_id)
            .map(|user| user.id.get());
        if let Some(admin) = parse_admin_command(&cleaned, target) {
            if let Err(error) = self.handle_admin_command(ctx, &message, admin).await {
                tracing::warn!(error = %error, "admin command failed");
                let _ = message
                    .reply(&ctx.http, format!("❌ Error: {}", error))
                    .await;
            }
            return;
        }

        if cleaned.to_lowercase().contains("sehat") {
            if let Some(path) = crate::voice::asset_path("sehat.jpg") {
                if let Ok(file) = CreateAttachment::path(&path).await {
                    let _ = message
                        .channel_id
                        .send_message(
                            &ctx.http,
                            CreateMessage::new()
                                .content("gua sehat")
                                .add_file(file)
                                .reference_message(&message),
                        )
                        .await;
                    return;
                }
            }
            let _ = message.reply(&ctx.http, "gua sehat").await;
            return;
        }

        if let Some(interaction) = parse_interaction(&cleaned) {
            if let Err(error) = self
                .handle_fun_interaction(ctx, &message, interaction)
                .await
            {
                tracing::warn!(error = %error, "fun interaction failed");
            }
            return;
        }

        let jakarta_date = (chrono::Utc::now() + chrono::Duration::hours(7))
            .format("%Y-%m-%d")
            .to_string();
        let user_id = message.author.id.to_string();
        let is_admin = self.storage.is_admin(&user_id).unwrap_or(false);
        if !is_admin {
            match self
                .storage
                .check_and_increment_ai_quota(&user_id, &jakarta_date, 10)
            {
                Ok(false) => {
                    let _ = message
                        .reply(
                            &ctx.http,
                            "❌ Kuota AI kamu habis (maks 10/hari). Coba lagi besok.",
                        )
                        .await;
                    return;
                }
                Err(error) => tracing::warn!(error = %error, "AI quota check failed"),
                Ok(true) => {}
            }
        }

        let lower = cleaned.to_lowercase();
        if lower.contains("pp") {
            if let Err(error) = self.handle_pp_roast(ctx, &message, bot_id).await {
                tracing::warn!(error = %error, "PP roast failed");
                let _ = message
                    .reply(&ctx.http, "😅 Gagal roasting PP, AI-nya lagi error!")
                    .await;
            }
            return;
        }

        if lower.starts_with("roast ") {
            if let Some(target) = message.mentions.iter().find(|user| user.id != bot_id) {
                if let Err(error) = self.handle_roast_user(ctx, &message, target).await {
                    tracing::warn!(error = %error, "user roast failed");
                    let _ = message
                        .reply(&ctx.http, "😅 Gagal roasting, AI-nya lagi error!")
                        .await;
                }
                return;
            }
        }

        if let Err(error) = self.handle_ai_chat(ctx, &message, &cleaned).await {
            tracing::warn!(error = %error, "AI chat failed");
        }
    }

    async fn handle_voice_welcome(
        &self,
        ctx: &Context,
        guild_id: GuildId,
        channel: Option<ChannelId>,
        state: &VoiceState,
    ) {
        let Some(channel) = channel else { return };
        let Some(manager) = songbird::get(ctx).await else {
            return;
        };
        let Some(call) = manager.get(guild_id) else {
            return;
        };
        let same_channel = {
            let handler = call.lock().await;
            handler
                .current_channel()
                .map(|current| current.0.get() == channel.get())
                .unwrap_or(false)
        };
        if !same_channel {
            return;
        }

        let bot_id = ctx.cache.current_user().id;
        let is_bot = state
            .member
            .as_ref()
            .map(|member| member.user.bot)
            .unwrap_or(false);
        if is_bot && state.user_id != bot_id {
            return;
        }
        if is_bot
            && !self
                .storage
                .get_bot_welcome(&guild_id.to_string())
                .unwrap_or(false)
        {
            return;
        }

        let name = state
            .member
            .as_ref()
            .map(|member| member.display_name().to_string())
            .unwrap_or_else(|| state.user_id.to_string());
        let message = if is_bot {
            "Sayu dari Ngawi sudah datang!".to_string()
        } else {
            let templates = [
                format!("Halo {}, selamat datang!", name),
                format!("Wah, {} sudah datang!", name),
                format!("Hai {}!", name),
                format!("Selamat datang {}!", name),
                format!("Akhirnya {} join juga!", name),
            ];
            templates[(chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default() as usize)
                % templates.len()]
            .clone()
        };

        let this = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            if this
                .storage
                .get_bell_enabled(&guild_id.to_string())
                .unwrap_or(true)
            {
                if let Ok(file_name) = this.storage.get_bell_file_name(&guild_id.to_string()) {
                    if let Some(path) = crate::voice::asset_path(&file_name) {
                        let mut handler = call.lock().await;
                        handler.play_input(songbird::input::File::new(path).into());
                    }
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
            match this.generate_guild_tts(guild_id, &message).await {
                Ok(path) => {
                    let cleanup_path = path.clone();
                    {
                        let mut handler = call.lock().await;
                        handler.play_input(songbird::input::File::new(path).into());
                    }
                    tokio::spawn(async move {
                        tokio::time::sleep(std::time::Duration::from_secs(20)).await;
                        let _ = tokio::fs::remove_file(cleanup_path).await;
                    });
                }
                Err(error) => tracing::warn!(error = %error, "welcome TTS generation failed"),
            }
        });
    }

    async fn handle_voice_state(&self, ctx: &Context, old: Option<VoiceState>, new: VoiceState) {
        let Some(guild_id) = new.guild_id else { return };
        let guild = guild_id.to_string();
        let user = new.user_id.to_string();
        let old_channel = old.as_ref().and_then(|state| state.channel_id);
        let new_channel = new.channel_id;
        let joined_or_moved = new_channel.is_some() && old_channel != new_channel;

        if joined_or_moved {
            if let (Some(member), Some(channel)) = (new.member.as_ref(), new_channel) {
                if let Ok(Some(lock)) = self.storage.get_voice_lock(&guild, &channel.to_string()) {
                    let user_allowed = lock.allowed_users.iter().any(|id| id == &user);
                    let role_allowed = member
                        .roles
                        .iter()
                        .any(|role| lock.allowed_roles.iter().any(|id| id == &role.to_string()));
                    if !user_allowed && !role_allowed {
                        let _ = member.disconnect_from_voice(&ctx.http).await;
                        let _ = member.user.direct_message(&ctx.http, CreateMessage::new().content(format!("🔒 Kamu di-disconnect dari <#{}> karena channel sedang di-lock.", channel))).await;
                        return;
                    }
                }
            }
        }

        let own_voice_state = new.user_id == ctx.cache.current_user().id;
        if own_voice_state && old_channel != new_channel {
            if let Err(error) =
                crate::voice_continuity::remember_channel(&self.storage, guild_id, new_channel)
            {
                tracing::warn!(%error, %guild_id, "failed to save voice channel");
            }
        }
        let mut is_bot = own_voice_state;
        if let Some(member) = new
            .member
            .as_ref()
            .or(old.as_ref().and_then(|state| state.member.as_ref()))
        {
            is_bot |= member.user.bot;
            if !is_bot {
                let display_name = member
                    .nick
                    .as_deref()
                    .or(member.user.global_name.as_deref());
                let avatar = member.user.face();
                let _ = self.storage.update_user_cache(
                    &user,
                    &member.user.name,
                    display_name,
                    Some(&avatar),
                );
            }
        }

        if !is_bot {
            match (old_channel, new_channel) {
                (None, Some(channel)) => {
                    let _ = self.storage.voice_join(&guild, &user, &channel.to_string());
                }
                (Some(_), None) => {
                    let _ = self.storage.voice_leave(&guild, &user);
                }
                (Some(old_channel), Some(new_channel)) if old_channel != new_channel => {
                    let _ = self.storage.voice_leave(&guild, &user);
                    let _ = self
                        .storage
                        .voice_join(&guild, &user, &new_channel.to_string());
                }
                _ => {}
            }
        }

        if joined_or_moved {
            self.handle_voice_welcome(ctx, guild_id, new_channel, &new)
                .await;
        }
    }

    async fn send_audit(
        &self,
        ctx: &Context,
        guild_id: GuildId,
        title: &str,
        description: &str,
        color: u32,
    ) {
        let Ok(Some(channel)) = self.storage.get_audit_log_channel(&guild_id.to_string()) else {
            return;
        };
        let Ok(channel_id) = channel.parse::<u64>() else {
            return;
        };
        let embed = embed(title, description, color);
        let _ = ChannelId::new(channel_id)
            .send_message(&ctx.http, CreateMessage::new().embed(embed))
            .await;
    }
}

#[async_trait]
impl EventHandler for Handler {
    async fn ready(&self, ctx: Context, ready: Ready) {
        tracing::info!("Ready! Logged in as {}", ready.user.name);
        let logic = self
            .storage
            .get_setting("ai_logic")
            .unwrap_or_else(|_| "flash".to_string());
        ctx.set_activity(Some(serenity::gateway::ActivityData::playing(
            logic_activity(&logic),
        )));

        if std::env::var("REGISTER_COMMANDS")
            .map(|value| value == "true" || value == "1")
            .unwrap_or(false)
        {
            match crate::commands::register_commands(&ctx.http, self.config.guild_id).await {
                Ok(commands) => {
                    tracing::info!(count = commands.len(), "registered application commands")
                }
                Err(error) => {
                    tracing::warn!(error = %error, "application command registration failed")
                }
            }
        }
    }

    async fn interaction_create(&self, ctx: Context, interaction: Interaction) {
        match interaction {
            Interaction::Command(command) => self.handle_command(&ctx, command).await,
            Interaction::Modal(modal) => {
                if modal.data.custom_id.starts_with("reply_modal_") {
                    if let Err(error) = self.handle_reply_modal(&ctx, &modal).await {
                        tracing::warn!(error = %error, "reply modal failed");
                        let _ = modal
                            .create_response(
                                &ctx.http,
                                response_message(format!("❌ Gagal kirim reply: {}", error), true),
                            )
                            .await;
                    }
                }
            }
            Interaction::Component(component) => {
                if let Some(page) = component
                    .data
                    .custom_id
                    .strip_prefix(QUEUE_PAGE_PREFIX)
                    .and_then(|page| page.parse::<usize>().ok())
                {
                    if let Err(error) = self.handle_music_queue_page(&ctx, &component, page).await {
                        tracing::warn!(error = %error, "music queue page failed");
                        let _ = component
                            .create_response(
                                &ctx.http,
                                response_message("❌ Gagal membaca antrean lagu.", true),
                            )
                            .await;
                    }
                } else if component.data.custom_id == QUEUE_CLEAR_ID {
                    if let Err(error) = self.handle_music_queue_clear(&ctx, &component).await {
                        tracing::warn!(error = %error, "music queue clear failed");
                        let _ = component
                            .create_response(
                                &ctx.http,
                                response_message("❌ Gagal mengosongkan antrean lagu.", true),
                            )
                            .await;
                    }
                } else if let Some(action) = component
                    .data
                    .custom_id
                    .strip_prefix(music_controls::CONTROL_PREFIX)
                {
                    if let Err(error) = self.handle_music_button(&ctx, &component, action).await {
                        tracing::warn!(error = %error, "music button failed");
                        let _ = component
                            .create_response(
                                &ctx.http,
                                response_message("❌ Gagal mengontrol musik.", true),
                            )
                            .await;
                    }
                } else if component.data.custom_id == admin_tools::CLEAR_CONFIRM_ID
                    || component.data.custom_id == admin_tools::CLEAR_CANCEL_ID
                {
                    if let Err(error) = self.handle_analytics_clear(&ctx, &component).await {
                        tracing::warn!(error = %error, "analytics clear failed");
                        let _ = component
                            .create_response(
                                &ctx.http,
                                response_message("❌ Gagal menghapus data analytics.", true),
                            )
                            .await;
                    }
                } else if component.data.custom_id.starts_with("poll_") {
                    let action = component.data.custom_id.clone();
                    if let Err(error) = self.handle_poll_button(&ctx, &component, &action).await {
                        tracing::warn!(error = %error, "poll button failed");
                        let _ = component
                            .create_response(
                                &ctx.http,
                                response_message("❌ Gagal memproses poll.", true),
                            )
                            .await;
                    }
                } else if let Some(page) = changelog_target_page(&component.data.custom_id) {
                    if let Err(error) = self.handle_changelog_page(&ctx, &component, page).await {
                        tracing::warn!(error = %error, "changelog page failed");
                        let _ = component
                            .create_response(
                                &ctx.http,
                                response_message("❌ Gagal mengambil data changelog.", true),
                            )
                            .await;
                    }
                } else if let ComponentInteractionDataKind::StringSelect { values } =
                    &component.data.kind
                {
                    if let Some(selected) = values.first() {
                        let result = match component.data.custom_id.as_str() {
                            "voice_select" => {
                                self.handle_voice_select(&ctx, &component, selected).await
                            }
                            "soundboard_select" => {
                                self.handle_soundboard_select(&ctx, &component, selected)
                                    .await
                            }
                            _ => Ok(()),
                        };
                        if let Err(error) = result {
                            tracing::warn!(error = %error, custom_id = %component.data.custom_id, "component interaction failed");
                        }
                    }
                }
            }
            _ => {}
        }
    }

    async fn message(&self, ctx: Context, message: Message) {
        self.handle_message(&ctx, message).await;
    }

    async fn voice_state_update(&self, ctx: Context, old: Option<VoiceState>, new: VoiceState) {
        self.handle_voice_state(&ctx, old, new).await;
    }

    async fn message_delete(
        &self,
        ctx: Context,
        channel_id: ChannelId,
        deleted_message_id: serenity::model::id::MessageId,
        guild_id: Option<GuildId>,
    ) {
        if let Some(guild_id) = guild_id {
            self.send_audit(
                &ctx,
                guild_id,
                "🗑️ Message Deleted",
                &format!(
                    "Message `{}` dihapus di <#{}>.",
                    deleted_message_id, channel_id
                ),
                0xff5555,
            )
            .await;
        }
    }

    async fn message_update(
        &self,
        ctx: Context,
        old_if_available: Option<Message>,
        _new: Option<Message>,
        event: serenity::model::event::MessageUpdateEvent,
    ) {
        let Some(guild_id) = event.guild_id else {
            return;
        };
        let old_content = old_if_available
            .map(|message| message.content)
            .unwrap_or_else(|| "(not cached)".to_string());
        let new_content = event.content.unwrap_or_else(|| "(no content)".to_string());
        if old_content == new_content {
            return;
        }
        self.send_audit(
            &ctx,
            guild_id,
            "✏️ Message Edited",
            &format!(
                "Message `{}` di-edit di <#{}>.\n\n**Before:** {}\n**After:** {}",
                event.id,
                event.channel_id,
                old_content.chars().take(300).collect::<String>(),
                new_content.chars().take(300).collect::<String>()
            ),
            0xffaa00,
        )
        .await;
    }

    async fn guild_create(
        &self,
        ctx: Context,
        guild: serenity::model::guild::Guild,
        is_new: Option<bool>,
    ) {
        if is_new != Some(true) {
            crate::voice_continuity::restore_channel(&self.storage, &ctx, &guild).await;
            return;
        }
        tracing::info!(name = %guild.name, id = %guild.id, members = guild.member_count, owner = %guild.owner_id, "joined new server");
        let Some(channel) = guild.system_channel_id else {
            return;
        };
        let avatar = ctx.cache.current_user().face();
        let welcome = CreateEmbed::new()
            .color(0xa200ff)
            .title("👋 Halo! Terima kasih sudah mengundang saya!")
            .description("Saya adalah bot serbaguna dengan berbagai fitur menarik.")
            .field(
                "🚀 Mulai Cepat",
                "Ketik `/cmd` untuk melihat daftar perintah yang tersedia.",
                false,
            )
            .field(
                "🎵 Music",
                "Gunakan `/play` untuk memutar musik di voice channel.",
                false,
            )
            .field(
                "🤖 AI Chat",
                "Mention saya untuk berbicara dengan AI!",
                false,
            )
            .field(
                "⚙️ Konfigurasi",
                "Admin server dapat menggunakan `/logic` untuk mengatur AI model.",
                false,
            )
            .thumbnail(avatar)
            .footer(serenity::builder::CreateEmbedFooter::new(format!(
                "Server: {}",
                guild.name
            )))
            .timestamp(serenity::model::Timestamp::now());
        // Missing SendMessages permission just surfaces as an error here.
        if let Err(error) = channel
            .send_message(&ctx.http, CreateMessage::new().embed(welcome))
            .await
        {
            tracing::warn!(error = %error, "failed to send guild welcome message");
        }
    }

    async fn guild_member_addition(
        &self,
        ctx: Context,
        new_member: serenity::model::guild::Member,
    ) {
        self.send_audit(
            &ctx,
            new_member.guild_id,
            "📥 Member Joined",
            &format!("<@{}> joined the server.", new_member.user.id),
            0x00ff88,
        )
        .await;
    }

    async fn guild_member_removal(
        &self,
        ctx: Context,
        guild_id: GuildId,
        user: serenity::model::user::User,
        _member: Option<serenity::model::guild::Member>,
    ) {
        self.send_audit(
            &ctx,
            guild_id,
            "📤 Member Left",
            &format!("**{}** (`{}`) left or was removed.", user.tag(), user.id),
            0xff5555,
        )
        .await;
    }

    async fn guild_ban_addition(
        &self,
        ctx: Context,
        guild_id: GuildId,
        banned_user: serenity::model::user::User,
    ) {
        self.send_audit(
            &ctx,
            guild_id,
            "🔨 Member Banned",
            &format!(
                "**{}** (`{}`) was banned.",
                banned_user.tag(),
                banned_user.id
            ),
            0xff0000,
        )
        .await;
    }

    async fn guild_ban_removal(
        &self,
        ctx: Context,
        guild_id: GuildId,
        unbanned_user: serenity::model::user::User,
    ) {
        self.send_audit(
            &ctx,
            guild_id,
            "🕊️ Member Unbanned",
            &format!(
                "**{}** (`{}`) was unbanned.",
                unbanned_user.tag(),
                unbanned_user.id
            ),
            0x00ff88,
        )
        .await;
    }
}

#[cfg(test)]
mod changelog_tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn changelog_buttons_have_unique_ids_and_route_to_the_correct_pages() {
        assert!(changelog_rows(0, 1).is_empty());
        for pages in 2..=10 {
            for page in 0..pages {
                let rows = serde_json::to_value(changelog_rows(page, pages)).unwrap();
                let buttons = rows[0]["components"].as_array().unwrap();
                let ids: HashSet<_> = buttons
                    .iter()
                    .map(|button| button["custom_id"].as_str().unwrap())
                    .collect();
                assert_eq!(buttons.len(), 5);
                assert_eq!(ids.len(), buttons.len(), "page {page} of {pages}");

                let targets: Vec<_> = buttons
                    .iter()
                    .map(|button| changelog_target_page(button["custom_id"].as_str().unwrap()))
                    .collect();
                assert_eq!(
                    targets,
                    [
                        Some(0),
                        Some(page.saturating_sub(1)),
                        None,
                        Some(page + 1),
                        Some(pages - 1),
                    ]
                );
                assert_eq!(buttons[0]["disabled"], page == 0);
                assert_eq!(buttons[1]["disabled"], page == 0);
                assert_eq!(buttons[2]["disabled"], true);
                assert_eq!(buttons[3]["disabled"], page + 1 == pages);
                assert_eq!(buttons[4]["disabled"], page + 1 == pages);
            }
        }
        assert_eq!(changelog_target_page("changelog:2"), Some(2));
    }
}

#[cfg(test)]
mod music_queue_tests {
    use super::*;
    use songbird::{tracks::Track, Driver};

    fn driver_with_songs(count: usize) -> Driver {
        let mut driver = Driver::default();
        for index in 0..count {
            let meta = MusicTrackMeta {
                title: format!("Lagu {index}"),
                url: None,
                requester: (index + 100).to_string(),
                duration: None,
                thumbnail: None,
            };
            driver.enqueue_with_preload(
                Track::new_with_data(Vec::<u8>::new().into(), Arc::new(meta)),
                None,
            );
        }
        driver
    }

    #[test]
    fn now_playing_shows_state_and_position() {
        let playing = now_playing_text("Lagu", Duration::from_secs(65), false);
        assert_eq!(playing, "🎶 **Sedang diputar**\nLagu\nPosisi: `1:05`");
        let paused = now_playing_text("Lagu", Duration::from_secs(5), true);
        assert!(paused.starts_with("⏸️ **Dijeda**"));
        assert!(paused.ends_with("`0:05`"));
    }

    #[tokio::test]
    async fn queue_pages_keep_song_numbers_and_adjust_after_the_queue_shrinks() {
        let driver = driver_with_songs(13);
        let tracks = driver.queue().current_queue();
        let first = serde_json::to_value(music_queue_message(&tracks, 0)).unwrap();
        let second = serde_json::to_value(music_queue_message(&tracks, 1)).unwrap();
        let description = second["embeds"][0]["description"].as_str().unwrap();
        assert!(description.contains("Sedang diputar** Lagu 0"));
        assert!(description.contains("**11.** Lagu 11"));
        assert!(description.contains("**12.** Lagu 12"));
        assert!(!description.contains("**10.** Lagu 10"));
        assert_eq!(first["components"][0]["components"][0]["disabled"], true);
        assert_eq!(
            first["components"][0]["components"][1]["custom_id"],
            "music_queue:1"
        );
        assert_eq!(second["components"][0]["components"][1]["disabled"], true);

        let shortened = serde_json::to_value(music_queue_message(&tracks[..2], 1)).unwrap();
        assert!(shortened["embeds"][0]["description"]
            .as_str()
            .unwrap()
            .contains("**1.** Lagu 1"));
        let shortened_rows = shortened["components"].as_array().unwrap();
        assert_eq!(shortened_rows.len(), 1);
        assert_eq!(
            shortened_rows[0]["components"][0]["custom_id"],
            "music_queue_clear"
        );
        assert_eq!(shortened_rows[0]["components"][0]["disabled"], false);
        let empty = serde_json::to_value(music_queue_message(&[], 0)).unwrap();
        assert_eq!(empty["components"], serde_json::json!([]));
    }

    #[tokio::test]
    async fn only_requester_or_dj_can_remove_waiting_songs() {
        let driver = driver_with_songs(4);
        let queue = driver.queue();
        let before = queue.current_queue();
        assert!(remove_queued_song(queue, 0, "100", true).is_err());
        assert!(remove_queued_song(queue, 1, "102", false).is_err());
        assert!(remove_queued_song(queue, 4, "102", true).is_err());
        assert_eq!(queue.len(), 4);

        let removed = remove_queued_song(queue, 2, "102", false).unwrap();
        assert_eq!(removed.uuid(), before[2].uuid());
        let removed = remove_queued_song(queue, 2, "999", true).unwrap();
        assert_eq!(removed.uuid(), before[3].uuid());
        let remaining = queue.current_queue();
        assert_eq!(remaining.len(), 2);
        assert_eq!(remaining[0].uuid(), before[0].uuid());
        assert_eq!(remaining[1].uuid(), before[1].uuid());
    }

    #[tokio::test]
    async fn clear_queue_keeps_now_playing_and_respects_ownership() {
        let driver = driver_with_songs(4);
        let queue = driver.queue();
        // Lagu 0 (requester 100) sedang diputar; menunggu: 101, 102, 103.
        assert!(clear_queued_songs(queue, "101", false).is_err());
        assert_eq!(queue.len(), 4);

        let cleared = clear_queued_songs(queue, "999", true).unwrap();
        assert_eq!(cleared, 3);
        assert_eq!(queue.len(), 1);
        let current = queue.current().unwrap();
        assert_eq!(current.data::<MusicTrackMeta>().requester, "100");
        assert!(clear_queued_songs(queue, "100", true).is_err());

        // Lagu yang sedang diputar tidak menghalangi clear antrean milik sendiri.
        let mut driver = Driver::default();
        for requester in ["boss", "u1", "u1"] {
            let meta = MusicTrackMeta {
                title: format!("Lagu {requester}"),
                url: None,
                requester: requester.to_string(),
                duration: None,
                thumbnail: None,
            };
            driver.enqueue_with_preload(
                Track::new_with_data(Vec::<u8>::new().into(), Arc::new(meta)),
                None,
            );
        }
        let queue = driver.queue();
        assert_eq!(clear_queued_songs(queue, "u1", false).unwrap(), 2);
        assert_eq!(queue.len(), 1);
    }
}
