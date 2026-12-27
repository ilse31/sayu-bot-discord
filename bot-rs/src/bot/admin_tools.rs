//! `/analytics test ...` and the providers of `/dashboard`.

use serenity::model::Permissions;

use super::*;

pub(super) const CLEAR_CONFIRM_ID: &str = "analytics_clear_confirm";
pub(super) const CLEAR_CANCEL_ID: &str = "analytics_clear_cancel";

fn has_permission(permissions: Option<Permissions>, needed: Permissions) -> bool {
    permissions.is_some_and(|granted| granted.administrator() || granted.contains(needed))
}

impl Handler {
    /// Returns true when the caller may run this analytics subcommand.
    pub(super) fn may_run_analytics(command: &CommandInteraction, action: &str) -> bool {
        let needed = match action {
            "stats" | "leaderboard" => return true,
            "seed" | "clear" | "preview" => Permissions::ADMINISTRATOR,
            _ => Permissions::MANAGE_GUILD,
        };
        let granted = command.member.as_ref().and_then(|m| m.permissions);
        has_permission(granted, needed)
    }

    pub(super) async fn handle_analytics_test(
        &self,
        ctx: &Context,
        command: &CommandInteraction,
        guild_id: GuildId,
        action: &str,
        options: &[CommandDataOption],
    ) -> Result<()> {
        let guild = guild_id.to_string();
        match action {
            "seed" => {
                command.defer_ephemeral(&ctx.http).await?;
                let users = integer_option(options, "users").unwrap_or(10).clamp(1, 50);
                let days = integer_option(options, "days").unwrap_or(7).clamp(1, 30);
                // Real members make the report readable; dummy ids fill the rest.
                let mut ids = guild_id
                    .members(&ctx.http, Some(users as u64), None)
                    .await
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|member| !member.user.bot)
                    .map(|member| member.user.id.to_string())
                    .collect::<Vec<_>>();
                ids.extend((ids.len()..users as usize).map(|n| format!("dummy_user_{}", n + 1)));
                let (messages, voice) = self.storage.seed_analytics(&guild, &ids, days)?;
                let text = format!(
                    "👥 Users: `{}`\n📅 Days: `{days}`\n💬 Messages: `{messages}`\n🎙️ Voice sessions: `{voice}`\n\nHapus dengan `/analytics test clear`.",
                    ids.len()
                );
                command
                    .edit_response(
                        &ctx.http,
                        EditInteractionResponse::new().embed(embed(
                            "🧪 Test data dibuat",
                            &text,
                            0x00ff00,
                        )),
                    )
                    .await?;
            }
            "clear" => {
                let (messages, voice) = self.storage.analytics_counts(&guild)?;
                if messages == 0 && voice == 0 {
                    return self
                        .respond(ctx, command, "⚠️ Tidak ada data untuk dihapus.", true)
                        .await;
                }
                let text = format!(
                    "Ini menghapus **SEMUA** data analytics server ini, bukan cuma data test.\n💬 Messages: `{messages}`\n🎙️ Voice sessions: `{voice}`\n\nTidak bisa dibatalkan."
                );
                let buttons = CreateActionRow::Buttons(vec![
                    CreateButton::new(CLEAR_CONFIRM_ID)
                        .label("Ya, hapus semua")
                        .style(serenity::all::ButtonStyle::Danger),
                    CreateButton::new(CLEAR_CANCEL_ID)
                        .label("Batal")
                        .style(serenity::all::ButtonStyle::Secondary),
                ]);
                command
                    .create_response(
                        &ctx.http,
                        CreateInteractionResponse::Message(
                            CreateInteractionResponseMessage::new()
                                .embed(embed("⚠️ Konfirmasi hapus data", &text, 0xff0000))
                                .components(vec![buttons])
                                .ephemeral(true),
                        ),
                    )
                    .await?;
            }
            _ => {
                command.defer_ephemeral(&ctx.http).await?;
                let report = crate::report::build_weekly_report(
                    &self.storage,
                    self.config.mimo_key.as_deref(),
                    &guild,
                )
                .await?;
                command
                    .edit_response(&ctx.http, EditInteractionResponse::new().embed(report))
                    .await?;
            }
        }
        Ok(())
    }

    pub(super) async fn handle_analytics_clear(
        &self,
        ctx: &Context,
        component: &ComponentInteraction,
    ) -> Result<()> {
        let guild_id = component
            .guild_id
            .ok_or_else(|| anyhow!("component must be used in a guild"))?;
        let granted = component.member.as_ref().and_then(|m| m.permissions);
        let text = if component.data.custom_id != CLEAR_CONFIRM_ID {
            "❌ Dibatalkan.".to_string()
        } else if !has_permission(granted, Permissions::ADMINISTRATOR) {
            "❌ Hanya Administrator yang bisa menghapus data.".to_string()
        } else {
            let (messages, voice) = self.storage.clear_analytics(&guild_id.to_string())?;
            format!("✅ Dihapus: {messages} messages dan {voice} voice sessions.")
        };
        component
            .create_response(
                &ctx.http,
                CreateInteractionResponse::UpdateMessage(
                    CreateInteractionResponseMessage::new()
                        .content(text)
                        .embeds(Vec::new())
                        .components(Vec::new()),
                ),
            )
            .await?;
        Ok(())
    }

    pub(super) async fn handle_dashboard(
        &self,
        ctx: &Context,
        command: &CommandInteraction,
    ) -> Result<()> {
        match string_option(&command.data.options, "provider") {
            Some("elevenlabs") => {
                command.defer_ephemeral(&ctx.http).await?;
                let response = match elevenlabs_usage().await {
                    Ok(text) => EditInteractionResponse::new().embed(embed(
                        "🎙️ ElevenLabs",
                        &text,
                        0x00d4aa,
                    )),
                    Err(error) => EditInteractionResponse::new().content(format!("❌ {error}")),
                };
                command.edit_response(&ctx.http, response).await?;
                Ok(())
            }
            Some("embedez") => {
                let status = if self.config.embedez_key.is_some() {
                    "✅ API key terpasang"
                } else {
                    "❌ `EMBEDEZ_API_KEY` belum diisi"
                };
                let text = format!(
                    "{status}\nPemakaian hanya bisa dilihat di [dashboard EmbedEZ](https://embedez.com/profile/dashboard)."
                );
                self.respond_embed(ctx, command, "🎬 EmbedEZ", &text, 0x00ff88, true)
                    .await
            }
            _ => self.handle_botinfo(ctx, command).await,
        }
    }
}

async fn elevenlabs_usage() -> Result<String> {
    let key = std::env::var("ELEVENLABS_API_KEY")
        .ok()
        .filter(|key| !key.is_empty())
        .ok_or_else(|| anyhow!("`ELEVENLABS_API_KEY` belum diisi"))?;
    let data: serde_json::Value = reqwest::Client::new()
        .get("https://api.elevenlabs.io/v1/user/subscription")
        .header("xi-api-key", key)
        .timeout(Duration::from_secs(15))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let used = data["character_count"].as_u64().unwrap_or_default();
    let limit = data["character_limit"].as_u64().unwrap_or_default();
    let reset = data["next_character_count_reset_unix"]
        .as_i64()
        .map_or_else(|| "?".to_string(), |at| format!("<t:{at}:R>"));
    Ok(format!(
        "💳 Tier: `{}`\n📈 Karakter: **{used}** / **{limit}**\n🔄 Reset: {reset}",
        data["tier"].as_str().unwrap_or("?")
    ))
}
