use std::sync::Arc;
use std::time::Duration;

use chrono::{Datelike, Timelike};
use serenity::builder::{CreateEmbed, CreateMessage};
use serenity::http::Http;
use serenity::model::id::{ChannelId, GuildId, RoleId, UserId};

use crate::storage::Storage;
use crate::weather::{format_weather_message, get_weather};
use crate::xbox::{
    data_signature, fetch_deals, fetch_free_games, fetch_gamepass, format_deals, format_free,
    format_gamepass,
};

fn parse_channel(id: &str) -> Option<ChannelId> {
    id.parse::<u64>().ok().map(ChannelId::new)
}

pub fn start_weather_scheduler(http: Arc<Http>, storage: Storage) {
    tokio::spawn(async move {
        // shortcut: ticks hourly from process start rather than cron-exactly at minute 00, upgrade if exact timing matters.
        let mut interval = tokio::time::interval(Duration::from_secs(3600));
        loop {
            interval.tick().await;
            let hour = chrono::Local::now().hour() as i64;
            let configs = match storage.all_weather_configs() {
                Ok(configs) => configs,
                Err(error) => {
                    tracing::warn!(error = %error, "failed to load weather configs");
                    continue;
                }
            };

            for config in configs
                .into_iter()
                .filter(|config| config.send_hour == hour)
            {
                let Some(channel) = parse_channel(&config.channel_id) else {
                    continue;
                };
                match get_weather(&config.location).await {
                    Ok(Some(report)) => {
                        let message = format_weather_message(&report);
                        let embed = CreateEmbed::new()
                            .description(message)
                            .colour(0x00a8ff)
                            .footer(serenity::builder::CreateEmbedFooter::new(
                                "Powered by Open-Meteo",
                            ));
                        if let Err(error) = channel
                            .send_message(&http, CreateMessage::new().embed(embed))
                            .await
                        {
                            tracing::warn!(error = %error, channel = %config.channel_id, "failed to send weather update");
                        }
                    }
                    Ok(None) => {
                        tracing::warn!(location = %config.location, "weather location no longer resolves")
                    }
                    Err(error) => {
                        tracing::warn!(error = %error, location = %config.location, "weather fetch failed")
                    }
                }
            }
        }
    });
}

pub fn start_poll_scheduler(http: Arc<Http>, storage: Storage) {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(60));
        loop {
            interval.tick().await;
            let expired = match storage.expired_polls(chrono::Utc::now().timestamp()) {
                Ok(expired) => expired,
                Err(error) => {
                    tracing::warn!(error = %error, "failed to load expired polls");
                    continue;
                }
            };
            for (message_id, channel_id) in expired {
                let (Some(channel), Ok(id)) =
                    (parse_channel(&channel_id), message_id.parse::<u64>())
                else {
                    let _ = storage.delete_poll(&message_id);
                    continue;
                };
                let result = match channel.message(&http, id).await {
                    Ok(message) => crate::bot::close_poll(&http, &storage, &message).await,
                    // Pesan/channel sudah dihapus atau bot kehilangan akses: buang datanya saja.
                    Err(serenity::Error::Http(error))
                        if matches!(
                            error.status_code().map(|code| code.as_u16()),
                            Some(403 | 404)
                        ) =>
                    {
                        storage.delete_poll(&message_id)
                    }
                    Err(error) => Err(error.into()),
                };
                if let Err(error) = result {
                    tracing::warn!(error = %error, message = %message_id, "failed to close poll");
                }
            }
        }
    });
}

