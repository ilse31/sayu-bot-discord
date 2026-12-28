use sayu_bot_rs::commands::implemented_commands;
use sayu_bot_rs::config::select_token;
use sayu_bot_rs::storage::Storage;
use sayu_bot_rs::text::{
    format_poll, format_uptime, is_birthday_on, parse_admin_command, parse_birthday, parse_commits,
    parse_interaction, parse_message_link, parse_poll_options, relative_time, ship_percentage,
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
    assert_eq!(storage.get_setting("ai_logic").unwrap(), "flash");
    storage.set_setting("ai_logic", "pro").unwrap();
    assert_eq!(storage.get_setting("ai_logic").unwrap(), "pro");
    assert!(storage.add_admin("123", "Ilham", "test").unwrap());
    assert!(storage.is_admin("123").unwrap());
    assert!(!storage.is_admin("456").unwrap());
}

#[test]
fn ai_logic_legacy_values_migrate_on_startup() {
    let dir = tempfile::tempdir().unwrap();
    {
        let storage = Storage::new(dir.path()).unwrap();
        storage.set_setting("ai_logic", "gemini").unwrap();
    }
    {
        let storage = Storage::new(dir.path()).unwrap();
        assert_eq!(storage.get_setting("ai_logic").unwrap(), "flash");
        storage.set_setting("ai_logic", "grok").unwrap();
    }
    {
        let storage = Storage::new(dir.path()).unwrap();
        assert_eq!(storage.get_setting("ai_logic").unwrap(), "pro");
        storage.set_setting("ai_logic", "deepseek").unwrap();
    }
    let storage = Storage::new(dir.path()).unwrap();
    assert_eq!(storage.get_setting("ai_logic").unwrap(), "pro");
}

#[test]
fn ai_logic_maps_to_mimo_models() {
    use sayu_bot_rs::ai::model_for_logic;
    assert_eq!(model_for_logic("flash"), "mimo-v2.6-flash");
    assert_eq!(model_for_logic("pro"), "mimo-v2.6-pro");
    assert_eq!(model_for_logic("gemini"), "mimo-v2.6-flash");
    assert_eq!(model_for_logic(""), "mimo-v2.6-flash");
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
        "poll",
        "birthday",
        "analytics",
        "weather",
        "xbox",
        "join",
        "leave",
        "say",
        "voicelock",
        "play",
        "lyrics",
        "queue",
        "remove",
        "skip",
        "stop",
        "pause",
        "resume",
        "nowplaying",
        "shuffle",
        "loop",
        "status",
        "dbbackup",
        "logic",
        "logiccheck",
        "voicechat",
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
            storage
                .check_and_increment_ai_quota("user1", "2026-11-30", 10)
                .unwrap(),
            "use {} should be allowed",
            i + 1
        );
    }
    assert!(!storage
        .check_and_increment_ai_quota("user1", "2026-11-30", 10)
        .unwrap());
    // user lain tidak terpengaruh
    assert!(storage
        .check_and_increment_ai_quota("user2", "2026-11-30", 10)
        .unwrap());
    // hari berikutnya reset
    assert!(storage
        .check_and_increment_ai_quota("user1", "2026-12-01", 10)
        .unwrap());
}

#[test]
fn parses_poll_options() {
    assert_eq!(
        parse_poll_options("Nasi | Mie, goreng | "),
        Some(vec!["Nasi".to_string(), "Mie, goreng".to_string()])
    );
    assert_eq!(
        parse_poll_options("a,b,c"),
        Some(vec!["a".to_string(), "b".to_string(), "c".to_string()])
    );
    assert_eq!(parse_poll_options("cuma satu"), None);
    assert_eq!(parse_poll_options("1,2,3,4,5,6"), None);
    assert_eq!(parse_poll_options(&"x".repeat(100)).map(|_| ()), None);
    assert_eq!(
        parse_poll_options(&format!("{},b", "x".repeat(100))).unwrap()[0].len(),
        80
    );
}

#[test]
fn poll_votes_toggle_and_switch() {
    let dir = tempfile::tempdir().unwrap();
    let storage = Storage::new(dir.path()).unwrap();
    assert_eq!(storage.vote_poll("m", "u1", 0, 2).unwrap(), vec![1, 0]);
    assert_eq!(storage.vote_poll("m", "u2", 0, 2).unwrap(), vec![2, 0]);
    assert_eq!(storage.vote_poll("m", "u1", 1, 2).unwrap(), vec![1, 1]);
    assert_eq!(storage.vote_poll("m", "u1", 1, 2).unwrap(), vec![1, 0]);
    assert_eq!(storage.vote_poll("other", "u1", 1, 2).unwrap(), vec![0, 1]);
    assert_eq!(
        storage.poll_voters("m").unwrap(),
        vec![("u2".to_string(), 0)]
    );
    let text = format_poll(&["A".to_string(), "B".to_string()], &[1, 3]);
    assert!(
        text.contains("25% (1 vote)")
            && text.contains("75% (3 vote)")
            && text.contains("Total: **4**")
    );
}

