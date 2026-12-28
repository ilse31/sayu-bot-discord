#!/bin/sh
# Removes a server's own slash commands after global registration, so they
# do not show up twice. Run from the project folder on the server:
#   sh ops/clear-guild-commands.sh [guild_id]
set -eu

guild_id=${1:-331985868338495489}

env_value() {
  grep "^$1=" .env | tail -n 1 | cut -d= -f2- | tr -d "\"'\r"
}

[ -f .env ] || { echo "Tidak ada .env di folder ini. Jalankan dari folder proyek." >&2; exit 1; }
token=$(env_value DISCORD_TOKEN)
client_id=$(env_value CLIENT_ID)
[ -n "$token" ] && [ -n "$client_id" ] ||
  { echo "DISCORD_TOKEN atau CLIENT_ID kosong di .env." >&2; exit 1; }

api="https://discord.com/api/v10/applications/$client_id"

# The token goes through stdin so it never appears in the process list.
discord() {
  printf 'header = "Authorization: Bot %s"\n' "$token" | curl -fsS -K - "$@"
}

# Without global commands, clearing the server would leave it with none.
if ! discord "$api/commands" | grep -q '"name":"play"'; then
  echo "Command global belum ada. Tidak ada yang dihapus." >&2
  echo "Kosongkan GUILD_ID untuk bot, lalu jalankan:" >&2
  echo "  docker compose up -d --force-recreate bot" >&2
  echo "  docker compose exec -T bot /app/sayu-bot-rs --register-commands" >&2
  exit 1
fi

discord -X PUT -H "Content-Type: application/json" -d '[]' \
  "$api/guilds/$guild_id/commands" >/dev/null
echo "Selesai: command khusus server $guild_id sudah dihapus."