pub fn start_birthday_scheduler(http: Arc<Http>, storage: Storage) {
    tokio::spawn(async move {
        // shortcut: hourly tick like weather; last_announced_on prevents duplicates across restarts.
        let mut interval = tokio::time::interval(Duration::from_secs(3600));
        loop {
            interval.tick().await;
            let now = chrono::Local::now();
            let today = now.date_naive();

            match storage.birthday_roles_to_remove(today) {
                Ok(expired) => {
                    for (guild_id, user_id, role_id) in expired {
                        if let (Ok(guild), Ok(user), Ok(role)) = (
                            guild_id.parse::<u64>(),
                            user_id.parse::<u64>(),
                            role_id.parse::<u64>(),
                        ) {
                            if let Err(error) = http
                                .remove_member_role(
                                    GuildId::new(guild),
                                    UserId::new(user),
                                    RoleId::new(role),
                                    Some("Hari ulang tahun selesai"),
                                )
                                .await
                            {
                                tracing::warn!(error = %error, user = %user_id, "failed to remove birthday role");
                            }
                        }
                        // Dibersihkan walau gagal (member keluar/role dihapus) supaya tidak dicoba terus.
                        let _ = storage.clear_birthday_role(&guild_id, &user_id);
                    }
                }
                Err(error) => tracing::warn!(error = %error, "failed to load birthday roles"),
            }

            let due = match storage.due_birthdays(today, now.hour() as i64) {
                Ok(due) => due,
                Err(error) => {
                    tracing::warn!(error = %error, "failed to load birthdays");
                    continue;
                }
            };
            for birthday in due {
                let Some(channel) = parse_channel(&birthday.channel_id) else {
                    continue;
                };
                let age = birthday
                    .year
                    .map(|year| format!(" yang ke-**{}**", today.year() - year))
                    .unwrap_or_default();
                let embed = CreateEmbed::new()
                    .title("🎂 Selamat Ulang Tahun!")
                    .description(format!(
                        "Selamat ulang tahun{} <@{}>! 🎉\nSemoga panjang umur, sehat selalu, dan makin sukses. 🥳",
                        age, birthday.user_id
                    ))
                    .colour(0xff69b4);
                if let Err(error) = channel
                    .send_message(
                        &http,
                        CreateMessage::new()
                            .content(format!("<@{}>", birthday.user_id))
                            .embed(embed),
                    )
                    .await
                {
                    tracing::warn!(error = %error, channel = %birthday.channel_id, "failed to send birthday message");
                    continue;
                }
                let mut assigned = None;
                if let (Some(role_id), Ok(guild), Ok(user)) = (
                    birthday.role_id.as_deref(),
                    birthday.guild_id.parse::<u64>(),
                    birthday.user_id.parse::<u64>(),
                ) {
                    if let Ok(role) = role_id.parse::<u64>() {
                        match http
                            .add_member_role(
                                GuildId::new(guild),
                                UserId::new(user),
                                RoleId::new(role),
                                Some("Ulang tahun"),
                            )
                            .await
                        {
                            Ok(()) => assigned = Some(role_id),
                            Err(error) => {
                                tracing::warn!(error = %error, user = %birthday.user_id, "failed to add birthday role")
                            }
                        }
                    }
                }
                let _ = storage.mark_birthday_announced(
                    &birthday.guild_id,
                    &birthday.user_id,
                    today,
                    assigned,
                );
            }
        }
    });
}

