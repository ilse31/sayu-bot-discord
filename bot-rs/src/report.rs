use anyhow::Result;
use serde::Deserialize;
use serde_json::json;
use serenity::builder::{CreateEmbed, CreateEmbedFooter};

use crate::storage::Storage;

const DAY_NAMES: [&str; 7] = ["Min", "Sen", "Sel", "Rab", "Kam", "Jum", "Sab"];

#[derive(Debug, Deserialize, Default)]
pub struct AiReport {
    #[serde(default)]
    pub narasi: String,
    #[serde(default)]
    pub roasts: Vec<Roast>,
    #[serde(default)]
    pub insights: Vec<String>,
    #[serde(default)]
    pub prediksi: String,
}

#[derive(Debug, Deserialize)]
pub struct Roast {
    pub user_id: String,
    pub roast: String,
}

pub fn parse_ai_report(text: &str) -> Option<AiReport> {
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    serde_json::from_str(&text[start..=end]).ok()
}

pub fn chart_url(daily: &[(i64, i64)]) -> Option<String> {
    if daily.is_empty() {
        return None;
    }
    let labels: Vec<&str> = daily
        .iter()
        .map(|(day, _)| DAY_NAMES.get(*day as usize).copied().unwrap_or("?"))
        .collect();
    let data: Vec<i64> = daily.iter().map(|(_, count)| *count).collect();
    let peak = data
        .iter()
        .position(|count| *count == data.iter().max().copied().unwrap_or(0))
        .unwrap_or(0);
    let colors: Vec<&str> = (0..data.len())
        .map(|i| {
            if i == peak {
                "rgba(255, 159, 64, 0.8)"
            } else {
                "rgba(88, 101, 242, 0.8)"
            }
        })
        .collect();
    let borders: Vec<&str> = (0..data.len())
        .map(|i| {
            if i == peak {
                "rgba(255, 159, 64, 1)"
            } else {
                "rgba(88, 101, 242, 1)"
            }
        })
        .collect();
    let config = serde_json::to_string(&json!({
        "type": "bar",
        "data": {
            "labels": labels,
            "datasets": [{
                "label": "Messages",
                "data": data,
                "backgroundColor": colors,
                "borderColor": borders,
                "borderWidth": 2,
                "borderRadius": 8
            }]
        },
        "options": {
            "plugins": {
                "title": {
                    "display": true,
                    "text": "📈 Aktivitas Harian",
                    "color": "#ffffff",
                    "font": { "size": 18, "weight": "bold" }
                },
                "legend": { "display": false },
                "datalabels": {
                    "anchor": "end",
                    "align": "top",
                    "color": "#ffffff",
                    "font": { "weight": "bold", "size": 12 }
                }
            },
            "scales": {
                "y": {
                    "beginAtZero": true,
                    "grid": { "color": "rgba(255,255,255,0.1)" },
                    "ticks": { "color": "#ffffff" }
                },
                "x": {
                    "grid": { "display": false },
                    "ticks": { "color": "#ffffff", "font": { "weight": "bold" } }
                }
            }
        }
    }))
    .ok()?;
    let url = reqwest::Url::parse_with_params(
        "https://quickchart.io/chart",
        &[
            ("c", config.as_str()),
            ("backgroundColor", "#313338"),
            ("width", "600"),
            ("height", "300"),
        ],
    )
    .ok()?;
    let url = url.to_string();
    // shortcut: Discord embed image URLs cap at ~2000 chars; beyond that the caller falls back to the ASCII graph.
    if url.len() > 2000 {
        None
    } else {
        Some(url)
    }
}

pub fn ascii_graph(daily: &[(i64, i64)]) -> String {
    if daily.is_empty() {
        return "No data available".to_string();
    }
    let max = daily
        .iter()
        .map(|(_, count)| *count)
        .max()
        .unwrap_or(0)
        .max(1);
    let mut graph = String::new();
    for (day, count) in daily {
        let name = DAY_NAMES.get(*day as usize).copied().unwrap_or("?");
        let filled = ((*count * 15 + max / 2) / max) as usize;
        let bar = "▓".repeat(filled) + &"░".repeat(15 - filled.min(15));
        let peak = if *count == max { " 🔥" } else { "" };
        graph.push_str(&format!("{} │{}│ {:>5}{}\n", name, bar, count, peak));
    }
    graph.trim_end().to_string()
}

