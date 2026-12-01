use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct Config {
    pub env: String,
    pub token: String,
    pub client_id: String,
    pub guild_id: Option<u64>,
    pub mimo_key: Option<String>,
    pub embedez_key: Option<String>,
    pub tmdb_key: Option<String>,
    pub admin_id: Option<String>,
    pub edge_tts_url: String,
    pub data_dir: PathBuf,
}

pub fn select_token<'a>(env: &str, production: &'a str, development: &'a str) -> &'a str {
    if env == "development" {
        development
    } else {
        production
    }
}

fn env_or_empty(name: &str) -> String {
    std::env::var(name).unwrap_or_default()
}

fn env_opt(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

impl Config {
    pub fn from_env() -> anyhow::Result<Self> {
        if std::path::Path::new("../.env").exists() {
            let _ = dotenvy::from_path("../.env");
        } else {
            let _ = dotenvy::dotenv();
        }

        let env = std::env::var("APP_ENV").unwrap_or_else(|_| "production".to_string());
        let production_token = env_or_empty("DISCORD_TOKEN");
        let development_token = env_or_empty("DEV_DISCORD_TOKEN");
        let token = select_token(&env, &production_token, &development_token).to_string();

        let production_client = env_or_empty("CLIENT_ID");
        let development_client = env_or_empty("DEV_CLIENT_ID");
        let client_id = select_token(&env, &production_client, &development_client).to_string();

        let production_guild = env_or_empty("GUILD_ID");
        let development_guild = env_or_empty("DEV_GUILD_ID");
        let guild_raw = select_token(&env, &production_guild, &development_guild);
        let guild_id = guild_raw.parse::<u64>().ok();

        let data_dir = std::env::var("DATABASE_PATH")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("../data"));

        Ok(Self {
            env,
            token,
            client_id,
            guild_id,
            mimo_key: env_opt("MIMO_API_KEY"),
            embedez_key: env_opt("EMBEDEZ_API_KEY"),
            tmdb_key: env_opt("TMDB_API_KEY"),
            admin_id: env_opt("ADMIN_ID"),
            edge_tts_url: std::env::var("EDGE_TTS_URL")
                .unwrap_or_else(|_| "http://edge-tts:5050".to_string()),
            data_dir,
        })
    }
}
