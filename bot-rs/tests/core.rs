use sayu_bot_rs::commands::implemented_commands;
use sayu_bot_rs::config::select_token;
use sayu_bot_rs::storage::Storage;
use sayu_bot_rs::text::{
    format_uptime, parse_admin_command, parse_interaction, parse_message_link, ship_percentage,
    weather_info, AdminCommand, ParsedInteraction,
};

#[test]
fn selects_development_token_only_in_development() {
    assert_eq!(select_token("development", "prod", "dev"), "dev");
    assert_eq!(select_token("production", "prod", "dev"), "prod");
    assert_eq!(select_token("anything-else", "prod", "dev"), "prod");
}

#[test]
fn formats_uptime_like_the_node_bot() {
    assert_eq!(format_uptime(0), "0s");
    assert_eq!(format_uptime(59_000), "59s");
    assert_eq!(format_uptime(61_000), "1m 1s");
    assert_eq!(format_uptime(3_661_000), "1h 1m 1s");
    assert_eq!(format_uptime(90_000_000), "1d 1h");
}

#[test]
fn settings_defaults_and_roundtrip_are_compatible() {
    let dir = tempfile::tempdir().unwrap();
    let storage = Storage::new(dir.path()).unwrap();
    assert_eq!(storage.get_setting("maintenance_mode").unwrap(), "0");
    assert_eq!(storage.get_setting("ai_logic").unwrap(), "gemini");
    storage.set_setting("ai_logic", "grok").unwrap();
    assert_eq!(storage.get_setting("ai_logic").unwrap(), "grok");
    assert!(storage.add_admin("123", "Ilham", "test").unwrap());
    assert!(storage.is_admin("123").unwrap());
    assert!(!storage.is_admin("456").unwrap());
}

#[test]
fn analytics_message_and_voice_tracking_match_existing_schema() {
    let dir = tempfile::tempdir().unwrap();
    let storage = Storage::new(dir.path()).unwrap();
    storage.track_message("g1", "u1", "c1", "halo").unwrap();
    assert_eq!(storage.message_count().unwrap(), 1);

    storage.voice_join("g1", "u1", "vc1").unwrap();
    storage.voice_leave("g1", "u1").unwrap();
    assert_eq!(storage.completed_voice_sessions().unwrap(), 1);
    assert_eq!(storage.active_voice_sessions().unwrap(), 0);
}

#[test]
fn chat_history_roundtrips_and_clears() {
    let dir = tempfile::tempdir().unwrap();
    let storage = Storage::new(dir.path()).unwrap();
    let messages = serde_json::json!([{"role":"user","parts":[{"text":"halo"}]}]);
    storage.save_chat_history("u1-c1", &messages).unwrap();
    assert_eq!(storage.load_chat_history("u1-c1").unwrap(), Some(messages));
    storage.clear_chat_history("u1-c1").unwrap();
    assert_eq!(storage.load_chat_history("u1-c1").unwrap(), None);
}

#[test]
fn parses_fun_interactions() {
    assert_eq!(
        parse_interaction("slap <@123>"),
        Some(ParsedInteraction::Action {
            action: "slap".into(),
            target: "123".into()
        })
    );
    assert_eq!(
        parse_interaction("duel <@123>"),
        Some(ParsedInteraction::Duel {
            target: "123".into()
        })
    );
    assert_eq!(
        parse_interaction("ship <@123> <@456>"),
        Some(ParsedInteraction::Ship {
            first: "123".into(),
            second: "456".into()
        })
    );
    assert_eq!(parse_interaction("hello"), None);
}

#[test]
fn ship_percentage_is_deterministic_and_symmetric() {
    let a = ship_percentage("123", "456");
    let b = ship_percentage("456", "123");
    assert_eq!(a, b);
    assert!(a <= 100);
}

#[test]
fn weather_codes_have_indonesian_labels() {
    let clear = weather_info(0);
    assert_eq!(clear.description, "Cerah");
    let storm = weather_info(95);
    assert!(storm.description.contains("Badai"));
}

#[test]
fn weather_config_roundtrips_and_disables() {
    let dir = tempfile::tempdir().unwrap();
    let storage = Storage::new(dir.path()).unwrap();
    storage
        .save_weather_config("g1", "c1", "Ngawi", -7.4, 111.4, 6)
        .unwrap();
    let config = storage.get_weather_config("g1").unwrap().unwrap();
    assert_eq!(config.channel_id, "c1");
    assert_eq!(config.location, "Ngawi");
    assert_eq!(config.send_hour, 6);
    assert!(config.enabled);
    storage.disable_weather("g1").unwrap();
    assert!(storage.get_weather_config("g1").unwrap().is_none());
}