fn format_duration(seconds: i64) -> String {
    if seconds < 60 {
        return "< 1m".to_string();
    }
    let hours = seconds / 3600;
    let minutes = (seconds % 3600) / 60;
    if hours > 0 {
        format!("{}h {}m", hours, minutes)
    } else {
        format!("{}m", minutes)
    }
}

fn clamp_field(value: &str) -> String {
    value.chars().take(1024).collect()
}

pub async fn build_weekly_report(
    storage: &Storage,
    mimo_key: Option<&str>,
    guild_id: &str,
) -> Result<CreateEmbed> {
    let leaderboard = storage.weekly_leaderboard(guild_id)?;
    let daily = storage.daily_message_breakdown(guild_id)?;
    let last_week = storage.last_week_message_count(guild_id)?;

    let total_messages: i64 = daily.iter().map(|(_, count)| *count).sum();
    let total_voice: i64 = leaderboard.iter().map(|row| row.voice_seconds).sum();
    // shortcut: leaderboard is LIMIT 10 so active members caps at 10, upgrade to COUNT DISTINCT if the limit grows.
    let active_members = leaderboard.len();

    let (peak_day, peak_count) = daily
        .iter()
        .max_by_key(|(_, count)| *count)
        .map(|(day, count)| (DAY_NAMES.get(*day as usize).copied().unwrap_or("?"), *count))
        .unwrap_or(("N/A", 0));

    let top = &leaderboard[..leaderboard.len().min(5)];
    let top_lines = top
        .iter()
        .enumerate()
        .map(|(i, m)| {
            format!(
                "{}. User {}: {} msg, {} voice",
                i + 1,
                m.user_id,
                m.messages,
                format_duration(m.voice_seconds)
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let roast_ids: Vec<String> = (0..5)
        .map(|i| {
            top.get(i)
                .map(|m| m.user_id.clone())
                .unwrap_or_else(|| "0".to_string())
        })
        .collect();
    let prompt = format!(
        "Kamu adalah Rudy (Bad Rudy), bot Discord dengan gaya sarkas, savage, dan ngeselin.\n\
        \n\
        DATA AKTIVITAS SERVER MINGGU INI:\n\
        - Total messages: {} (minggu lalu: {})\n\
        - Total voice hours: {}\n\
        - Active members: {}\n\
        - Peak day: {} ({} messages)\n\
        \n\
        TOP 5 MEMBERS:\n\
        {}\n\
        \n\
        TUGAS: Buatkan weekly report dengan format JSON (HANYA JSON, tanpa markdown):\n\
        {{\n\
          \"narasi\": \"1 paragraf pembuka yang engaging, max 80 kata...\",\n\
          \"roasts\": [\n\
            {{\"user_id\": \"{}\", \"roast\": \"komentar lucu...\"}},\n\
            {{\"user_id\": \"{}\", \"roast\": \"komentar lucu...\"}},\n\
            {{\"user_id\": \"{}\", \"roast\": \"komentar lucu...\"}},\n\
            {{\"user_id\": \"{}\", \"roast\": \"komentar lucu...\"}},\n\
            {{\"user_id\": \"{}\", \"roast\": \"komentar lucu...\"}}\n\
          ],\n\
          \"insights\": [\"insight 1\", \"insight 2\", \"insight 3\"],\n\
          \"prediksi\": \"prediksi singkat...\"\n\
        }}\n\
        \n\
        RULES:\n\
        - Gaya bahasa: casual, campur Indo-Inggris, pake \"gue/lu\"\n\
        - Roast harus lucu tapi gak offensive\n\
        - narasi max 80 kata, tiap roast max 15 kata, insight max 15 kata\n\
        - Response HARUS valid JSON",
        total_messages,
        last_week,
        format_duration(total_voice),
        active_members,
        peak_day,
        peak_count,
        top_lines,
        roast_ids[0],
        roast_ids[1],
        roast_ids[2],
        roast_ids[3],
        roast_ids[4],
    );

    let model = crate::ai::model_for_logic(&storage.get_setting("ai_logic").unwrap_or_default());
    let report = match crate::ai::generate_response(mimo_key, model, &prompt, &json!([])).await {
        Ok(text) => parse_ai_report(&text).unwrap_or_else(|| {
            tracing::warn!("analytics AI response had no valid JSON, using fallback");
            fallback_report(total_messages, total_voice, &leaderboard)
        }),
        Err(error) => {
            tracing::warn!(error = %error, "analytics AI generation failed, using fallback");
            fallback_report(total_messages, total_voice, &leaderboard)
        }
    };

    let msg_change = if last_week > 0 {
        ((total_messages - last_week) * 100 + last_week / 2) / last_week
    } else {
        0
    };
    let msg_trend = if msg_change >= 0 {
        format!("+{}% ⬆️", msg_change)
    } else {
        format!("{}% ⬇️", msg_change)
    };

    let medals = ["🥇", "🥈", "🥉", "4️⃣", "5️⃣"];
    let mut leaderboard_text = String::new();
    for (i, m) in top.iter().enumerate() {
        leaderboard_text.push_str(&format!(
            "{} <@{}>\n╰ 💬 {} msg  •  🎙️ {}\n",
            medals[i],
            m.user_id,
            m.messages,
            format_duration(m.voice_seconds)
        ));
        if let Some(roast) = report.roasts.iter().find(|r| r.user_id == m.user_id) {
            leaderboard_text.push_str(&format!("╰ *\"{}\"*\n", roast.roast));
        }
        leaderboard_text.push('\n');
    }
    if leaderboard_text.is_empty() {
        leaderboard_text = "No activity this week".to_string();
    }

    let insights = if report.insights.is_empty() {
        "No insights".to_string()
    } else {
        report
            .insights
            .iter()
            .enumerate()
            .map(|(i, s)| format!("**{}.** {}", i + 1, s))
            .collect::<Vec<_>>()
            .join("\n")
    };

    let now = chrono::Local::now();
    let week_ago = now - chrono::Duration::days(7);
    let date_range = format!(
        "{} - {}",
        week_ago.format("%-d/%-m/%Y"),
        now.format("%-d/%-m/%Y")
    );

    let mut embed = CreateEmbed::new()
        .title("📊 WEEKLY SERVER REPORT")
        .description(format!(
            "**📅 {}**\n\n{}",
            date_range,
            if report.narasi.is_empty() {
                "Weekly report!"
            } else {
                &report.narasi
            }
        ))
        .colour(0x5865F2)
        .field(
            "🏆 TOP 5 LEADERBOARD",
            clamp_field(&leaderboard_text),
            false,
        )
        .field("💡 AI INSIGHTS", clamp_field(&insights), false)
        .field(
            "📊 WEEKLY STATS",
            format!(
                "💬 **Messages:** {} ({})\n🎙️ **Voice Time:** {}\n👥 **Active Members:** {}",
                total_messages,
                msg_trend,
                format_duration(total_voice),
                active_members
            ),
            true,
        )
        .field(
            "🔮 PREDIKSI",
            clamp_field(&format!(
                "> {}",
                if report.prediksi.is_empty() {
                    "Keep up the good work!"
                } else {
                    &report.prediksi
                }
            )),
            true,
        )
        .footer(CreateEmbedFooter::new(
            "🤖 Powered by Rudy Analytics • /analytics stats untuk stats pribadi",
        ))
        .timestamp(serenity::model::Timestamp::now());

    match chart_url(&daily) {
        Some(url) => embed = embed.image(url),
        None => {
            embed = embed.field(
                "📈 AKTIVITAS HARIAN",
                format!("```\n{}\n```", ascii_graph(&daily)),
                false,
            );
        }
    }

    Ok(embed)
}

fn fallback_report(
    total_messages: i64,
    total_voice: i64,
    leaderboard: &[crate::storage::LeaderboardRow],
) -> AiReport {
    AiReport {
        narasi: format!(
            "Weekly report minggu ini! Ada {} pesan dan {} voice time. Keep it up! 🔥",
            total_messages,
            format_duration(total_voice)
        ),
        roasts: leaderboard
            .iter()
            .take(5)
            .map(|m| Roast {
                user_id: m.user_id.clone(),
                roast: "Good job!".to_string(),
            })
            .collect(),
        insights: vec![
            "Server aktif minggu ini!".to_string(),
            "Keep the energy going!".to_string(),
        ],
        prediksi: "Semoga minggu depan lebih rame lagi!".to_string(),
    }
}