#[test]
fn parses_birthday_dates() {
    assert_eq!(parse_birthday("17-08", 2026), Some((17, 8, None)));
    assert_eq!(parse_birthday(" 1/1 ", 2026), Some((1, 1, None)));
    assert_eq!(parse_birthday("29-02", 2026), Some((29, 2, None)));
    assert_eq!(
        parse_birthday("17-08-1995", 2026),
        Some((17, 8, Some(1995)))
    );
    assert_eq!(
        parse_birthday("29-02-2000", 2026),
        Some((29, 2, Some(2000)))
    );
    assert_eq!(parse_birthday("29-02-2001", 2026), None);
    assert_eq!(parse_birthday("01-01-1800", 2026), None);
    assert_eq!(parse_birthday("01-01-2030", 2026), None);
    assert_eq!(parse_birthday("01-01-2000-1", 2026), None);
    assert_eq!(parse_birthday("31-04", 2026), None);
    assert_eq!(parse_birthday("17 Agustus", 2026), None);
}

#[test]
fn birthday_matches_today_and_handles_leap_day() {
    let date = |y, m, d| chrono::NaiveDate::from_ymd_opt(y, m, d).unwrap();
    assert!(is_birthday_on(17, 8, date(2026, 8, 17)));
    assert!(!is_birthday_on(17, 8, date(2026, 8, 18)));
    assert!(is_birthday_on(29, 2, date(2027, 2, 28)));
    assert!(is_birthday_on(29, 2, date(2028, 2, 29)));
    assert!(!is_birthday_on(29, 2, date(2028, 2, 28)));
}

#[test]
fn due_birthdays_respect_channel_hour_and_announce_once() {
    let dir = tempfile::tempdir().unwrap();
    let storage = Storage::new(dir.path()).unwrap();
    let today = chrono::NaiveDate::from_ymd_opt(2026, 8, 17).unwrap();
    storage.set_birthday("g", "u1", 17, 8, Some(2000)).unwrap();
    storage.set_birthday("g", "u2", 18, 8, None).unwrap();
    assert!(storage.due_birthdays(today, 12).unwrap().is_empty());
    storage.set_birthday_config("g", "c", 9, Some("r")).unwrap();
    assert!(storage.due_birthdays(today, 8).unwrap().is_empty());
    let due = storage.due_birthdays(today, 9).unwrap();
    assert_eq!(due.len(), 1);
    assert_eq!(
        (
            due[0].user_id.as_str(),
            due[0].year,
            due[0].role_id.as_deref()
        ),
        ("u1", Some(2000), Some("r"))
    );

    storage
        .mark_birthday_announced("g", "u1", today, Some("r"))
        .unwrap();
    assert!(storage.due_birthdays(today, 23).unwrap().is_empty());
    // Ganti tanggal di hari yang sama tidak memicu ucapan ulang.
    storage.set_birthday("g", "u1", 17, 8, None).unwrap();
    assert!(storage.due_birthdays(today, 23).unwrap().is_empty());
    let next_year = chrono::NaiveDate::from_ymd_opt(2027, 8, 17).unwrap();
    assert_eq!(storage.due_birthdays(next_year, 9).unwrap().len(), 1);

    assert!(storage.birthday_roles_to_remove(today).unwrap().is_empty());
    let tomorrow = today.succ_opt().unwrap();
    assert_eq!(
        storage.birthday_roles_to_remove(tomorrow).unwrap(),
        vec![("g".to_string(), "u1".to_string(), "r".to_string())]
    );
    storage.clear_birthday_role("g", "u1").unwrap();
    assert!(storage
        .birthday_roles_to_remove(tomorrow)
        .unwrap()
        .is_empty());

    assert_eq!(storage.remove_birthday("g", "u1").unwrap(), Some(None));
    assert_eq!(storage.remove_birthday("g", "u1").unwrap(), None);
    assert_eq!(
        storage.guild_birthdays("g").unwrap(),
        vec![("u2".to_string(), 18, 8, None)]
    );
}

#[test]
fn polls_expire_and_delete_their_votes() {
    let dir = tempfile::tempdir().unwrap();
    let storage = Storage::new(dir.path()).unwrap();
    storage.create_poll("m1", "c", "creator", 100).unwrap();
    storage.create_poll("m2", "c", "creator", 200).unwrap();
    storage.vote_poll("m1", "u", 0, 2).unwrap();
    assert_eq!(
        storage.get_poll("m1").unwrap(),
        Some(("creator".to_string(), 100))
    );
    assert_eq!(
        storage.expired_polls(150).unwrap(),
        vec![("m1".to_string(), "c".to_string())]
    );
    storage.delete_poll("m1").unwrap();
    assert_eq!(storage.get_poll("m1").unwrap(), None);
    assert!(storage.poll_voters("m1").unwrap().is_empty());
    assert_eq!(storage.expired_polls(250).unwrap().len(), 1);
}

