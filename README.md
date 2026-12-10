# Sayu Discord Bot

[![Discord](https://img.shields.io/badge/Discord.js-5865F2?style=for-the-badge&logo=discord&logoColor=white)](https://discord.js.org/)
[![Node.js](https://img.shields.io/badge/Node.js-339933?style=for-the-badge&logo=nodedotjs&logoColor=white)](https://nodejs.org/)
[![Next.js](https://img.shields.io/badge/Next.js_16-black?style=for-the-badge&logo=next.js&logoColor=white)](https://nextjs.org/)
[![JavaScript](https://img.shields.io/badge/JavaScript-F7DF1E?style=for-the-badge&logo=javascript&logoColor=black)](https://developer.mozilla.org/en-US/docs/Web/JavaScript)
[![License](https://img.shields.io/badge/License-MIT-green?style=for-the-badge)](LICENSE)

**A full-featured Discord bot with AI-powered chat, music playback, voice features, server analytics, and an admin web dashboard.**

---

## Features

### AI Chat System
- **MiMo Model Switch** - Switch between MiMo Flash and MiMo Pro with `/logic`
- **Persistent Chat History** - Conversations stored in SQLite with per-user, per-channel isolation
- **Character Personality** - Custom AI persona with sarcastic, roast-style Indonesian slang responses
- **Interaction Detection** - Handles templates, duels, ships, and custom interaction patterns

### Music & Audio
- **Music (Rust bot)** - Search by song title or pass a YouTube, Spotify, or public SoundCloud track link to `/play`. Use `/queue`, `/skip`, and `/stop` to manage playback. The optional Lavalink service adds YouTube Music search and Apple Music links.
- **Soundboard System** - Upload, manage, and play custom sound clips (`/soundboard`, `/uploadsound`, `/soundboarddelete`)
- **Text-to-Speech** - ElevenLabs and Edge-TTS integration for voice channel TTS
- **Speech-to-Text** - Voice transcription support via STT handler
- **Bell Sounds** - Configurable join/leave bell notifications (`/changebell`, `/testbell`, `/offbell`)
- **Voice Welcome Messages** - Custom TTS greetings when users join voice channels (`/voicewelcome`)
- **Video Download** - Download videos from YouTube, TikTok, and more (`/download`)

### Voice Channel Management
- **Voice Lock** - Restrict voice channel access to specific roles/users (`/voicelock`)
- **Voice Chat Controls** - Bot voice channel management (`/join`, `/leave`, `/voicechat`)
- **Voice Role Management** - Assign and remove roles (`/giverole`, `/takerole`)

### Server Moderation & Logging
- **Audit Log System** - Track bans, kicks, joins, leaves, message edits/deletes with configurable log channel (`/auditlog`)
- **Message Logging** - Automatic logging of deleted and edited messages
- **Admin Commands** - In-chat admin command system with permission checks

### Server Analytics
- **Usage Tracking** - Message count, voice time, and activity metrics per user
- **Weekly Reports** - Automated weekly analytics reports to a configured channel (`/analytics`)
- **Web Analytics Dashboard** - Visual charts and statistics in the admin panel

### Scheduled Notifications
- **Weather Updates** - Daily weather reports with configurable location and schedule (`/weather`)
- **Xbox Deals & Game Pass** - Automatic notifications for Xbox discounts, free games, and Game Pass updates every 6 hours (`/xbox`)
- **Analytics Reports** - Scheduled server activity summaries

### Bot Management
- **Customizable Profile** - Change bot bio, profile picture, and activity (`/changebio`, `/changepfp`)
- **Database Management** - View stats, download backups, restore databases (`/dbbackup`)
- **System Dashboard** - Monitor system resources and API usage (`/dashboard`)
- **Changelog Viewer** - Paginated GitHub commit history in Discord (`/changelog`)
- **Bot Info** - Display bot status and statistics (`/botinfo`, `/ping`)

### Web Dashboard
- **Admin Panel** - Overview dashboard with system health monitoring
- **Analytics Page** - Interactive charts for server activity (Recharts)
- **Soundboard Manager** - Upload, rename, delete, and preview sound clips via web UI
- **Database Manager** - View and edit database records from the browser
- **Settings Page** - Configure global bot settings (maintenance mode, AI logic, volume)
- **Discord OAuth** - Secure authentication via NextAuth with Discord provider

### Utility Commands
- `/say` - Make the bot speak in any channel
- `/send` - Send messages to specific channels
- `/reply` / `/replybot` - Reply to messages as the bot
- `/clearchat` - Bulk message deletion
- `/chatdb` - Chat history database management
- `/anime foto` / `/anime ongoing` - Random anime pictures (nekos.best) and popular airing anime (AniList)
- `/dracin` - Popular Chinese dramas from TMDB (needs `TMDB_API_KEY`)

---

## Tech Stack

| Layer | Technologies |
|-------|-------------|
| **Bot** | Discord.js 14, Kazagumo, Lavalink, Shoukaku |
| **AI** | MiMo (Xiaomi), ElevenLabs TTS, Edge-TTS |
| **Database** | SQLite (better-sqlite3) |
| **Web** | Next.js 16, React 19, Tailwind CSS 4, Recharts |
| **Auth** | NextAuth.js with Discord OAuth |
| **Scheduling** | node-cron |
| **Deployment** | Docker, Docker Compose, GitHub Actions CI/CD |

---

## Setup

### Prerequisites
- **Node.js** v22+ (v18 minimum)
- **Git**
- **Docker** (optional, recommended for deployment)

### 1. Clone the Repository
```bash
git clone https://github.com/ilse31/sayu-bot.git
cd sayu-bot
```

### 2. Configure Environment
Create a `.env` file in the project root (copy from `.env.example`):

```properties
# Mode: 'development' or 'production'
APP_ENV=production

# Discord Bot Credentials
DISCORD_TOKEN=
CLIENT_ID=
GUILD_ID=
DISCORD_CLIENT_SECRET=

# Development Credentials (if APP_ENV=development)
DEV_DISCORD_TOKEN=
DEV_CLIENT_ID=
DEV_GUILD_ID=
DEV_DISCORD_CLIENT_SECRET=

# API Keys
MIMO_API_KEY=
ELEVENLABS_API_KEY=
EMBEDEZ_API_KEY=
TMDB_API_KEY=
GITHUB_TOKEN=

# Web Dashboard
NEXTAUTH_URL=http://localhost:80
NEXTAUTH_SECRET=
ADMIN_ID=
```

### 3. Run Manually

**Bot:**
```bash
cd bot
npm install
npm run deploy    # Register slash commands (required on first run)
npm start
```

**Web Dashboard:**
```bash
cd web
npm install
npm run dev
```

Access the dashboard at `http://localhost:80`

---

## Docker Deployment

The recommended way to deploy all services together:

```bash
# Start all services (bot, web, edge-tts)
docker-compose up --build -d

# View logs
docker-compose logs -f

# Stop all services
docker-compose down
```

The default Docker Compose services are:
- **bot** - Discord bot with shared `/app/data` volume
- **web** - Next.js dashboard on port 80
- **edge-tts** - Microsoft Edge TTS service for voice synthesis
- **pot-provider** - PO token provider for yt-dlp

### Optional Lavalink music source

In `.env`, set `COMPOSE_PROFILES=music`, `LAVALINK_URL=http://lavalink:2333`, and
`LAVALINK_SERVER_PASSWORD` to a random secret. Start the stack with
`docker compose up -d --build`. Lavalink uses the internal Compose network. The
music profile also runs `yt-cipher` for YouTube stream signature resolving.

Spotify track, album, and playlist links and URIs use public embed metadata. Apple Music
uses LavaSrc for metadata. Both look for matching YouTube audio. Songbird sends
audio to Discord and mixes it with TTS, welcome sounds, and the soundboard.
A single request queues up to 25 tracks. If a YouTube Music match fails to
open, Sayu tries a regular YouTube result and then yt-dlp. Public SoundCloud
links use yt-dlp and FFmpeg independently of Lavalink.

Use `/lyrics judul:Negoro Angin artis:Denny Caknan` to look up lyrics in LRCLIB.
The artist is optional. Set `REGISTER_COMMANDS=true` for one bot startup to
register new slash commands.

### Deploying without interrupting playback

The `bot` container owns the Discord Gateway, voice connection, and music queue.
The `features` container handles LRCLIB, Spotify metadata, and MiMo requests on
a private Compose network. A deploy that changes only
`bot-rs/src/feature_provider.rs` or `bot-rs/src/feature_server.rs` updates that
worker without recreating the bot. Command definitions or Discord interaction
handlers still belong to the gateway.

Gateway and audio-service updates wait until active music queues are empty.
During that wait, the bot declines new `/play` requests. If the queue stays
busy, the deploy can be retried once playback is idle. The first rollout installs
this deployment control and requires a gateway restart. On later restarts the
bot rejoins its saved voice channel. Using `/leave` or `/stop` clears that channel.

---

## Project Structure

```
sayu-bot/
├── bot/                    # Discord bot application
│   ├── src/
│   │   ├── commands/       # 40 slash commands
│   │   ├── events/         # Discord event handlers
│   │   ├── utils/          # Shared utilities & services
│   │   └── config.js       # Environment configuration
│   ├── index.js            # Entry point
│   └── deploy-commands.js  # Command registration script
├── web/                    # Next.js web dashboard
│   ├── app/
│   │   ├── admin/          # Admin panel pages
│   │   └── api/            # API routes
│   ├── components/         # React components
│   └── lib/                # Database & auth utilities
├── data/                   # Persistent data (Docker volume)
│   ├── sounds/             # Soundboard audio files
│   └── *.db                # SQLite databases
├── docker-compose.yml      # Multi-container orchestration
└── .github/workflows/      # CI/CD pipeline
```

---

## Available Slash Commands (40)

| Command | Description |
|---------|-------------|
| `/analytics` | Server analytics setup, stats, and weekly reports |
| `/auditlog` | Configure audit log channel |
| `/botinfo` | Display bot information |
| `/changebell` | Change voice channel bell sound |
| `/changebio` | Change bot bio/activity |
| `/changelog` | View GitHub commit history (paginated) |
| `/changepfp` | Change bot profile picture |
| `/changevoice` | Change TTS voice settings |
| `/chatdb` | Manage chat history database |
| `/clearchat` | Bulk delete messages |
| `/cmd` | Execute custom commands |
| `/dashboard` | System info and API usage monitor |
| `/dbbackup` | Database stats, backup, and restore |
| `/download` | Download videos from supported platforms |
| `/giverole` | Assign role to a member |
| `/join` | Join a voice channel |
| `/leave` | Leave voice channel |
| `/logic` | Switch AI model (MiMo Flash/Pro) |
| `/logiccheck` | Check current AI model |
| `/offbell` | Disable voice bell sound |
| `/ping` | Check bot latency |
| `/play` | Play music from URL or search |
| `/lyrics` | Search for lyrics by song title and optional artist |
| `/queue` | Show the current song, browse upcoming tracks, or clear the queue |
| `/remove nomor:2` | Remove queued song 2 (song requester or member with the DJ role) |
| `/reply` | Send a reply message |
| `/replybot` | Reply to a message as the bot |
| `/say` | Make the bot speak |
| `/send` | Send message to a channel |
| `/siapo` | Fun command |
| `/soundboard` | Play soundboard clips |
| `/soundboarddelete` | Delete soundboard clips |
| `/stop` | Stop music playback |
| `/takerole` | Remove role from a member |
| `/testbell` | Test bell sound |
| `/uploadsound` | Upload sound to soundboard |
| `/voicechat` | Voice chat controls |
| `/voicelock` | Lock voice channel to specific roles |
| `/voicewelcome` | Toggle voice welcome messages |
| `/weather` | Weather lookup and daily scheduled reports |
| `/weather-admin` | Manage weather configurations |
| `/xbox` | Xbox deals, free games, and Game Pass notifications |

---

## License

This project is licensed under the [MIT License](LICENSE).

---

<div align="center">
  <b>Antigravity 2026</b>
</div>
