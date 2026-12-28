use serenity::builder::{CreateCommand, CreateCommandOption};
use serenity::http::Http;
use serenity::model::application::{Command, CommandOptionType, CommandType};
use serenity::model::channel::ChannelType;
use serenity::model::id::GuildId;
use serenity::model::Permissions;

fn opt(
    kind: CommandOptionType,
    name: &str,
    description: &str,
    required: bool,
) -> CreateCommandOption {
    CreateCommandOption::new(kind, name, description).required(required)
}

fn sub(name: &str, description: &str, options: Vec<CreateCommandOption>) -> CreateCommandOption {
    let mut sub = CreateCommandOption::new(CommandOptionType::SubCommand, name, description);
    for option in options {
        sub = sub.add_sub_option(option);
    }
    sub
}

fn cmd(name: &str, description: &str) -> CreateCommand {
    CreateCommand::new(name).description(description)
}

pub async fn register_commands(
    http: &Http,
    guild_id: Option<u64>,
) -> serenity::Result<Vec<Command>> {
    let commands = implemented_commands();
    match guild_id {
        Some(guild_id) => {
            http.create_guild_commands(GuildId::new(guild_id), &commands)
                .await
        }
        None => http.create_global_commands(&commands).await,
    }
}

pub fn implemented_commands() -> Vec<CreateCommand> {
    let string = CommandOptionType::String;
    let channel = CommandOptionType::Channel;
    let integer = CommandOptionType::Integer;
    let boolean = CommandOptionType::Boolean;
    let user = CommandOptionType::User;
    let role = CommandOptionType::Role;
    let attachment = CommandOptionType::Attachment;

    vec![
        cmd("ping", "🏓 Cek latency bot"),
        cmd("botinfo", "📊 Info bot"),
        cmd("dashboard", "📊 Info bot dan dashboard").add_option(
            opt(string, "provider", "Sumber data", false)
                .add_string_choice("🖥️ System", "system")
                .add_string_choice("🎙️ ElevenLabs", "elevenlabs")
                .add_string_choice("🎬 EmbedEZ", "embedez"),
        ),
        cmd("cmd", "📋 Lihat semua command yang tersedia"),
        cmd("clearchat", "🗑️ Hapus semua memori chat AI")
            .default_member_permissions(Permissions::MANAGE_GUILD),
        cmd("logic", "🧠 Ganti otak AI bot (Flash/Pro)")
            .default_member_permissions(Permissions::MANAGE_GUILD)
            .add_option(
                opt(string, "model", "Pilih model AI", true)
                    .add_string_choice("⚡ Flash (Cepat & ringan)", "flash")
                    .add_string_choice("🧠 Pro (Reasoning & kreatif)", "pro"),
            ),
        cmd("logiccheck", "🧠 Cek logic AI yang lagi dipake")
            .default_member_permissions(Permissions::MANAGE_GUILD),
        cmd("auditlog", "📋 Atur audit log")
            .default_member_permissions(Permissions::MANAGE_GUILD)
            .add_option(sub(
                "enable",
                "Enable audit log",
                vec![opt(channel, "channel", "Channel tujuan", true)],
            ))
            .add_option(sub("disable", "Disable audit log", vec![]))
            .add_option(sub("status", "Lihat status audit log", vec![])),
        cmd("weather", "🌤️ Cuaca")
            .add_option(sub(
                "now",
                "Cek cuaca sekarang",
                vec![opt(string, "wilayah", "Nama kota/wilayah", true)],
            ))
            .add_option(sub(
                "set",
                "Atur update cuaca harian",
                vec![
                    opt(channel, "channel", "Channel tujuan", true),
                    opt(string, "wilayah", "Nama kota/wilayah", true),
                    opt(integer, "jam", "Jam kirim (0-23)", false),
                ],
            ))
            .add_option(sub("stop", "Stop update cuaca", vec![])),
        cmd("weather-admin", "Admin commands for Weather System")
            .default_member_permissions(Permissions::ADMINISTRATOR)
            .add_option(sub("list", "List semua konfigurasi cuaca", vec![]))
            .add_option(sub(
                "remove",
                "Remove config by location",
                vec![opt(string, "location", "Nama lokasi", true)],
            )),
        cmd("xbox", "🎮 Xbox notifications")
            .add_option(sub(
                "set",
                "Atur notifikasi Xbox",
                vec![
                    opt(channel, "channel", "Channel tujuan", true),
                    opt(role, "role", "Role yang di-ping", false),
                    opt(boolean, "deals", "Enable deals", false),
                    opt(boolean, "free", "Enable free games", false),
                    opt(boolean, "gamepass", "Enable Game Pass", false),
                ],
            ))
            .add_option(sub("stop", "Stop notifikasi Xbox", vec![]))
            .add_option(sub("status", "Status notifikasi Xbox", vec![]))
            .add_option(sub(
                "now",
                "Cek Xbox sekarang",
                vec![opt(string, "type", "Tipe data", false)
                    .add_string_choice("Deals", "deals")
                    .add_string_choice("Free Play Days", "free")
                    .add_string_choice("Game Pass", "gamepass")],
            )),
        cmd("anime", "🌸 Anime")
            .add_option(sub(
                "foto",
                "Foto anime random",
                vec![opt(string, "kategori", "Kategori foto", false)
                    .add_string_choice("Waifu", "waifu")
                    .add_string_choice("Neko", "neko")
                    .add_string_choice("Kitsune", "kitsune")
                    .add_string_choice("Husbando", "husbando")],
            ))
            .add_option(sub("ongoing", "Rekomendasi anime ongoing populer", vec![])),
        cmd("dracin", "🎬 Rekomendasi drama China populer"),
        cmd("analytics", "📊 Analytics")
            .add_option(sub(
                "setup",
                "Setup weekly report",
                vec![
                    opt(channel, "channel", "Channel tujuan", true),
                    opt(integer, "hari", "Hari (0-6)", false),
                    opt(integer, "jam", "Jam (0-23)", false),
                ],
            ))
            .add_option(sub("stats", "Stats minggu ini", vec![]))
            .add_option(sub("leaderboard", "Leaderboard minggu ini", vec![]))
            .add_option(sub("report", "Kirim weekly report sekarang", vec![]))
            .add_option(sub("stop", "Stop weekly report", vec![]))
            .add_option(
                CreateCommandOption::new(
                    CommandOptionType::SubCommandGroup,
                    "test",
                    "Testing commands (Admin only)",
                )
                .add_sub_option(sub(
                    "seed",
                    "Buat dummy data untuk testing",
                    vec![
                        opt(integer, "users", "Jumlah user (default 10)", false)
                            .min_int_value(1)
                            .max_int_value(50),
                        opt(integer, "days", "Jumlah hari (default 7)", false)
                            .min_int_value(1)
                            .max_int_value(30),
                    ],
                ))
                .add_sub_option(sub("clear", "Hapus semua data analytics server", vec![]))
                .add_sub_option(sub(
                    "preview",
                    "Lihat weekly report tanpa mengirim",
                    vec![],
                )),
            ),
        cmd("birthday", "🎂 Reminder ulang tahun")
            .add_option(sub(
                "set",
                "Simpan tanggal ulang tahun",
                vec![
                    opt(
                        string,
                        "tanggal",
                        "DD-MM atau DD-MM-YYYY, contoh 17-08-1995",
                        true,
                    ),
                    opt(
                        user,
                        "user",
                        "Atur ulang tahun member lain (Manage Server)",
                        false,
                    ),
                ],
            ))
            .add_option(sub(
                "remove",
                "Hapus ulang tahun",
                vec![opt(
                    user,
                    "user",
                    "Hapus ulang tahun member lain (Manage Server)",
                    false,
                )],
            ))
            .add_option(sub("list", "Daftar ulang tahun terdekat", vec![]))
            .add_option(sub(
                "channel",
                "Atur channel ucapan (Manage Server)",
                vec![
                    opt(channel, "channel", "Channel tujuan", true),
                    opt(integer, "jam", "Jam kirim 0-23 (default 7)", false)
                        .min_int_value(0)
                        .max_int_value(23),
                    opt(
                        role,
                        "role",
                        "Role yang diberikan selama hari ulang tahun",
                        false,
                    ),
                ],
            )),
        cmd("poll", "🗳️ Buat polling/voting")
            .add_option(opt(string, "pertanyaan", "Pertanyaan poll", true))
            .add_option(opt(
                string,
                "pilihan",
                "2-5 pilihan, pisahkan dengan | atau koma",
                true,
            ))
            .add_option(
                opt(
                    integer,
                    "durasi",
                    "Durasi dalam jam (1-168, default 24)",
                    false,
                )
                .min_int_value(1)
                .max_int_value(168),
            ),
        cmd("dl", "📥 Download video dari berbagai platform")
            .add_option(opt(string, "url", "Link video yang mau di-download", true))
            .add_option(opt(boolean, "audio", "Download audio saja? (MP3)", false)),
        cmd("send", "Kirim pesan sebagai bot")
            .default_member_permissions(Permissions::MANAGE_MESSAGES)
            .add_option(opt(channel, "channel", "Channel tujuan", true))
            .add_option(opt(string, "pesan", "Pesan", false))
            .add_option(opt(attachment, "gambar", "Gambar", false)),
        cmd("replybot", "Reply ke pesan tertentu menggunakan bot")
            .default_member_permissions(Permissions::MANAGE_MESSAGES)
            .add_option(opt(string, "message_link", "Link pesan", true))
            .add_option(opt(string, "pesan", "Pesan reply", false))
            .add_option(opt(attachment, "gambar", "Gambar", false)),
        cmd("giverole", "Beri role ke member")
            .default_member_permissions(Permissions::MANAGE_ROLES)
            .add_option(opt(user, "target", "Target user", true))
            .add_option(opt(role, "role", "Role", true)),
        cmd("takerole", "Hapus role dari member")
            .default_member_permissions(Permissions::MANAGE_ROLES)
            .add_option(opt(user, "target", "Target user", true))
            .add_option(opt(role, "role", "Role", true)),
        cmd("changebio", "Ganti bio/about me bot (Owner only)")
            .default_member_permissions(Permissions::ADMINISTRATOR)
            .add_option(opt(string, "bio", "Bio baru", false)),
        cmd("changepfp", "Ganti foto profil bot (Owner only)")
            .default_member_permissions(Permissions::ADMINISTRATOR)
            .add_option(opt(attachment, "gambar", "Gambar profil", true)),
        cmd("changelog", "Lihat history commit dari GitHub repository"),
        cmd("chatdb", "📊 Lihat statistik database chat history")
            .default_member_permissions(Permissions::MANAGE_GUILD),
        cmd("dbbackup", "🔐 Database management (Owner only)")
            .add_option(sub("stats", "Lihat statistik database", vec![]))
            .add_option(sub(
                "download",
                "Download backup semua database sebagai ZIP",
                vec![],
            ))
            .add_option(sub(
                "list",
                "Lihat daftar file backup yang tersedia",
                vec![],
            )),
        cmd(
            "play",
            "🎶 Putar lagu dari YouTube, Spotify, Apple Music, atau SoundCloud",
        )
        .add_option(opt(
            string,
            "query",
            "Judul lagu atau link YouTube, Spotify, Apple Music, atau SoundCloud",
            true,
        )),
        cmd("lyrics", "🔎 Cari lirik lagu berdasarkan judul dan artis")
            .add_option(opt(string, "judul", "Judul lagu", true).max_length(150))
            .add_option(opt(string, "artis", "Nama penyanyi atau band", false).max_length(150)),
        cmd("skip", "⏭️ Skip lagu yang sedang diputar"),
        cmd("pause", "⏸️ Jeda lagu yang sedang diputar"),
        cmd("resume", "▶️ Lanjutkan lagu yang dijeda"),
        cmd("nowplaying", "🎶 Lihat lagu yang sedang diputar"),
        cmd("shuffle", "🔀 Acak antrean lagu"),
        cmd("loop", "🔁 Ulangi lagu atau antrean").add_option(
            opt(string, "mode", "Yang diulang", true)
                .add_string_choice("Mati", "off")
                .add_string_choice("Lagu ini", "track")
                .add_string_choice("Seluruh antrean", "queue"),
        ),
        cmd("status", "💬 Atur status voice channel").add_option(
            opt(
                string,
                "teks",
                "Kosongkan untuk mengikuti judul lagu",
                false,
            )
            .max_length(500),
        ),
        cmd("queue", "📜 Lihat daftar antrean lagu"),
        cmd("remove", "🗑️ Hapus lagu dari antrean")
            .add_option(opt(integer, "nomor", "Nomor lagu di /queue", true).min_int_value(1)),
        cmd("stop", "⏹️ Stop the music and clear the queue"),
        cmd("join", "Bot akan join ke voice channel").add_option(
            opt(channel, "channel", "Voice channel", false)
                .channel_types(vec![ChannelType::Voice, ChannelType::Stage]),
        ),
        cmd("leave", "Bot akan keluar dari voice channel"),
        cmd("say", "Bot akan mengucapkan pesan yang kamu ketik").add_option(opt(
            string,
            "pesan",
            "Pesan yang diucapkan",
            true,
        )),
        cmd("voicechat", "Voice chat AI (belum tersedia)").add_option(
            opt(string, "status", "Enable atau disable voice chat", true)
                .add_string_choice("🟢 Enable (Aktif)", "enable")
                .add_string_choice("🔴 Disable (Mati)", "disable"),
        ),
        cmd("changevoice", "Ganti suara TTS bot"),
        cmd("voicewelcome", "Toggle pesan selamat datang khusus bot").add_option(
            opt(string, "status", "Enable atau disable", true)
                .add_string_choice("Enable (Aktif)", "enable")
                .add_string_choice("Disable (Mati)", "disable"),
        ),
        cmd(
            "changebell",
            "Ubah file bell peringatan untuk voice welcome",
        )
        .add_option(opt(string, "filename", "Nama file MP3", true)),
        cmd("offbell", "Nonaktifkan atau aktifkan bel peringatan").add_option(
            opt(string, "status", "Aktifkan atau matikan bel", true)
                .add_string_choice("Matikan Bell", "off")
                .add_string_choice("Aktifkan Bell", "on"),
        ),
        cmd("testbell", "Test pemutaran bel peringatan di voice channel").add_option(opt(
            string,
            "filename",
            "Nama file MP3",
            false,
        )),
        cmd("voicelock", "🔒 Lock/Unlock voice channel")
            .default_member_permissions(Permissions::MANAGE_CHANNELS)
            .add_option(
                opt(channel, "channel", "Voice channel", true)
                    .channel_types(vec![ChannelType::Voice]),
            )
            .add_option(
                opt(string, "action", "Lock atau Unlock", true)
                    .add_string_choice("🔒 Lock", "lock")
                    .add_string_choice("🔓 Unlock", "unlock")
                    .add_string_choice("➕ Add to Whitelist", "add")
                    .add_string_choice("➖ Remove from Whitelist", "remove")
                    .add_string_choice("📋 Status", "status"),
            )
            .add_option(opt(string, "allowed", "User/Role yang boleh join", false)),
        cmd("soundboard", "🎧 Pilih dan mainkan custom sounds")
            .add_option(sub("play", "Mainkan sound dari soundboard", vec![]))
            .add_option(sub("list", "Lihat daftar semua sounds", vec![])),
        cmd("uploadsound", "📤 Upload custom sound file ke soundboard")
            .default_member_permissions(Permissions::MANAGE_GUILD)
            .add_option(opt(attachment, "file", "File MP3/WAV/OGG (max 20MB)", true))
            .add_option(opt(string, "name", "Nama display sound", true))
            .add_option(opt(string, "description", "Deskripsi singkat", false)),
        cmd("soundboarddelete", "🗑️ Hapus sound dari soundboard")
            .default_member_permissions(Permissions::MANAGE_GUILD)
            .add_option(opt(
                string,
                "soundname",
                "ID sound yang ingin dihapus",
                true,
            )),
        CreateCommand::new("siapo?").kind(CommandType::Message),
        CreateCommand::new("Reply as Bot")
            .kind(CommandType::Message)
            .default_member_permissions(Permissions::MANAGE_MESSAGES),
    ]
}
