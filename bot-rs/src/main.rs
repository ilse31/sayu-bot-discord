use std::time::Instant;

use sayu_bot_rs::bot::Handler;
use sayu_bot_rs::config::Config;
use sayu_bot_rs::music::Lavalink;
use sayu_bot_rs::scheduler::{
    start_analytics_scheduler, start_birthday_scheduler, start_poll_scheduler,
    start_weather_scheduler, start_xbox_scheduler,
};
use sayu_bot_rs::storage::Storage;
use serenity::prelude::GatewayIntents;
use songbird::serenity::SerenityInit;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt::init();

    let config = Config::from_env()?;
    if config.token.is_empty() {
        anyhow::bail!("CRITICAL: Discord token is missing. Check .env or environment variables.");
    }

    if std::env::args().nth(1).as_deref() == Some("--register-commands") {
        let http = serenity::http::Http::new(&config.token);
        http.set_application_id(http.get_current_application_info().await?.id);
        let commands = sayu_bot_rs::commands::register_commands(&http, config.guild_id).await?;
        let names = commands
            .iter()
            .map(|command| command.name.as_str())
            .collect::<Vec<_>>();
        tracing::info!(count = names.len(), commands = %names.join(", "), "registered application commands");
        return Ok(());
    }

    let storage = Storage::new(&config.data_dir)?;
    let handler = Handler {
        storage: storage.clone(),
        config: config.clone(),
        started_at: Instant::now(),
        lavalink: Lavalink::from_env()?,
    };

    let intents = GatewayIntents::GUILDS
        | GatewayIntents::GUILD_MEMBERS
        | GatewayIntents::GUILD_MESSAGES
        | GatewayIntents::MESSAGE_CONTENT
        | GatewayIntents::GUILD_VOICE_STATES
        | GatewayIntents::GUILD_MODERATION;

    tracing::info!(env = %config.env, data_dir = %config.data_dir.display(), "Starting Rust Discord bot");
    let mut client = serenity::Client::builder(config.token, intents)
        .event_handler(handler)
        .register_songbird()
        .await?;

    start_weather_scheduler(client.http.clone(), storage.clone());
    start_xbox_scheduler(client.http.clone(), storage.clone());
    start_birthday_scheduler(client.http.clone(), storage.clone());
    start_poll_scheduler(client.http.clone(), storage.clone());
    start_analytics_scheduler(
        client.http.clone(),
        storage.clone(),
        config.mimo_key.clone(),
    );

    client.start().await?;
    Ok(())
}
