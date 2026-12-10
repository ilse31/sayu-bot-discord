#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParsedInteraction {
    Action { action: String, target: String },
    Duel { target: String },
    Ship { first: String, second: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WeatherInfo {
    pub emoji: &'static str,
    pub description: &'static str,
}

pub fn format_uptime(ms: u64) -> String {
    let seconds = ms / 1000;
    let minutes = seconds / 60;
    let hours = minutes / 60;
    let days = hours / 24;

    let mut parts = Vec::new();
    if days > 0 {
        parts.push(format!("{}d", days));
    }
    if hours % 24 > 0 {
        parts.push(format!("{}h", hours % 24));
    }
    if minutes % 60 > 0 {
        parts.push(format!("{}m", minutes % 60));
    }
    if seconds % 60 > 0 || parts.is_empty() {
        parts.push(format!("{}s", seconds % 60));
    }
    parts.join(" ")
}

fn extract_user_mentions(content: &str) -> Vec<String> {
    content
        .split_whitespace()
        .filter_map(|token| {
            let token = token.trim_matches(|c| c == ',' || c == '.' || c == '!' || c == '?');
            let without_prefix = token
                .strip_prefix("<@!")
                .or_else(|| token.strip_prefix("<@"))?;
            let inner = without_prefix.strip_suffix('>')?;
            if inner.chars().all(|c| c.is_ascii_digit()) {
                Some(inner.to_string())
            } else {
                None
            }
        })
        .collect()
}

pub fn parse_interaction(content: &str) -> Option<ParsedInteraction> {
    let lower = content.to_lowercase();
    let trimmed = lower.trim();
    let mentions = extract_user_mentions(content);

    for action in ["gampar", "slap", "kiss", "hug", "pat"] {
        if trimmed.starts_with(action) {
            if let Some(target) = mentions.first() {
                return Some(ParsedInteraction::Action {
                    action: action.to_string(),
                    target: target.clone(),
                });
            }
        }
    }

    if trimmed.starts_with("duel") {
        if let Some(target) = mentions.first() {
            return Some(ParsedInteraction::Duel {
                target: target.clone(),
            });
        }
    }

    if trimmed.starts_with("ship") && mentions.len() >= 2 {
        return Some(ParsedInteraction::Ship {
            first: mentions[0].clone(),
            second: mentions[1].clone(),
        });
    }

    None
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdminCommand {
    ServerInfo,
    MemberCount,
    Mute { target: u64, duration_seconds: u64 },
    Unmute { target: u64 },
    Kick { target: u64 },
    Ban { target: u64 },
    Purge { amount: u64 },
}

fn duration_seconds(content: &str) -> u64 {
    let words: Vec<&str> = content.split_whitespace().collect();
    for (index, word) in words.iter().enumerate() {
        let digits: String = word.chars().take_while(|c| c.is_ascii_digit()).collect();
        if digits.is_empty() {
            continue;
        }
        let Ok(value) = digits.parse::<u64>() else {
            continue;
        };
        let suffix = word[digits.len()..].to_lowercase();
        let next = words.get(index + 1).copied().unwrap_or("").to_lowercase();
        let unit = if suffix.is_empty() {
            next.as_str()
        } else {
            suffix.as_str()
        };
        if ["h", "jam", "hour", "hours"].contains(&unit) {
            return value * 3600;
        }
        if ["d", "hari", "day", "days"].contains(&unit) {
            return value * 86_400;
        }
        if ["m", "min", "menit", "minute", "minutes"].contains(&unit) {
            return value * 60;
        }
    }
    5 * 60
}

pub fn parse_admin_command(content: &str, target: Option<u64>) -> Option<AdminCommand> {
    let lower = content.to_lowercase();
    let trimmed = lower.trim();

    if trimmed.contains("info server") || trimmed.contains("server info") {
        return Some(AdminCommand::ServerInfo);
    }
    if trimmed.contains("berapa member sekarang")
        || trimmed.contains("member count")
        || trimmed.contains("berapa anggota sekarang")
        || trimmed.contains("jumlah member")
    {
        return Some(AdminCommand::MemberCount);
    }

    if let Some(target) = target {
        if trimmed.starts_with("mute ") {
            return Some(AdminCommand::Mute {
                target,
                duration_seconds: duration_seconds(content),
            });
        }
        if trimmed.starts_with("unmute ") {
            return Some(AdminCommand::Unmute { target });
        }
        if trimmed.starts_with("kick ") {
            return Some(AdminCommand::Kick { target });
        }
        if trimmed.starts_with("ban ") {
            return Some(AdminCommand::Ban { target });
        }
    }

    let words: Vec<&str> = trimmed.split_whitespace().collect();
    for index in 0..words.len().saturating_sub(1) {
        if ["hapus", "purge", "delete"].contains(&words[index]) {
            if let Ok(amount) = words[index + 1].parse::<u64>() {
                return Some(AdminCommand::Purge {
                    amount: amount.min(100),
                });
            }
        }
    }

    None
}

pub fn parse_message_link(link: &str) -> Option<(u64, u64, u64)> {
    let parts: Vec<&str> = link.split('/').collect();
    let index = parts.iter().position(|part| *part == "channels")?;
    if parts.len() <= index + 3 {
        return None;
    }
    let guild = parts.get(index + 1)?.parse().ok()?;
    let channel = parts.get(index + 2)?.parse().ok()?;
    let message = parts.get(index + 3)?.split('?').next()?.parse().ok()?;
    Some((guild, channel, message))
}

pub fn ship_percentage(first: &str, second: &str) -> u8 {
    let mut ids = [first, second];
    ids.sort();
    let combined = ids.concat();
    let mut hash: i32 = 0;
    for byte in combined.bytes() {
        hash = hash
            .wrapping_shl(5)
            .wrapping_sub(hash)
            .wrapping_add(byte as i32);
    }
    (hash.wrapping_abs() % 101) as u8
}

pub fn weather_info(code: i64) -> WeatherInfo {
    match code {
        0 => WeatherInfo {
            emoji: "☀️",
            description: "Cerah",
        },
        1 => WeatherInfo {
            emoji: "🌤️",
            description: "Cerah Berawan",
        },
        2 => WeatherInfo {
            emoji: "⛅",
            description: "Berawan Sebagian",
        },
        3 => WeatherInfo {
            emoji: "☁️",
            description: "Berawan",
        },
        45 => WeatherInfo {
            emoji: "🌫️",
            description: "Berkabut",
        },
        48 => WeatherInfo {
            emoji: "🌫️",
            description: "Kabut Tebal",
        },
        51 => WeatherInfo {
            emoji: "🌧️",
            description: "Gerimis Ringan",
        },
        53 => WeatherInfo {
            emoji: "🌧️",
            description: "Gerimis",
        },
        55 => WeatherInfo {
            emoji: "🌧️",
            description: "Gerimis Lebat",
        },
        61 => WeatherInfo {
            emoji: "🌧️",
            description: "Hujan Ringan",
        },
        63 => WeatherInfo {
            emoji: "🌧️",
            description: "Hujan Sedang",
        },
        65 => WeatherInfo {
            emoji: "🌧️",
            description: "Hujan Lebat",
        },
        71 => WeatherInfo {
            emoji: "❄️",
            description: "Salju Ringan",
        },
        73 => WeatherInfo {
            emoji: "❄️",
            description: "Salju Sedang",
        },
        75 => WeatherInfo {
            emoji: "❄️",
            description: "Salju Lebat",
        },
        80 => WeatherInfo {
            emoji: "🌦️",
            description: "Hujan Ringan",
        },
        81 => WeatherInfo {
            emoji: "🌦️",
            description: "Hujan Sedang",
        },
        82 => WeatherInfo {
            emoji: "⛈️",
            description: "Hujan Lebat",
        },
        95 => WeatherInfo {
            emoji: "⛈️",
            description: "Badai Petir",
        },
        96 => WeatherInfo {
            emoji: "⛈️",
            description: "Badai + Hujan Es Ringan",
        },
        99 => WeatherInfo {
            emoji: "⛈️",
            description: "Badai + Hujan Es Lebat",
        },
        _ => WeatherInfo {
            emoji: "🌡️",
            description: "Unknown",
        },
    }
}

// Pilihan poll dipisah "|" atau ","; 2-5 pilihan (1 baris tombol), label dipotong 80 char (limit Discord).
pub fn parse_poll_options(raw: &str) -> Option<Vec<String>> {
    let sep = if raw.contains('|') { '|' } else { ',' };
    let options: Vec<String> = raw
        .split(sep)
        .map(|part| part.trim().chars().take(80).collect::<String>())
        .filter(|part| !part.is_empty())
        .collect();
    (2..=5).contains(&options.len()).then_some(options)
}

pub fn format_poll(options: &[String], counts: &[i64]) -> String {
    let total: i64 = counts.iter().sum();
    let mut lines: Vec<String> = options
        .iter()
        .enumerate()
        .map(|(i, option)| {
            let count = counts.get(i).copied().unwrap_or(0);
            let percent = if total > 0 { count * 100 / total } else { 0 };
            let filled = (percent / 10) as usize;
            format!(
                "**{}. {}**\n`{}{}` {}% ({} vote)",
                i + 1,
                option,
                "█".repeat(filled),
                "░".repeat(10 - filled),
                percent,
                count
            )
        })
        .collect();
    lines.push(format!("\nTotal: **{}** vote", total));
    lines.join("\n")
}

// Format DD-MM atau DD-MM-YYYY (pemisah - atau /). Tanpa tahun dicek pakai 2000 (kabisat) agar 29-02 valid.
pub fn parse_birthday(raw: &str, current_year: i32) -> Option<(u32, u32, Option<i32>)> {
    let parts: Vec<&str> = raw.trim().split(['-', '/']).map(str::trim).collect();
    let (day, month) = (parts.first()?.parse().ok()?, parts.get(1)?.parse().ok()?);
    let year = match parts.get(2) {
        Some(year) => Some(
            year.parse::<i32>()
                .ok()
                .filter(|y| (1900..=current_year).contains(y))?,
        ),
        None => None,
    };
    if parts.len() > 3 {
        return None;
    }
    chrono::NaiveDate::from_ymd_opt(year.unwrap_or(2000), month, day).map(|_| (day, month, year))
}

// Ulang tahun 29 Feb dirayakan 28 Feb di tahun non-kabisat.
pub fn is_birthday_on(day: u32, month: u32, date: chrono::NaiveDate) -> bool {
    use chrono::Datelike;
    let leap = chrono::NaiveDate::from_ymd_opt(date.year(), 2, 29).is_some();
    let (day, month) = if (day, month) == (29, 2) && !leap {
        (28, 2)
    } else {
        (day, month)
    };
    date.day() == day && date.month() == month
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangelogCommit {
    pub sha: String,
    pub message: String,
    pub author: String,
    pub date: String,
}

pub fn parse_commits(data: &serde_json::Value) -> Vec<ChangelogCommit> {
    data.as_array()
        .into_iter()
        .flatten()
        .map(|commit| {
            let sha: String = commit
                .get("sha")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .chars()
                .take(7)
                .collect();
            let message = commit
                .pointer("/commit/message")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("No message")
                .lines()
                .next()
                .unwrap_or("No message");
            let mut chars = message.chars();
            let truncated: String = chars.by_ref().take(57).collect();
            let message = if message.chars().count() > 60 {
                format!("{truncated}...")
            } else {
                message.to_string()
            };
            let author = commit
                .pointer("/commit/author/name")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("Unknown")
                .to_string();
            let date = commit
                .pointer("/commit/author/date")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_string();
            ChangelogCommit {
                sha,
                message,
                author,
                date,
            }
        })
        .collect()
}

pub fn relative_time(date: &str) -> String {
    let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(date) else {
        return date.to_string();
    };
    let seconds = chrono::Utc::now()
        .signed_duration_since(parsed)
        .num_seconds();
    if seconds < 0 {
        return "Baru saja".to_string();
    }
    let minutes = seconds / 60;
    let hours = minutes / 60;
    let days = hours / 24;
    if days > 30 {
        parsed.format("%d/%m/%Y").to_string()
    } else if days > 0 {
        format!("{days} hari lalu")
    } else if hours > 0 {
        format!("{hours} jam lalu")
    } else if minutes > 0 {
        format!("{minutes} menit lalu")
    } else {
        "Baru saja".to_string()
    }
}
