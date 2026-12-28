use anyhow::{Context, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Storage {
    data_dir: PathBuf,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WeatherConfig {
    pub guild_id: String,
    pub channel_id: String,
    pub location: String,
    pub latitude: f64,
    pub longitude: f64,
    pub send_hour: i64,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AnalyticsConfig {
    pub guild_id: String,
    pub channel_id: String,
    pub send_day: i64,
    pub send_hour: i64,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct UserStats {
    pub messages: i64,
    pub voice_seconds: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LeaderboardRow {
    pub user_id: String,
    pub messages: i64,
    pub voice_seconds: i64,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ChatDatabaseStats {
    pub total_servers: i64,
    pub total_messages: i64,
    pub database_size_bytes: u64,
    pub guild_messages: Option<i64>,
    pub guild_last_active_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct VoiceLockInfo {
    pub allowed_users: Vec<String>,
    pub allowed_roles: Vec<String>,
    pub locked_at: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SoundInfo {
    pub id: String,
    pub filename: String,
    pub name: String,
    pub uploaded_by: String,
    pub description: String,
    pub play_count: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct XboxConfig {
    pub guild_id: String,
    pub channel_id: String,
    pub role_id: Option<String>,
    pub enable_deals: bool,
    pub enable_free: bool,
    pub enable_gamepass: bool,
    pub last_posted_deals: Option<String>,
    pub last_posted_free: Option<String>,
    pub last_posted_gamepass: Option<String>,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DueBirthday {
    pub guild_id: String,
    pub channel_id: String,
    pub user_id: String,
    pub year: Option<i32>,
    pub role_id: Option<String>,
}

impl Storage {
    pub fn new(data_dir: impl AsRef<Path>) -> Result<Self> {
        let data_dir = data_dir.as_ref().to_path_buf();
        fs::create_dir_all(&data_dir).with_context(|| format!("create {}", data_dir.display()))?;
        let storage = Self { data_dir };
        storage.init()?;
        Ok(storage)
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    fn db_path(&self, name: &str) -> PathBuf {
        self.data_dir.join(name)
    }

    fn connect(&self, name: &str) -> Result<Connection> {
        let conn = Connection::open(self.db_path(name))?;
        conn.execute_batch("PRAGMA journal_mode = DELETE;")?;
        Ok(conn)
    }

    fn init(&self) -> Result<()> {
        let settings = self.connect("settings.db")?;
        settings.execute_batch(
            "CREATE TABLE IF NOT EXISTS global_settings (
                key TEXT PRIMARY KEY,
                value TEXT
            );
            CREATE TABLE IF NOT EXISTS admin_users (
                user_id TEXT PRIMARY KEY,
                name TEXT,
                added_by TEXT,
                added_at DATETIME DEFAULT CURRENT_TIMESTAMP
            );
            CREATE TABLE IF NOT EXISTS birthdays (
                guild_id TEXT NOT NULL,
                user_id TEXT NOT NULL,
                day INTEGER NOT NULL,
                month INTEGER NOT NULL,
                year INTEGER,
                last_announced_on TEXT,
                assigned_role TEXT,
                PRIMARY KEY (guild_id, user_id)
            );
            CREATE TABLE IF NOT EXISTS birthday_config (
                guild_id TEXT PRIMARY KEY,
                channel_id TEXT NOT NULL,
                send_hour INTEGER NOT NULL DEFAULT 7,
                role_id TEXT
            );
            CREATE TABLE IF NOT EXISTS polls (
                message_id TEXT PRIMARY KEY,
                channel_id TEXT NOT NULL,
                creator_id TEXT NOT NULL,
                ends_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS poll_votes (
                message_id TEXT NOT NULL,
                user_id TEXT NOT NULL,
                choice INTEGER NOT NULL,
                PRIMARY KEY (message_id, user_id)
            );
            UPDATE global_settings SET value = 'pro' WHERE key = 'ai_logic' AND value = 'grok';
            UPDATE global_settings SET value = 'pro' WHERE key = 'ai_logic' AND value = 'deepseek';
            UPDATE global_settings SET value = 'flash' WHERE key = 'ai_logic' AND value = 'gemini';",
        )?;

        let analytics = self.connect("analytics.db")?;
        analytics.execute_batch(
            "CREATE TABLE IF NOT EXISTS analytics_messages (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                guild_id TEXT NOT NULL,
                user_id TEXT NOT NULL,
                channel_id TEXT NOT NULL,
                content TEXT,
                timestamp DATETIME DEFAULT CURRENT_TIMESTAMP
            );
            CREATE TABLE IF NOT EXISTS analytics_voice (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                guild_id TEXT NOT NULL,
                user_id TEXT NOT NULL,
                channel_id TEXT NOT NULL,
                join_time DATETIME NOT NULL,
                leave_time DATETIME,
                duration_seconds INTEGER DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS analytics_voice_active (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                guild_id TEXT NOT NULL,
                user_id TEXT NOT NULL,
                channel_id TEXT NOT NULL,
                join_time DATETIME DEFAULT CURRENT_TIMESTAMP,
                UNIQUE(guild_id, user_id)
            );
            CREATE TABLE IF NOT EXISTS analytics_config (
                guild_id TEXT PRIMARY KEY,
                channel_id TEXT NOT NULL,
                send_day INTEGER DEFAULT 0,
                send_hour INTEGER DEFAULT 9,
                enabled INTEGER DEFAULT 1
            );
            CREATE TABLE IF NOT EXISTS analytics_events (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                guild_id TEXT NOT NULL,
                user_id TEXT NOT NULL,
                type TEXT NOT NULL,
                detail TEXT,
                timestamp DATETIME DEFAULT CURRENT_TIMESTAMP
            );
            CREATE TABLE IF NOT EXISTS analytics_users (
                user_id TEXT PRIMARY KEY,
                username TEXT NOT NULL,
                display_name TEXT,
                avatar_url TEXT,
                last_seen DATETIME DEFAULT CURRENT_TIMESTAMP
            );
            CREATE INDEX IF NOT EXISTS idx_msg_guild_time ON analytics_messages(guild_id, timestamp);
            CREATE INDEX IF NOT EXISTS idx_voice_guild_time ON analytics_voice(guild_id, join_time);
            CREATE INDEX IF NOT EXISTS idx_events_guild_time ON analytics_events(guild_id, timestamp);",
        )?;

        let chat = self.connect("chat_history.db")?;
        chat.execute_batch(
            "CREATE TABLE IF NOT EXISTS chat_history (
                history_key TEXT PRIMARY KEY,
                messages TEXT NOT NULL,
                updated_at INTEGER NOT NULL
            )",
        )?;

        let weather = self.connect("weather.db")?;
        weather.execute_batch(
            "CREATE TABLE IF NOT EXISTS weather_config (
                guild_id TEXT PRIMARY KEY,
                channel_id TEXT NOT NULL,
                location TEXT NOT NULL,
                latitude REAL,
                longitude REAL,
                send_hour INTEGER DEFAULT 6,
                enabled INTEGER DEFAULT 1
            )",
        )?;

        let xbox = self.connect("xbox.db")?;
        xbox.execute_batch(
            "CREATE TABLE IF NOT EXISTS xbox_config (
                guild_id TEXT PRIMARY KEY,
                channel_id TEXT NOT NULL,
                role_id TEXT,
                enable_deals INTEGER DEFAULT 0,
                enable_free INTEGER DEFAULT 0,
                enable_gamepass INTEGER DEFAULT 0,
                last_posted_deals TEXT,
                last_posted_free TEXT,
                last_posted_gamepass TEXT,
                enabled INTEGER DEFAULT 1
            )",
        )?;

        Ok(())
    }

    pub fn get_setting(&self, key: &str) -> Result<String> {
        let conn = self.connect("settings.db")?;
        let value = conn
            .query_row(
                "SELECT value FROM global_settings WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()?;
        Ok(value.unwrap_or_else(|| match key {
            "maintenance_mode" => "0".to_string(),
            "ai_logic" => "flash".to_string(),
            "music_volume" => "100".to_string(),
            _ => String::new(),
        }))
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        let conn = self.connect("settings.db")?;
        conn.execute(
            "INSERT OR REPLACE INTO global_settings (key, value) VALUES (?1, ?2)",
            params![key, value],
        )?;
        Ok(())
    }

    // Kuota AI per user per hari. true = masih boleh (counter naik), false = habis.
    pub fn check_and_increment_ai_quota(
        &self,
        user_id: &str,
        date: &str,
        limit: u32,
    ) -> Result<bool> {
        let key = format!("aiq:{}:{}", user_id, date);
        let used: u32 = self.get_setting(&key)?.parse().unwrap_or(0);
        if used >= limit {
            return Ok(false);
        }
        self.set_setting(&key, &(used + 1).to_string())?;
        Ok(true)
    }

    // Update tidak menyentuh last_announced_on, jadi ganti tanggal ke hari ini tidak memicu ucapan dobel.
    pub fn set_birthday(
        &self,
        guild_id: &str,
        user_id: &str,
        day: u32,
        month: u32,
        year: Option<i32>,
    ) -> Result<()> {
        let conn = self.connect("settings.db")?;
        conn.execute(
            "INSERT INTO birthdays (guild_id, user_id, day, month, year) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(guild_id, user_id) DO UPDATE SET day = excluded.day, month = excluded.month, year = excluded.year",
            params![guild_id, user_id, day, month, year],
        )?;
        Ok(())
    }

    // None = tidak ada data; Some(role) = terhapus, role ulang tahun yang masih terpasang (kalau ada).
    pub fn remove_birthday(&self, guild_id: &str, user_id: &str) -> Result<Option<Option<String>>> {
        let conn = self.connect("settings.db")?;
        Ok(conn
            .query_row(
                "DELETE FROM birthdays WHERE guild_id = ?1 AND user_id = ?2 RETURNING assigned_role",
                params![guild_id, user_id],
                |row| row.get(0),
            )
            .optional()?)
    }

    pub fn guild_birthdays(&self, guild_id: &str) -> Result<Vec<(String, u32, u32, Option<i32>)>> {
        let conn = self.connect("settings.db")?;
        let mut stmt = conn.prepare(
            "SELECT user_id, day, month, year FROM birthdays WHERE guild_id = ?1 ORDER BY month, day",
        )?;
        let rows = stmt.query_map(params![guild_id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn set_birthday_config(
        &self,
        guild_id: &str,
        channel_id: &str,
        send_hour: i64,
        role_id: Option<&str>,
    ) -> Result<()> {
        let conn = self.connect("settings.db")?;
        conn.execute(
            "INSERT OR REPLACE INTO birthday_config (guild_id, channel_id, send_hour, role_id) VALUES (?1, ?2, ?3, ?4)",
            params![guild_id, channel_id, send_hour, role_id],
        )?;
        Ok(())
    }

    pub fn has_birthday_config(&self, guild_id: &str) -> Result<bool> {
        let conn = self.connect("settings.db")?;
        Ok(conn
            .query_row(
                "SELECT 1 FROM birthday_config WHERE guild_id = ?1",
                params![guild_id],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }

    // Ulang tahun hari ini, jam kirim server sudah lewat, dan belum diucapkan hari ini.
    pub fn due_birthdays(&self, today: chrono::NaiveDate, hour: i64) -> Result<Vec<DueBirthday>> {
        let conn = self.connect("settings.db")?;
        let mut stmt = conn.prepare(
            "SELECT b.guild_id, c.channel_id, b.user_id, b.day, b.month, b.year, c.role_id FROM birthdays b
             JOIN birthday_config c ON c.guild_id = b.guild_id
             WHERE c.send_hour <= ?1 AND (b.last_announced_on IS NULL OR b.last_announced_on <> ?2)",
        )?;
        let rows = stmt.query_map(params![hour, today.to_string()], |row| {
            Ok((
                DueBirthday {
                    guild_id: row.get(0)?,
                    channel_id: row.get(1)?,
                    user_id: row.get(2)?,
                    year: row.get(5)?,
                    role_id: row.get(6)?,
                },
                row.get::<_, u32>(3)?,
                row.get::<_, u32>(4)?,
            ))
        })?;
        let mut due = Vec::new();
        for row in rows {
            let (birthday, day, month) = row?;
            if crate::text::is_birthday_on(day, month, today) {
                due.push(birthday);
            }
        }
        Ok(due)
    }

    pub fn mark_birthday_announced(
        &self,
        guild_id: &str,
        user_id: &str,
        today: chrono::NaiveDate,
        assigned_role: Option<&str>,
    ) -> Result<()> {
        let conn = self.connect("settings.db")?;
        conn.execute(
            "UPDATE birthdays SET last_announced_on = ?3, assigned_role = ?4 WHERE guild_id = ?1 AND user_id = ?2",
            params![guild_id, user_id, today.to_string(), assigned_role],
        )?;
        Ok(())
    }

    // Return (guild_id, user_id, role_id) yang role ulang tahunnya harus dicabut karena harinya sudah lewat.
    pub fn birthday_roles_to_remove(
        &self,
        today: chrono::NaiveDate,
    ) -> Result<Vec<(String, String, String)>> {
        let conn = self.connect("settings.db")?;
        let mut stmt = conn.prepare(
            "SELECT guild_id, user_id, assigned_role, day, month FROM birthdays WHERE assigned_role IS NOT NULL",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        })?;
        let mut expired = Vec::new();
        for row in rows {
            let (guild, user, role, day, month): (String, String, String, u32, u32) = row?;
            if !crate::text::is_birthday_on(day, month, today) {
                expired.push((guild, user, role));
            }
        }
        Ok(expired)
    }

    pub fn clear_birthday_role(&self, guild_id: &str, user_id: &str) -> Result<()> {
        let conn = self.connect("settings.db")?;
        conn.execute(
            "UPDATE birthdays SET assigned_role = NULL WHERE guild_id = ?1 AND user_id = ?2",
            params![guild_id, user_id],
        )?;
        Ok(())
    }

    pub fn create_poll(
        &self,
        message_id: &str,
        channel_id: &str,
        creator_id: &str,
        ends_at: i64,
    ) -> Result<()> {
        let conn = self.connect("settings.db")?;
        conn.execute(
            "INSERT OR REPLACE INTO polls (message_id, channel_id, creator_id, ends_at) VALUES (?1, ?2, ?3, ?4)",
            params![message_id, channel_id, creator_id, ends_at],
        )?;
        Ok(())
    }

    // Return (creator_id, ends_at) kalau poll masih terbuka.
    pub fn get_poll(&self, message_id: &str) -> Result<Option<(String, i64)>> {
        let conn = self.connect("settings.db")?;
        Ok(conn
            .query_row(
                "SELECT creator_id, ends_at FROM polls WHERE message_id = ?1",
                params![message_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?)
    }

    // Return (message_id, channel_id) poll yang sudah lewat batas waktu.
    pub fn expired_polls(&self, now: i64) -> Result<Vec<(String, String)>> {
        let conn = self.connect("settings.db")?;
        let mut stmt =
            conn.prepare("SELECT message_id, channel_id FROM polls WHERE ends_at <= ?1")?;
        let rows = stmt.query_map(params![now], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    // Hasil akhir sudah tertulis di embed, jadi data poll & vote dibuang saat poll ditutup.
    pub fn delete_poll(&self, message_id: &str) -> Result<()> {
        let conn = self.connect("settings.db")?;
        conn.execute(
            "DELETE FROM poll_votes WHERE message_id = ?1",
            params![message_id],
        )?;
        conn.execute(
            "DELETE FROM polls WHERE message_id = ?1",
            params![message_id],
        )?;
        Ok(())
    }

    // Klik pilihan yang sama = batal vote, pilihan lain = ganti vote. Return jumlah vote per pilihan.
    pub fn vote_poll(
        &self,
        message_id: &str,
        user_id: &str,
        choice: usize,
        option_count: usize,
    ) -> Result<Vec<i64>> {
        let conn = self.connect("settings.db")?;
        let removed = conn.execute(
            "DELETE FROM poll_votes WHERE message_id = ?1 AND user_id = ?2 AND choice = ?3",
            params![message_id, user_id, choice as i64],
        )?;
        if removed == 0 {
            conn.execute(
                "INSERT OR REPLACE INTO poll_votes (message_id, user_id, choice) VALUES (?1, ?2, ?3)",
                params![message_id, user_id, choice as i64],
            )?;
        }
        self.poll_counts(message_id, option_count)
    }

    pub fn poll_counts(&self, message_id: &str, option_count: usize) -> Result<Vec<i64>> {
        let mut counts = vec![0; option_count];
        for (_, choice) in self.poll_voters(message_id)? {
            if let Some(slot) = counts.get_mut(choice) {
                *slot += 1;
            }
        }
        Ok(counts)
    }

    // Return (user_id, choice) urut berdasarkan pilihan.
    pub fn poll_voters(&self, message_id: &str) -> Result<Vec<(String, usize)>> {
        let conn = self.connect("settings.db")?;
        let mut stmt = conn.prepare(
            "SELECT user_id, choice FROM poll_votes WHERE message_id = ?1 ORDER BY choice, rowid",
        )?;
        let rows = stmt.query_map(params![message_id], |row| {
            Ok((row.get(0)?, row.get::<_, i64>(1)? as usize))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn add_admin(&self, user_id: &str, name: &str, added_by: &str) -> Result<bool> {
        let conn = self.connect("settings.db")?;
        let changed = conn.execute(
            "INSERT OR IGNORE INTO admin_users (user_id, name, added_by) VALUES (?1, ?2, ?3)",
            params![user_id, name, added_by],
        )?;
        Ok(changed > 0)
    }

    pub fn is_admin(&self, user_id: &str) -> Result<bool> {
        let conn = self.connect("settings.db")?;
        let exists = conn
            .query_row(
                "SELECT user_id FROM admin_users WHERE user_id = ?1",
                params![user_id],
                |_| Ok(()),
            )
            .optional()?
            .is_some();
        Ok(exists)
    }

    pub fn track_message(
        &self,
        guild_id: &str,
        user_id: &str,
        channel_id: &str,
        content: &str,
    ) -> Result<()> {
        let conn = self.connect("analytics.db")?;
        conn.execute(
            "INSERT INTO analytics_messages (guild_id, user_id, channel_id, content) VALUES (?1, ?2, ?3, ?4)",
            params![guild_id, user_id, channel_id, content],
        )?;
        self.log_event(
            guild_id,
            user_id,
            "message",
            &content.chars().take(50).collect::<String>(),
        )
    }

    pub fn log_event(&self, guild_id: &str, user_id: &str, kind: &str, detail: &str) -> Result<()> {
        let conn = self.connect("analytics.db")?;
        conn.execute(
            "INSERT INTO analytics_events (guild_id, user_id, type, detail) VALUES (?1, ?2, ?3, ?4)",
            params![guild_id, user_id, kind, detail],
        )?;
        Ok(())
    }

    pub fn update_user_cache(
        &self,
        user_id: &str,
        username: &str,
        display_name: Option<&str>,
        avatar_url: Option<&str>,
    ) -> Result<()> {
        let conn = self.connect("analytics.db")?;
        conn.execute(
            "INSERT INTO analytics_users (user_id, username, display_name, avatar_url, last_seen)
             VALUES (?1, ?2, ?3, ?4, datetime('now'))
             ON CONFLICT(user_id) DO UPDATE SET
                username = excluded.username,
                display_name = excluded.display_name,
                avatar_url = excluded.avatar_url,
                last_seen = datetime('now')",
            params![user_id, username, display_name, avatar_url],
        )?;
        Ok(())
    }

    pub fn voice_join(&self, guild_id: &str, user_id: &str, channel_id: &str) -> Result<()> {
        let conn = self.connect("analytics.db")?;
        conn.execute(
            "INSERT OR REPLACE INTO analytics_voice_active (guild_id, user_id, channel_id, join_time) VALUES (?1, ?2, ?3, datetime('now'))",
            params![guild_id, user_id, channel_id],
        )?;
        drop(conn);
        self.log_event(guild_id, user_id, "voice", "Joined voice channel")
    }

    pub fn voice_leave(&self, guild_id: &str, user_id: &str) -> Result<()> {
        let conn = self.connect("analytics.db")?;
        let active = conn
            .query_row(
                "SELECT channel_id, join_time FROM analytics_voice_active WHERE guild_id = ?1 AND user_id = ?2",
                params![guild_id, user_id],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
            )
            .optional()?;

        if let Some((channel_id, join_time)) = active {
            conn.execute(
                "INSERT INTO analytics_voice (guild_id, user_id, channel_id, join_time, leave_time, duration_seconds)
                 VALUES (?1, ?2, ?3, ?4, datetime('now'), CAST((julianday('now') - julianday(?4)) * 86400 AS INTEGER))",
                params![guild_id, user_id, channel_id, join_time],
            )?;
            conn.execute(
                "DELETE FROM analytics_voice_active WHERE guild_id = ?1 AND user_id = ?2",
                params![guild_id, user_id],
            )?;
            drop(conn);
            self.log_event(guild_id, user_id, "voice", "Left voice channel")?;
        }
        Ok(())
    }

    /// Dummy rows for `/analytics test seed`: 20 messages and one voice hour per user per day.
    pub fn seed_analytics(
        &self,
        guild_id: &str,
        user_ids: &[String],
        days: i64,
    ) -> Result<(i64, i64)> {
        let mut conn = self.connect("analytics.db")?;
        let transaction = conn.transaction()?;
        let (mut messages, mut voice) = (0, 0);
        for day in 0..days {
            for user_id in user_ids {
                for minute in 0..20 {
                    // Same text format as CURRENT_TIMESTAMP, so weekly queries compare correctly.
                    messages += transaction.execute(
                        "INSERT INTO analytics_messages (guild_id, user_id, channel_id, timestamp)
                         VALUES (?1, ?2, 'dummy_channel', datetime('now', ?3, ?4))",
                        params![
                            guild_id,
                            user_id,
                            format!("-{day} days"),
                            format!("-{} minutes", minute * 7)
                        ],
                    )? as i64;
                }
                voice += transaction.execute(
                    "INSERT INTO analytics_voice (guild_id, user_id, channel_id, join_time, leave_time, duration_seconds)
                     VALUES (?1, ?2, 'dummy_channel', datetime('now', ?3, '-1 hour'), datetime('now', ?3), 3600)",
                    params![guild_id, user_id, format!("-{day} days")],
                )? as i64;
            }
        }
        transaction.commit()?;
        Ok((messages, voice))
    }

    /// Message and voice session rows stored for one guild.
    pub fn analytics_counts(&self, guild_id: &str) -> Result<(i64, i64)> {
        let conn = self.connect("analytics.db")?;
        let count = |sql: &str| conn.query_row(sql, params![guild_id], |row| row.get(0));
        Ok((
            count("SELECT COUNT(*) FROM analytics_messages WHERE guild_id = ?1")?,
            count("SELECT COUNT(*) FROM analytics_voice WHERE guild_id = ?1")?,
        ))
    }

    pub fn clear_analytics(&self, guild_id: &str) -> Result<(i64, i64)> {
        let mut conn = self.connect("analytics.db")?;
        let transaction = conn.transaction()?;
        let delete = |sql: &str| transaction.execute(sql, params![guild_id]);
        let messages = delete("DELETE FROM analytics_messages WHERE guild_id = ?1")? as i64;
        let voice = delete("DELETE FROM analytics_voice WHERE guild_id = ?1")? as i64;
        delete("DELETE FROM analytics_voice_active WHERE guild_id = ?1")?;
        transaction.commit()?;
        Ok((messages, voice))
    }

    pub fn analytics_guild_count(&self) -> Result<i64> {
        let conn = self.connect("analytics.db")?;
        Ok(conn.query_row(
            "SELECT COUNT(DISTINCT guild_id) FROM analytics_messages",
            [],
            |row| row.get(0),
        )?)
    }

    pub fn message_count(&self) -> Result<i64> {
        let conn = self.connect("analytics.db")?;
        Ok(
            conn.query_row("SELECT COUNT(*) FROM analytics_messages", [], |row| {
                row.get(0)
            })?,
        )
    }

    pub fn completed_voice_sessions(&self) -> Result<i64> {
        let conn = self.connect("analytics.db")?;
        Ok(conn.query_row("SELECT COUNT(*) FROM analytics_voice", [], |row| row.get(0))?)
    }

    pub fn active_voice_sessions(&self) -> Result<i64> {
        let conn = self.connect("analytics.db")?;
        Ok(
            conn.query_row("SELECT COUNT(*) FROM analytics_voice_active", [], |row| {
                row.get(0)
            })?,
        )
    }

    pub fn save_chat_history(&self, key: &str, messages: &Value) -> Result<()> {
        let conn = self.connect("chat_history.db")?;
        conn.execute(
            "INSERT OR REPLACE INTO chat_history (history_key, messages, updated_at) VALUES (?1, ?2, ?3)",
            params![key, messages.to_string(), chrono::Utc::now().timestamp_millis()],
        )?;
        Ok(())
    }

    pub fn load_chat_history(&self, key: &str) -> Result<Option<Value>> {
        let conn = self.connect("chat_history.db")?;
        let raw = conn
            .query_row(
                "SELECT messages FROM chat_history WHERE history_key = ?1",
                params![key],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        raw.map(|json| serde_json::from_str(&json).map_err(Into::into))
            .transpose()
    }

    pub fn clear_chat_history(&self, key: &str) -> Result<usize> {
        let conn = self.connect("chat_history.db")?;
        Ok(conn.execute(
            "DELETE FROM chat_history WHERE history_key = ?1",
            params![key],
        )?)
    }

    /// The server's own model choice, or the global one from the dashboard.
    pub fn guild_logic(&self, guild_id: &str) -> Result<String> {
        let own = self.get_setting(&format!("ai_logic:{guild_id}"))?;
        if own.is_empty() {
            self.get_setting("ai_logic")
        } else {
            Ok(own)
        }
    }

    pub fn set_guild_logic(&self, guild_id: &str, logic: &str) -> Result<()> {
        self.set_setting(&format!("ai_logic:{guild_id}"), logic)
    }

    pub fn chat_database_stats(&self, guild_id: &str) -> Result<ChatDatabaseStats> {
        let conn = self.connect("chat_history.db")?;
        let mut stmt =
            conn.prepare("SELECT history_key, messages, updated_at FROM chat_history")?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })?;

        let mut stats = ChatDatabaseStats {
            database_size_bytes: fs::metadata(self.db_path("chat_history.db"))
                .map(|meta| meta.len())
                .unwrap_or(0),
            ..ChatDatabaseStats::default()
        };
        for row in rows {
            let (history_key, raw, updated_at) = row?;
            let count = serde_json::from_str::<Value>(&raw)
                .ok()
                .and_then(|value| value.as_array().map(|items| items.len() as i64))
                .unwrap_or(0)
                .saturating_sub(2);
            stats.total_servers += 1;
            stats.total_messages += count;
            if history_key == guild_id {
                stats.guild_messages = Some(count);
                stats.guild_last_active_ms = Some(updated_at);
            }
        }
        Ok(stats)
    }

    pub fn save_weather_config(
        &self,
        guild_id: &str,
        channel_id: &str,
        location: &str,
        latitude: f64,
        longitude: f64,
        send_hour: i64,
    ) -> Result<()> {
        let conn = self.connect("weather.db")?;
        conn.execute(
            "INSERT OR REPLACE INTO weather_config (guild_id, channel_id, location, latitude, longitude, send_hour, enabled) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1)",
            params![guild_id, channel_id, location, latitude, longitude, send_hour],
        )?;
        Ok(())
    }

    pub fn get_weather_config(&self, guild_id: &str) -> Result<Option<WeatherConfig>> {
        let conn = self.connect("weather.db")?;
        conn.query_row(
            "SELECT guild_id, channel_id, location, latitude, longitude, send_hour, enabled FROM weather_config WHERE guild_id = ?1 AND enabled = 1",
            params![guild_id],
            |row| Ok(WeatherConfig {
                guild_id: row.get(0)?,
                channel_id: row.get(1)?,
                location: row.get(2)?,
                latitude: row.get(3)?,
                longitude: row.get(4)?,
                send_hour: row.get(5)?,
                enabled: row.get::<_, i64>(6)? != 0,
            }),
        ).optional().map_err(Into::into)
    }

    pub fn all_weather_configs(&self) -> Result<Vec<WeatherConfig>> {
        let conn = self.connect("weather.db")?;
        let mut stmt = conn.prepare("SELECT guild_id, channel_id, location, latitude, longitude, send_hour, enabled FROM weather_config WHERE enabled = 1")?;
        let rows = stmt.query_map([], |row| {
            Ok(WeatherConfig {
                guild_id: row.get(0)?,
                channel_id: row.get(1)?,
                location: row.get(2)?,
                latitude: row.get(3)?,
                longitude: row.get(4)?,
                send_hour: row.get(5)?,
                enabled: row.get::<_, i64>(6)? != 0,
            })
        })?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(Into::into)
    }

    pub fn all_weather_configs_raw(&self) -> Result<Vec<WeatherConfig>> {
        let conn = self.connect("weather.db")?;
        let mut stmt = conn.prepare("SELECT guild_id, channel_id, location, latitude, longitude, send_hour, enabled FROM weather_config")?;
        let rows = stmt.query_map([], |row| {
            Ok(WeatherConfig {
                guild_id: row.get(0)?,
                channel_id: row.get(1)?,
                location: row.get(2)?,
                latitude: row.get(3)?,
                longitude: row.get(4)?,
                send_hour: row.get(5)?,
                enabled: row.get::<_, i64>(6)? != 0,
            })
        })?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(Into::into)
    }

    pub fn disable_weather_by_location(
        &self,
        guild_id: &str,
        location_query: &str,
    ) -> Result<usize> {
        let conn = self.connect("weather.db")?;
        Ok(conn.execute(
            "UPDATE weather_config SET enabled = 0 WHERE guild_id = ?1 AND lower(location) LIKE lower(?2) AND enabled = 1",
            params![guild_id, format!("%{}%", location_query)],
        )?)
    }

    pub fn disable_weather(&self, guild_id: &str) -> Result<()> {
        let conn = self.connect("weather.db")?;
        conn.execute(
            "UPDATE weather_config SET enabled = 0 WHERE guild_id = ?1",
            params![guild_id],
        )?;
        Ok(())
    }

    pub fn save_xbox_config(
        &self,
        guild_id: &str,
        channel_id: &str,
        role_id: Option<&str>,
        enable_deals: bool,
        enable_free: bool,
        enable_gamepass: bool,
    ) -> Result<()> {
        let conn = self.connect("xbox.db")?;
        conn.execute(
            "INSERT OR REPLACE INTO xbox_config (guild_id, channel_id, role_id, enable_deals, enable_free, enable_gamepass, enabled) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1)",
            params![guild_id, channel_id, role_id, enable_deals as i64, enable_free as i64, enable_gamepass as i64],
        )?;
        Ok(())
    }

    pub fn get_xbox_config(&self, guild_id: &str) -> Result<Option<XboxConfig>> {
        let conn = self.connect("xbox.db")?;
        conn.query_row(
            "SELECT guild_id, channel_id, role_id, enable_deals, enable_free, enable_gamepass, last_posted_deals, last_posted_free, last_posted_gamepass, enabled FROM xbox_config WHERE guild_id = ?1 AND enabled = 1",
            params![guild_id],
            |row| Ok(XboxConfig {
                guild_id: row.get(0)?,
                channel_id: row.get(1)?,
                role_id: row.get(2)?,
                enable_deals: row.get::<_, i64>(3)? != 0,
                enable_free: row.get::<_, i64>(4)? != 0,
                enable_gamepass: row.get::<_, i64>(5)? != 0,
                last_posted_deals: row.get(6)?,
                last_posted_free: row.get(7)?,
                last_posted_gamepass: row.get(8)?,
                enabled: row.get::<_, i64>(9)? != 0,
            }),
        ).optional().map_err(Into::into)
    }

    pub fn all_xbox_configs(&self) -> Result<Vec<XboxConfig>> {
        let conn = self.connect("xbox.db")?;
        let mut stmt = conn.prepare("SELECT guild_id, channel_id, role_id, enable_deals, enable_free, enable_gamepass, last_posted_deals, last_posted_free, last_posted_gamepass, enabled FROM xbox_config WHERE enabled = 1")?;
        let rows = stmt.query_map([], |row| {
            Ok(XboxConfig {
                guild_id: row.get(0)?,
                channel_id: row.get(1)?,
                role_id: row.get(2)?,
                enable_deals: row.get::<_, i64>(3)? != 0,
                enable_free: row.get::<_, i64>(4)? != 0,
                enable_gamepass: row.get::<_, i64>(5)? != 0,
                last_posted_deals: row.get(6)?,
                last_posted_free: row.get(7)?,
                last_posted_gamepass: row.get(8)?,
                enabled: row.get::<_, i64>(9)? != 0,
            })
        })?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(Into::into)
    }

    pub fn disable_xbox(&self, guild_id: &str) -> Result<()> {
        let conn = self.connect("xbox.db")?;
        conn.execute(
            "UPDATE xbox_config SET enabled = 0 WHERE guild_id = ?1",
            params![guild_id],
        )?;
        Ok(())
    }

    pub fn update_xbox_last_posted(
        &self,
        guild_id: &str,
        kind: &str,
        signature: &str,
    ) -> Result<()> {
        let column = match kind {
            "deals" => "last_posted_deals",
            "free" => "last_posted_free",
            "gamepass" => "last_posted_gamepass",
            _ => anyhow::bail!("invalid xbox signature type"),
        };
        let conn = self.connect("xbox.db")?;
        conn.execute(
            &format!("UPDATE xbox_config SET {} = ?1 WHERE guild_id = ?2", column),
            params![signature, guild_id],
        )?;
        Ok(())
    }

    pub fn save_analytics_config(
        &self,
        guild_id: &str,
        channel_id: &str,
        send_day: i64,
        send_hour: i64,
    ) -> Result<()> {
        let conn = self.connect("analytics.db")?;
        conn.execute(
            "INSERT OR REPLACE INTO analytics_config (guild_id, channel_id, send_day, send_hour, enabled) VALUES (?1, ?2, ?3, ?4, 1)",
            params![guild_id, channel_id, send_day, send_hour],
        )?;
        Ok(())
    }

    pub fn get_analytics_config(&self, guild_id: &str) -> Result<Option<AnalyticsConfig>> {
        let conn = self.connect("analytics.db")?;
        conn.query_row(
            "SELECT guild_id, channel_id, send_day, send_hour, enabled FROM analytics_config WHERE guild_id = ?1 AND enabled = 1",
            params![guild_id],
            |row| Ok(AnalyticsConfig {
                guild_id: row.get(0)?,
                channel_id: row.get(1)?,
                send_day: row.get(2)?,
                send_hour: row.get(3)?,
                enabled: row.get::<_, i64>(4)? != 0,
            }),
        ).optional().map_err(Into::into)
    }

    pub fn disable_analytics(&self, guild_id: &str) -> Result<()> {
        let conn = self.connect("analytics.db")?;
        conn.execute(
            "UPDATE analytics_config SET enabled = 0 WHERE guild_id = ?1",
            params![guild_id],
        )?;
        Ok(())
    }

    pub fn all_analytics_configs(&self) -> Result<Vec<AnalyticsConfig>> {
        let conn = self.connect("analytics.db")?;
        let mut stmt = conn.prepare("SELECT guild_id, channel_id, send_day, send_hour, enabled FROM analytics_config WHERE enabled = 1")?;
        let rows = stmt.query_map([], |row| {
            Ok(AnalyticsConfig {
                guild_id: row.get(0)?,
                channel_id: row.get(1)?,
                send_day: row.get(2)?,
                send_hour: row.get(3)?,
                enabled: row.get::<_, i64>(4)? != 0,
            })
        })?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(Into::into)
    }

    pub fn get_user_stats(&self, guild_id: &str, user_id: &str) -> Result<UserStats> {
        let conn = self.connect("analytics.db")?;
        let messages = conn.query_row(
            "SELECT COUNT(*) FROM analytics_messages WHERE guild_id = ?1 AND user_id = ?2 AND timestamp > datetime('now', '-7 days')",
            params![guild_id, user_id],
            |row| row.get(0),
        )?;
        let voice_seconds = conn.query_row(
            "SELECT COALESCE(SUM(duration_seconds), 0) FROM analytics_voice WHERE guild_id = ?1 AND user_id = ?2 AND join_time > datetime('now', '-7 days')",
            params![guild_id, user_id],
            |row| row.get(0),
        )?;
        Ok(UserStats {
            messages,
            voice_seconds,
        })
    }

    pub fn weekly_leaderboard(&self, guild_id: &str) -> Result<Vec<LeaderboardRow>> {
        let conn = self.connect("analytics.db")?;
        let mut stmt = conn.prepare(
            "SELECT user_id, SUM(messages) AS messages, SUM(voice_seconds) AS voice_seconds FROM (
                SELECT user_id, COUNT(*) AS messages, 0 AS voice_seconds
                FROM analytics_messages
                WHERE guild_id = ?1 AND timestamp > datetime('now', '-7 days')
                GROUP BY user_id
                UNION ALL
                SELECT user_id, 0 AS messages, COALESCE(SUM(duration_seconds), 0) AS voice_seconds
                FROM analytics_voice
                WHERE guild_id = ?1 AND join_time > datetime('now', '-7 days')
                GROUP BY user_id
            ) GROUP BY user_id ORDER BY (messages + voice_seconds / 60) DESC LIMIT 10",
        )?;
        let rows = stmt.query_map(params![guild_id], |row| {
            Ok(LeaderboardRow {
                user_id: row.get(0)?,
                messages: row.get(1)?,
                voice_seconds: row.get(2)?,
            })
        })?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(Into::into)
    }

    pub fn daily_message_breakdown(&self, guild_id: &str) -> Result<Vec<(i64, i64)>> {
        let conn = self.connect("analytics.db")?;
        let mut stmt = conn.prepare(
            "SELECT CAST(strftime('%w', timestamp) AS INTEGER) AS day_of_week, COUNT(*) AS count
            FROM analytics_messages
            WHERE guild_id = ?1 AND timestamp >= datetime('now', '-7 days')
            GROUP BY DATE(timestamp)
            ORDER BY DATE(timestamp)",
        )?;
        let rows = stmt.query_map(params![guild_id], |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(Into::into)
    }

    pub fn last_week_message_count(&self, guild_id: &str) -> Result<i64> {
        let conn = self.connect("analytics.db")?;
        conn.query_row(
            "SELECT COUNT(*) FROM analytics_messages WHERE guild_id = ?1 AND timestamp >= datetime('now', '-14 days') AND timestamp < datetime('now', '-7 days')",
            params![guild_id],
            |row| row.get(0),
        )
        .map_err(Into::into)
    }

    fn audit_config_path(&self) -> PathBuf {
        self.data_dir.join("auditLogConfig.json")
    }

    fn read_json_object(&self, path: &Path) -> Result<serde_json::Map<String, Value>> {
        if !path.exists() {
            return Ok(serde_json::Map::new());
        }
        let raw = fs::read_to_string(path)?;
        let value: Value = serde_json::from_str(&raw)?;
        Ok(value.as_object().cloned().unwrap_or_default())
    }

    fn write_json_object(&self, path: &Path, object: serde_json::Map<String, Value>) -> Result<()> {
        fs::write(path, serde_json::to_string_pretty(&Value::Object(object))?)?;
        Ok(())
    }

    pub fn set_audit_log_channel(&self, guild_id: &str, channel_id: &str) -> Result<()> {
        let path = self.audit_config_path();
        let mut object = self.read_json_object(&path)?;
        object.insert(
            guild_id.to_string(),
            serde_json::json!({
                "channelId": channel_id,
                "enabled": true,
                "updatedAt": chrono::Utc::now().timestamp_millis()
            }),
        );
        self.write_json_object(&path, object)
    }

    pub fn get_audit_log_channel(&self, guild_id: &str) -> Result<Option<String>> {
        let object = self.read_json_object(&self.audit_config_path())?;
        Ok(object
            .get(guild_id)
            .filter(|entry| {
                entry
                    .get("enabled")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
            })
            .and_then(|entry| entry.get("channelId"))
            .and_then(Value::as_str)
            .map(ToOwned::to_owned))
    }

    pub fn disable_audit_log(&self, guild_id: &str) -> Result<bool> {
        let path = self.audit_config_path();
        let mut object = self.read_json_object(&path)?;
        let existed = object.remove(guild_id).is_some();
        if existed {
            self.write_json_object(&path, object)?;
        }
        Ok(existed)
    }

    fn voice_settings_path(&self) -> PathBuf {
        self.data_dir.join("voiceSettings.json")
    }
    fn voice_lock_path(&self) -> PathBuf {
        self.data_dir.join("voiceLock.json")
    }
    fn bell_settings_path(&self) -> PathBuf {
        self.data_dir.join("bellSettings.json")
    }

    fn guild_json_entry(&self, path: &Path, guild_id: &str) -> Result<Value> {
        let object = self.read_json_object(path)?;
        Ok(object
            .get(guild_id)
            .cloned()
            .unwrap_or_else(|| serde_json::json!({})))
    }

    fn update_guild_json_entry(
        &self,
        path: &Path,
        guild_id: &str,
        key: &str,
        value: Value,
    ) -> Result<()> {
        let mut object = self.read_json_object(path)?;
        let mut entry = object
            .get(guild_id)
            .cloned()
            .unwrap_or_else(|| serde_json::json!({}));
        if entry.is_string() {
            let old = entry.as_str().unwrap_or_default().to_string();
            entry = serde_json::json!({ "voice": old });
        }
        entry
            .as_object_mut()
            .expect("guild entry object")
            .insert(key.to_string(), value);
        object.insert(guild_id.to_string(), entry);
        self.write_json_object(path, object)
    }

    pub fn get_voice_key(&self, guild_id: &str) -> Result<String> {
        let entry = self.guild_json_entry(&self.voice_settings_path(), guild_id)?;
        if let Some(key) = entry.as_str() {
            return Ok(key.to_string());
        }
        Ok(entry
            .get("voice")
            .and_then(Value::as_str)
            .unwrap_or("ardi")
            .to_string())
    }

    pub fn set_voice_key(&self, guild_id: &str, voice: &str) -> Result<()> {
        self.update_guild_json_entry(
            &self.voice_settings_path(),
            guild_id,
            "voice",
            Value::String(voice.to_string()),
        )
    }

    pub fn get_bot_welcome(&self, guild_id: &str) -> Result<bool> {
        let entry = self.guild_json_entry(&self.voice_settings_path(), guild_id)?;
        Ok(entry
            .get("botWelcome")
            .and_then(Value::as_bool)
            .unwrap_or(false))
    }

    pub fn set_bot_welcome(&self, guild_id: &str, enabled: bool) -> Result<()> {
        self.update_guild_json_entry(
            &self.voice_settings_path(),
            guild_id,
            "botWelcome",
            Value::Bool(enabled),
        )
    }

    pub fn get_voice_chat_enabled(&self, guild_id: &str) -> Result<bool> {
        let entry = self.guild_json_entry(&self.voice_settings_path(), guild_id)?;
        Ok(entry
            .get("voiceChatEnabled")
            .and_then(Value::as_bool)
            .unwrap_or(false))
    }

    pub fn set_voice_chat_enabled(&self, guild_id: &str, enabled: bool) -> Result<()> {
        self.update_guild_json_entry(
            &self.voice_settings_path(),
            guild_id,
            "voiceChatEnabled",
            Value::Bool(enabled),
        )
    }

    pub fn get_bell_file_name(&self, guild_id: &str) -> Result<String> {
        let entry = self.guild_json_entry(&self.bell_settings_path(), guild_id)?;
        Ok(entry
            .get("fileName")
            .and_then(Value::as_str)
            .unwrap_or("bell1.mp3")
            .to_string())
    }

    pub fn set_bell_file_name(&self, guild_id: &str, file_name: &str) -> Result<()> {
        self.update_guild_json_entry(
            &self.bell_settings_path(),
            guild_id,
            "fileName",
            Value::String(file_name.to_string()),
        )?;
        self.update_guild_json_entry(
            &self.bell_settings_path(),
            guild_id,
            "enabled",
            Value::Bool(true),
        )
    }

    pub fn set_bell_enabled(&self, guild_id: &str, enabled: bool) -> Result<()> {
        self.update_guild_json_entry(
            &self.bell_settings_path(),
            guild_id,
            "enabled",
            Value::Bool(enabled),
        )
    }

    pub fn get_bell_enabled(&self, guild_id: &str) -> Result<bool> {
        let entry = self.guild_json_entry(&self.bell_settings_path(), guild_id)?;
        Ok(entry
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(true))
    }

    fn sound_metadata_path(&self) -> PathBuf {
        self.data_dir.join("soundMetadata.json")
    }
    pub fn sounds_dir(&self) -> PathBuf {
        self.data_dir.join("sounds")
    }

    fn parse_sound(value: &Value) -> Option<SoundInfo> {
        Some(SoundInfo {
            id: value.get("id")?.as_str()?.to_string(),
            filename: value.get("filename")?.as_str()?.to_string(),
            name: value.get("name")?.as_str()?.to_string(),
            uploaded_by: value
                .get("uploadedBy")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            description: value
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            play_count: value
                .get("playCount")
                .and_then(Value::as_i64)
                .unwrap_or_default(),
        })
    }

    pub fn get_sounds(&self, guild_id: &str) -> Result<Vec<SoundInfo>> {
        let object = self.read_json_object(&self.sound_metadata_path())?;
        Ok(object
            .get(guild_id)
            .and_then(|guild| guild.get("sounds"))
            .and_then(Value::as_array)
            .map(|sounds| sounds.iter().filter_map(Self::parse_sound).collect())
            .unwrap_or_default())
    }

    pub fn add_sound(
        &self,
        guild_id: &str,
        filename: &str,
        name: &str,
        uploaded_by: &str,
        description: &str,
    ) -> Result<SoundInfo> {
        fs::create_dir_all(self.sounds_dir())?;
        let path = self.sound_metadata_path();
        let mut object = self.read_json_object(&path)?;
        let mut guild = object
            .get(guild_id)
            .cloned()
            .unwrap_or_else(|| serde_json::json!({ "sounds": [] }));
        let id = format!(
            "sound_{}_{}",
            chrono::Utc::now().timestamp_millis(),
            rand::random::<u32>()
        );
        let sound = serde_json::json!({
            "id": id,
            "filename": filename,
            "name": name,
            "uploadedBy": uploaded_by,
            "uploadedAt": chrono::Utc::now().to_rfc3339(),
            "description": description,
            "playCount": 0,
            "lastPlayed": Value::Null,
        });
        guild
            .get("sounds")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        guild
            .as_object_mut()
            .expect("guild sound object")
            .entry("sounds".to_string())
            .or_insert_with(|| serde_json::json!([]))
            .as_array_mut()
            .expect("sounds array")
            .push(sound);
        object.insert(guild_id.to_string(), guild);
        self.write_json_object(&path, object)?;
        Ok(self
            .get_sounds(guild_id)?
            .into_iter()
            .last()
            .expect("inserted sound"))
    }

    pub fn delete_sound(&self, guild_id: &str, sound_id: &str) -> Result<Option<SoundInfo>> {
        let path = self.sound_metadata_path();
        let mut object = self.read_json_object(&path)?;
        let mut guild = object
            .get(guild_id)
            .cloned()
            .unwrap_or_else(|| serde_json::json!({ "sounds": [] }));
        let sounds = guild
            .as_object_mut()
            .expect("guild sound object")
            .entry("sounds".to_string())
            .or_insert_with(|| serde_json::json!([]))
            .as_array_mut()
            .expect("sounds array");
        let Some(index) = sounds
            .iter()
            .position(|sound| sound.get("id").and_then(Value::as_str) == Some(sound_id))
        else {
            return Ok(None);
        };
        let removed = sounds.remove(index);
        object.insert(guild_id.to_string(), guild);
        self.write_json_object(&path, object)?;
        Ok(Self::parse_sound(&removed))
    }

    pub fn record_sound_playback(&self, guild_id: &str, sound_id: &str) -> Result<()> {
        let path = self.sound_metadata_path();
        let mut object = self.read_json_object(&path)?;
        let mut guild = object
            .get(guild_id)
            .cloned()
            .unwrap_or_else(|| serde_json::json!({ "sounds": [] }));
        let sounds = guild
            .as_object_mut()
            .expect("guild sound object")
            .entry("sounds".to_string())
            .or_insert_with(|| serde_json::json!([]))
            .as_array_mut()
            .expect("sounds array");
        if let Some(sound) = sounds
            .iter_mut()
            .find(|sound| sound.get("id").and_then(Value::as_str) == Some(sound_id))
        {
            let count = sound
                .get("playCount")
                .and_then(Value::as_i64)
                .unwrap_or_default();
            sound
                .as_object_mut()
                .expect("sound object")
                .insert("playCount".to_string(), serde_json::json!(count + 1));
            sound.as_object_mut().expect("sound object").insert(
                "lastPlayed".to_string(),
                serde_json::json!(chrono::Utc::now().to_rfc3339()),
            );
        }
        object.insert(guild_id.to_string(), guild);
        self.write_json_object(&path, object)
    }

    fn parse_lock_info(value: &Value) -> Option<VoiceLockInfo> {
        if !value
            .get("locked")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            return None;
        }
        Some(VoiceLockInfo {
            allowed_users: value
                .get("allowedUsers")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(ToOwned::to_owned)
                        .collect()
                })
                .unwrap_or_default(),
            allowed_roles: value
                .get("allowedRoles")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(ToOwned::to_owned)
                        .collect()
                })
                .unwrap_or_default(),
            locked_at: value
                .get("lockedAt")
                .and_then(Value::as_i64)
                .unwrap_or_default(),
        })
    }

    pub fn lock_voice_channel(
        &self,
        guild_id: &str,
        channel_id: &str,
        users: &[String],
        roles: &[String],
    ) -> Result<()> {
        let path = self.voice_lock_path();
        let mut object = self.read_json_object(&path)?;
        let mut guild = object
            .get(guild_id)
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        guild.insert(
            channel_id.to_string(),
            serde_json::json!({
                "locked": true,
                "allowedUsers": users,
                "allowedRoles": roles,
                "lockedAt": chrono::Utc::now().timestamp_millis()
            }),
        );
        object.insert(guild_id.to_string(), Value::Object(guild));
        self.write_json_object(&path, object)
    }

    pub fn unlock_voice_channel(&self, guild_id: &str, channel_id: &str) -> Result<bool> {
        let path = self.voice_lock_path();
        let mut object = self.read_json_object(&path)?;
        let mut guild = object
            .get(guild_id)
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let existed = guild.remove(channel_id).is_some();
        if existed {
            object.insert(guild_id.to_string(), Value::Object(guild));
            self.write_json_object(&path, object)?;
        }
        Ok(existed)
    }

    pub fn get_voice_lock(
        &self,
        guild_id: &str,
        channel_id: &str,
    ) -> Result<Option<VoiceLockInfo>> {
        let object = self.read_json_object(&self.voice_lock_path())?;
        Ok(object
            .get(guild_id)
            .and_then(|guild| guild.get(channel_id))
            .and_then(Self::parse_lock_info))
    }

    pub fn update_voice_lock_whitelist(
        &self,
        guild_id: &str,
        channel_id: &str,
        users: &[String],
        roles: &[String],
        add: bool,
    ) -> Result<bool> {
        let Some(mut info) = self.get_voice_lock(guild_id, channel_id)? else {
            return Ok(false);
        };
        for user in users {
            if add {
                if !info.allowed_users.contains(user) {
                    info.allowed_users.push(user.clone())
                }
            } else {
                info.allowed_users.retain(|existing| existing != user);
            }
        }
        for role in roles {
            if add {
                if !info.allowed_roles.contains(role) {
                    info.allowed_roles.push(role.clone())
                }
            } else {
                info.allowed_roles.retain(|existing| existing != role);
            }
        }
        self.lock_voice_channel(
            guild_id,
            channel_id,
            &info.allowed_users,
            &info.allowed_roles,
        )?;
        Ok(true)
    }
}