#[test]
fn parses_github_commits_like_the_node_changelog() {
    let long_message = format!("{}\nbody ignored", "x".repeat(61));
    let data = serde_json::json!([
        {
            "sha": "abcdef1234567890",
            "commit": {
                "message": "fix: something",
                "author": { "name": "Ilham", "date": "2026-12-01T10:00:00Z" }
            }
        },
        {
            "sha": "1234567890abcdef",
            "commit": {
                "message": long_message,
                "author": { "name": "Budi", "date": "2026-11-01T10:00:00Z" }
            }
        }
    ]);
    let commits = parse_commits(&data);
    assert_eq!(commits.len(), 2);
    assert_eq!(commits[0].sha, "abcdef1");
    assert_eq!(commits[0].message, "fix: something");
    assert_eq!(commits[0].author, "Ilham");
    assert_eq!(commits[1].message, format!("{}...", "x".repeat(57)));
    assert_eq!(commits[1].sha, "1234567");
}

#[test]
fn relative_time_matches_the_node_bot() {
    use chrono::Duration;
    let now = chrono::Utc::now();
    let iso = |offset: Duration| (now - offset).to_rfc3339();
    assert_eq!(relative_time(&iso(Duration::seconds(30))), "Baru saja");
    assert_eq!(
        relative_time(&iso(Duration::minutes(5) + Duration::seconds(30))),
        "5 menit lalu"
    );
    assert_eq!(
        relative_time(&iso(Duration::hours(3) + Duration::minutes(5))),
        "3 jam lalu"
    );
    assert_eq!(
        relative_time(&iso(Duration::days(2) + Duration::hours(1))),
        "2 hari lalu"
    );
    let old = now - Duration::days(60);
    assert_eq!(
        relative_time(&old.to_rfc3339()),
        old.format("%d/%m/%Y").to_string()
    );
    assert_eq!(relative_time("bukan tanggal"), "bukan tanggal");
}

#[test]
fn queue_clear_policy_allows_owner_dj_or_admin() {
    use sayu_bot_rs::bot::may_clear_queue;
    assert!(may_clear_queue(&["u1", "u1"], "u1", false));
    assert!(may_clear_queue(&["u1", "u2"], "u1", true));
    assert!(!may_clear_queue(&["u1", "u2"], "u1", false));
    let empty: [&str; 0] = [];
    assert!(may_clear_queue(&empty, "u1", false));
}

#[test]
fn analytics_test_data_counts_and_clears_per_guild() {
    let dir = tempfile::tempdir().unwrap();
    let storage = Storage::new(dir.path()).unwrap();
    let users = vec!["1".to_string(), "2".to_string()];
    let (messages, voice) = storage.seed_analytics("g", &users, 3).unwrap();
    storage.seed_analytics("other", &users, 1).unwrap();
    assert_eq!(messages, 2 * 3 * 20);
    assert_eq!(voice, 2 * 3);
    assert_eq!(storage.analytics_counts("g").unwrap(), (messages, voice));
    // Seeded rows must show up in the same weekly queries as real ones.
    assert_eq!(storage.get_user_stats("g", "1").unwrap().messages, 60);
    assert_eq!(storage.clear_analytics("g").unwrap(), (messages, voice));
    assert_eq!(storage.analytics_counts("g").unwrap(), (0, 0));
    assert_ne!(storage.analytics_counts("other").unwrap(), (0, 0));
}

#[test]
fn one_server_cannot_touch_another_servers_data() {
    let dir = tempfile::tempdir().unwrap();
    let storage = Storage::new(dir.path()).unwrap();

    let history = serde_json::json!([]);
    storage.save_chat_history("1", &history).unwrap();
    storage.save_chat_history("2", &history).unwrap();
    assert_eq!(storage.clear_chat_history("1").unwrap(), 1);
    assert!(storage.load_chat_history("2").unwrap().is_some());

    // A server without its own choice follows the global setting.
    storage.set_setting("ai_logic", "pro").unwrap();
    assert_eq!(storage.guild_logic("1").unwrap(), "pro");
    storage.set_guild_logic("1", "flash").unwrap();
    assert_eq!(storage.guild_logic("1").unwrap(), "flash");
    assert_eq!(storage.guild_logic("2").unwrap(), "pro");

    for guild in ["1", "2"] {
        storage
            .save_weather_config(guild, "9", "Ngawi", 0.0, 0.0, 6)
            .unwrap();
    }
    assert_eq!(
        storage.disable_weather_by_location("1", "ngawi").unwrap(),
        1
    );
    assert!(storage
        .get_weather_config("1")
        .unwrap()
        .is_none_or(|c| !c.enabled));
    assert!(storage.get_weather_config("2").unwrap().unwrap().enabled);
}