#[test]
fn xbox_config_roundtrips_and_updates_signatures() {
    let dir = tempfile::tempdir().unwrap();
    let storage = Storage::new(dir.path()).unwrap();
    storage
        .save_xbox_config("g1", "c1", Some("r1"), true, false, true)
        .unwrap();
    let config = storage.get_xbox_config("g1").unwrap().unwrap();
    assert_eq!(config.channel_id, "c1");
    assert_eq!(config.role_id.as_deref(), Some("r1"));
    assert!(config.enable_deals);
    assert!(!config.enable_free);
    assert!(config.enable_gamepass);
    storage
        .update_xbox_last_posted("g1", "deals", "a,b")
        .unwrap();
    let config = storage.get_xbox_config("g1").unwrap().unwrap();
    assert_eq!(config.last_posted_deals.as_deref(), Some("a,b"));
    storage.disable_xbox("g1").unwrap();
    assert!(storage.get_xbox_config("g1").unwrap().is_none());
}

#[test]
fn analytics_config_and_user_stats_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let storage = Storage::new(dir.path()).unwrap();
    storage.save_analytics_config("g1", "c1", 2, 9).unwrap();
    let config = storage.get_analytics_config("g1").unwrap().unwrap();
    assert_eq!(config.channel_id, "c1");
    assert_eq!(config.send_day, 2);
    assert_eq!(config.send_hour, 9);
    storage.track_message("g1", "u1", "c1", "halo").unwrap();
    let stats = storage.get_user_stats("g1", "u1").unwrap();
    assert_eq!(stats.messages, 1);
    let leaderboard = storage.weekly_leaderboard("g1").unwrap();
    assert_eq!(leaderboard.len(), 1);
    assert_eq!(leaderboard[0].user_id, "u1");
    assert_eq!(leaderboard[0].messages, 1);
    storage.disable_analytics("g1").unwrap();
    assert!(storage.get_analytics_config("g1").unwrap().is_none());
}

#[test]
fn parses_mention_admin_commands() {
    assert_eq!(
        parse_admin_command("info server", None),
        Some(AdminCommand::ServerInfo)
    );
    assert_eq!(
        parse_admin_command("berapa member sekarang", None),
        Some(AdminCommand::MemberCount)
    );
    assert_eq!(
        parse_admin_command("mute <@123> 10m", Some(123)),
        Some(AdminCommand::Mute {
            target: 123,
            duration_seconds: 600
        })
    );
    assert_eq!(
        parse_admin_command("mute <@123> 2 jam", Some(123)),
        Some(AdminCommand::Mute {
            target: 123,
            duration_seconds: 7200
        })
    );
    assert_eq!(
        parse_admin_command("unmute <@123>", Some(123)),
        Some(AdminCommand::Unmute { target: 123 })
    );
    assert_eq!(
        parse_admin_command("kick <@123>", Some(123)),
        Some(AdminCommand::Kick { target: 123 })
    );
    assert_eq!(
        parse_admin_command("ban <@123>", Some(123)),
        Some(AdminCommand::Ban { target: 123 })
    );
    assert_eq!(
        parse_admin_command("hapus 150 pesan", None),
        Some(AdminCommand::Purge { amount: 100 })
    );
    assert_eq!(parse_admin_command("mute tanpa target", None), None);
}

#[test]
fn implemented_commands_include_core_voice_and_context_commands() {
    let names = implemented_commands()
        .into_iter()
        .map(|command| command_name(command))
        .collect::<Vec<_>>();
    for expected in [
        "ping",
        "analytics",
        "weather",
        "xbox",
        "join",
        "leave",
        "say",
        "voicelock",
        "play",
        "queue",
        "stop",
        "dbbackup",
        "siapo?",
        "Reply as Bot",
    ] {
        assert!(names.contains(&expected), "missing {expected}");
    }
}

fn command_name(command: serenity::builder::CreateCommand) -> &'static str {
    // CreateCommand does not expose its name publicly; use serde as the registration payload does.
    let value = serde_json::to_value(command).unwrap();
    // Leak tiny test strings only.
    Box::leak(
        value
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string()
            .into_boxed_str(),
    )
}

#[test]
fn parses_discord_message_links() {
    assert_eq!(
        parse_message_link("https://discord.com/channels/1/2/3"),
        Some((1, 2, 3))
    );
    assert_eq!(
        parse_message_link("https://canary.discord.com/channels/10/20/30?x=1"),
        Some((10, 20, 30))
    );
    assert_eq!(parse_message_link("not-a-link"), None);
}