pub fn start_xbox_scheduler(http: Arc<Http>, storage: Storage) {
    tokio::spawn(async move {
        // shortcut: checks once per hour and posts at local 00/06/12/18, upgrade if cron-exact scheduling matters.
        let mut interval = tokio::time::interval(Duration::from_secs(3600));
        loop {
            interval.tick().await;
            if chrono::Local::now().hour() % 6 != 0 {
                continue;
            }
            let configs = match storage.all_xbox_configs() {
                Ok(configs) => configs,
                Err(error) => {
                    tracing::warn!(error = %error, "failed to load xbox configs");
                    continue;
                }
            };

            for config in configs {
                let Some(channel) = parse_channel(&config.channel_id) else {
                    continue;
                };
                let mention = config
                    .role_id
                    .as_ref()
                    .map(|role| format!("<@&{}>", role))
                    .unwrap_or_default();

                if config.enable_deals {
                    if let Ok(games) = fetch_deals().await {
                        let signature = data_signature(
                            &games
                                .iter()
                                .map(|game| {
                                    if game.id.is_empty() {
                                        game.title.clone()
                                    } else {
                                        game.id.clone()
                                    }
                                })
                                .collect::<Vec<_>>(),
                        );
                        if !signature.is_empty()
                            && Some(&signature) != config.last_posted_deals.as_ref()
                        {
                            let embed = CreateEmbed::new()
                                .title("🎮 Xbox Deals - Diskon Game!")
                                .description(format_deals(&games))
                                .colour(0x107c10);
                            if channel
                                .send_message(
                                    &http,
                                    CreateMessage::new().content(&mention).embed(embed),
                                )
                                .await
                                .is_ok()
                            {
                                let _ = storage.update_xbox_last_posted(
                                    &config.guild_id,
                                    "deals",
                                    &signature,
                                );
                            }
                        }
                    }
                }

                if config.enable_free {
                    if let Ok(games) = fetch_free_games().await {
                        let signature = data_signature(
                            &games
                                .iter()
                                .map(|game| {
                                    if game.id.is_empty() {
                                        game.title.clone()
                                    } else {
                                        game.id.clone()
                                    }
                                })
                                .collect::<Vec<_>>(),
                        );
                        if !signature.is_empty()
                            && Some(&signature) != config.last_posted_free.as_ref()
                        {
                            let embed = CreateEmbed::new()
                                .title("🆓 Xbox Free Play Days - Gratis!")
                                .description(format_free(&games))
                                .colour(0x0078d4);
                            if channel
                                .send_message(
                                    &http,
                                    CreateMessage::new().content(&mention).embed(embed),
                                )
                                .await
                                .is_ok()
                            {
                                let _ = storage.update_xbox_last_posted(
                                    &config.guild_id,
                                    "free",
                                    &signature,
                                );
                            }
                        }
                    }
                }

                if config.enable_gamepass {
                    if let Ok((new_games, leaving)) = fetch_gamepass().await {
                        let ids = new_games
                            .iter()
                            .chain(leaving.iter())
                            .map(|game| {
                                if game.id.is_empty() {
                                    game.title.clone()
                                } else {
                                    game.id.clone()
                                }
                            })
                            .collect::<Vec<_>>();
                        let signature = data_signature(&ids);
                        if !signature.is_empty()
                            && Some(&signature) != config.last_posted_gamepass.as_ref()
                        {
                            let embed = CreateEmbed::new()
                                .title("🎯 Xbox Game Pass Update!")
                                .description(format_gamepass(&new_games, &leaving))
                                .colour(0x9b1d20);
                            if channel
                                .send_message(
                                    &http,
                                    CreateMessage::new().content(&mention).embed(embed),
                                )
                                .await
                                .is_ok()
                            {
                                let _ = storage.update_xbox_last_posted(
                                    &config.guild_id,
                                    "gamepass",
                                    &signature,
                                );
                            }
                        }
                    }
                }

                tokio::time::sleep(Duration::from_secs(2)).await;
            }
        }
    });
}

pub fn start_analytics_scheduler(http: Arc<Http>, storage: Storage, mimo_key: Option<String>) {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(3600));
        loop {
            interval.tick().await;
            let now = chrono::Local::now();
            let weekday = now.weekday().num_days_from_sunday() as i64;
            let hour = now.hour() as i64;
            let configs = match storage.all_analytics_configs() {
                Ok(configs) => configs,
                Err(error) => {
                    tracing::warn!(error = %error, "failed to load analytics configs");
                    continue;
                }
            };

            for config in configs
                .into_iter()
                .filter(|config| config.send_day == weekday && config.send_hour == hour)
            {
                let Some(channel) = parse_channel(&config.channel_id) else {
                    continue;
                };
                match crate::report::build_weekly_report(
                    &storage,
                    mimo_key.as_deref(),
                    &config.guild_id,
                )
                .await
                {
                    Ok(embed) => {
                        if let Err(error) = channel
                            .send_message(&http, CreateMessage::new().embed(embed))
                            .await
                        {
                            tracing::warn!(error = %error, channel = %config.channel_id, "failed to send analytics report");
                        }
                    }
                    Err(error) => {
                        tracing::warn!(error = %error, channel = %config.channel_id, "failed to build analytics report");
                    }
                }
            }
        }
    });
}