#[test]
fn voice_settings_locks_and_bell_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let storage = Storage::new(dir.path()).unwrap();
    storage.set_voice_key("g1", "gadis").unwrap();
    assert_eq!(storage.get_voice_key("g1").unwrap(), "gadis");
    storage.set_bot_welcome("g1", true).unwrap();
    assert!(storage.get_bot_welcome("g1").unwrap());
    storage.set_bell_file_name("g1", "tutturu.mp3").unwrap();
    assert_eq!(storage.get_bell_file_name("g1").unwrap(), "tutturu.mp3");
    assert!(storage.get_bell_enabled("g1").unwrap());
    storage.set_bell_enabled("g1", false).unwrap();
    assert!(!storage.get_bell_enabled("g1").unwrap());
    storage
        .lock_voice_channel("g1", "c1", &["u1".into()], &["r1".into()])
        .unwrap();
    let lock = storage.get_voice_lock("g1", "c1").unwrap().unwrap();
    assert_eq!(lock.allowed_users, vec!["u1"]);
    assert_eq!(lock.allowed_roles, vec!["r1"]);
    assert!(storage.unlock_voice_channel("g1", "c1").unwrap());
    assert!(storage.get_voice_lock("g1", "c1").unwrap().is_none());
}

#[test]
fn audit_log_config_roundtrips_in_existing_json_file() {
    let dir = tempfile::tempdir().unwrap();
    let storage = Storage::new(dir.path()).unwrap();
    storage.set_audit_log_channel("g1", "c1").unwrap();
    assert_eq!(
        storage.get_audit_log_channel("g1").unwrap(),
        Some("c1".to_string())
    );
    assert!(storage.disable_audit_log("g1").unwrap());
    assert_eq!(storage.get_audit_log_channel("g1").unwrap(), None);
}

#[test]
fn analytics_daily_breakdown_and_last_week_counts() {
    let dir = tempfile::tempdir().unwrap();
    let storage = Storage::new(dir.path()).unwrap();
    for _ in 0..3 {
        storage.track_message("g1", "u1", "c1", "halo").unwrap();
    }
    storage.track_message("g1", "u2", "c1", "hai").unwrap();

    let breakdown = storage.daily_message_breakdown("g1").unwrap();
    let total: i64 = breakdown.iter().map(|(_, count)| *count).sum();
    assert_eq!(total, 4);
    assert!(breakdown.iter().all(|(day, _)| (0..=6).contains(day)));
    assert_eq!(storage.last_week_message_count("g1").unwrap(), 0);
}

#[test]
fn parses_ai_report_from_fenced_json() {
    let text = "```json\n{\"narasi\":\"hai\",\"roasts\":[{\"user_id\":\"u1\",\"roast\":\"lol\"}],\"insights\":[\"a\",\"b\"],\"prediksi\":\"rame\"}\n```";
    let report = sayu_bot_rs::report::parse_ai_report(text).unwrap();
    assert_eq!(report.narasi, "hai");
    assert_eq!(report.roasts.len(), 1);
    assert_eq!(report.roasts[0].user_id, "u1");
    assert_eq!(report.insights.len(), 2);
    assert_eq!(report.prediksi, "rame");
    assert!(sayu_bot_rs::report::parse_ai_report("garbage no json").is_none());
}

#[test]
fn chart_url_is_none_without_data_and_quickchart_with_data() {
    assert!(sayu_bot_rs::report::chart_url(&[]).is_none());
    let url = sayu_bot_rs::report::chart_url(&[(0, 5), (1, 9)]).unwrap();
    assert!(url.starts_with("https://quickchart.io/chart?c="));
}

#[test]
fn ascii_graph_marks_peak_day() {
    let graph = sayu_bot_rs::report::ascii_graph(&[(0, 1), (3, 10), (6, 4)]);
    let lines: Vec<&str> = graph.lines().collect();
    assert!(lines[1].contains('🔥'));
    assert!(lines[1].starts_with("Rab"));
    assert!(!lines[0].contains('🔥'));
}

#[test]
fn ai_quota_allows_limit_then_blocks_and_resets_next_day() {
    let dir = tempfile::tempdir().unwrap();
    let storage = Storage::new(dir.path()).unwrap();
    for i in 0..10 {
        assert!(
            storage.check_and_increment_ai_quota("user1", "2026-11-30", 10).unwrap(),
            "use {} should be allowed", i + 1
        );
    }
    assert!(!storage.check_and_increment_ai_quota("user1", "2026-11-30", 10).unwrap());
    // user lain tidak terpengaruh
    assert!(storage.check_and_increment_ai_quota("user2", "2026-11-30", 10).unwrap());
    // hari berikutnya reset
    assert!(storage.check_and_increment_ai_quota("user1", "2026-12-01", 10).unwrap());
}
