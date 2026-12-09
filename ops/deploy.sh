#!/bin/sh
set -eu

target=$(git rev-parse HEAD)
marker=$(git rev-parse --git-path sayu-deployed-revision)
if [ ! -s "$marker" ]; then
  printf '%s\n' "$1" > "$marker"
fi
deployed=$(cat "$marker")
git rev-parse --verify "$deployed^{commit}" >/dev/null
services=$(docker compose config --services)
control=http://127.0.0.1:8081

changed() {
  ! git diff --quiet "$deployed" "$target" -- "$@"
}

config_changed() {
  container=$(docker compose ps -q "$1")
  [ -z "$container" ] && return 0
  current=$(docker inspect -f '{{ index .Config.Labels "com.docker.compose.config-hash" }}' "$container")
  expected=$(docker compose config --hash "$1" | awk '{print $2}')
  [ "$current" != "$expected" ]
}

web=no
features=no
bot=no
lavalink=no
cipher=no
edge_tts=no
pot_provider=no
register=no

if changed web || config_changed web; then web=yes; fi
if changed bot-rs/Cargo.toml bot-rs/Cargo.lock bot-rs/Dockerfile \
    bot-rs/src/main.rs bot-rs/src/feature_server.rs bot-rs/src/feature_provider.rs \
    bot-rs/src/media.rs bot-rs/src/lib.rs || config_changed features; then features=yes; fi
if changed bot-rs/Dockerfile bot-rs/entrypoint.sh bot-rs/assets bot-rs/Cargo.toml bot-rs/Cargo.lock \
    bot-rs/src ':(exclude)bot-rs/src/feature_server.rs' ':(exclude)bot-rs/src/feature_provider.rs' \
    || config_changed bot; then bot=yes; fi
if changed bot-rs/src/commands.rs; then register=yes; fi

if printf '%s\n' "$services" | grep -qx lavalink; then
  if changed lavalink/application.yml || config_changed lavalink; then lavalink=yes; fi
  if config_changed yt-cipher; then cipher=yes; fi
fi
if config_changed edge-tts; then edge_tts=yes; fi
if config_changed pot-provider; then pot_provider=yes; fi

set --
if [ "$web" = yes ]; then set -- "$@" web; fi
if [ "$features" = yes ]; then set -- "$@" features; fi
if [ "$bot" = yes ]; then set -- "$@" bot; fi
if [ "$#" -gt 0 ]; then docker compose build "$@"; fi

if [ "$web" = yes ]; then docker compose up -d --no-deps web; fi
if [ "$features" = yes ]; then
  docker compose up -d --wait --wait-timeout 60 --no-deps features
fi

reopen() {
  docker compose exec -T bot curl -fsS --max-time 4 -X DELETE "$control/drain" >/dev/null 2>&1 || true
}

read_lavalink_oauth() {
  docker compose exec -T lavalink sh -c '
    curl -fsS --max-time 10 -H "Authorization: $LAVALINK_SERVER_PASSWORD" \
      http://127.0.0.1:2333/youtube/vr
  '
}

voice_update=no
if [ "$bot" = yes ] || [ "$cipher" = yes ] || [ "$lavalink" = yes ] ||
    [ "$edge_tts" = yes ] || [ "$pot_provider" = yes ]; then
  voice_update=yes
fi
if [ "$voice_update" = yes ] && [ -n "$(docker compose ps -q bot)" ]; then
  if docker compose exec -T bot curl -fsS --max-time 4 "$control/healthz" >/dev/null 2>&1; then
    trap reopen EXIT
    trap 'exit 1' INT TERM
    remaining=120
    while [ "$remaining" -gt 0 ]; do
      status=$(docker compose exec -T bot curl -sS --max-time 8 -o /dev/null -w '%{http_code}' \
        -X POST "$control/drain") || status=unavailable
      case "$status" in
        204) break ;;
        409|unavailable) ;;
        *) printf 'Unexpected voice drain response: %s\n' "$status" >&2; exit 1 ;;
      esac
      remaining=$((remaining - 1))
      sleep 5
    done
    if [ "$remaining" -eq 0 ]; then
      echo "Voice is still busy. Deployment deferred; retry after playback finishes." >&2
      exit 1
    fi
    (
      while sleep 10; do
        docker compose exec -T bot curl -fsS --max-time 4 -X POST "$control/drain" >/dev/null 2>&1 ||
          exit 0
      done
    ) &
    renewal=$!
    trap 'kill "$renewal" 2>/dev/null || true; reopen' EXIT
  elif git cat-file -e "$deployed:bot-rs/src/voice_continuity.rs" 2>/dev/null; then
    echo "Voice deployment control unavailable. Gateway update deferred." >&2
    exit 1
  else
    echo "Installing voice deployment control. The initial gateway update will reconnect."
  fi
fi

if [ "$edge_tts" = yes ]; then docker compose up -d --no-deps edge-tts; fi
if [ "$pot_provider" = yes ]; then docker compose up -d --no-deps pot-provider; fi
if [ "$cipher" = yes ]; then docker compose up -d --no-deps yt-cipher; fi
if [ "$lavalink" = yes ]; then
  if [ ! -e lavalink/.env ] && [ -n "$(docker compose ps -q lavalink)" ] &&
      ! git grep -q LAVALINK_YOUTUBE_VR_REFRESH_TOKEN "$deployed" -- lavalink/application.yml; then
    # The old container may have a live OAuth session that has not been saved.
    oauth_session=$(read_lavalink_oauth)
    printf '%s\n' "$oauth_session" | python3 -c '
import json, os, sys

token = json.load(sys.stdin).get("refreshToken")
if token:
    os.umask(0o077)
    try:
        with open("lavalink/.env", "x") as file:
            file.write("LAVALINK_YOUTUBE_OAUTH_ENABLED=true\n")
            file.write("LAVALINK_YOUTUBE_VR_REFRESH_TOKEN=" + json.dumps(token) + "\n")
    except FileExistsError:
        pass
    else:
        print("Saved the active Lavalink OAuth session.")
    '
    unset oauth_session
  fi
  docker compose up -d --no-deps --force-recreate lavalink
  docker compose exec -T lavalink sh -c '
    curl -fsS --retry 15 --retry-delay 2 --retry-connrefused --max-time 5 \
      -H "Authorization: $LAVALINK_SERVER_PASSWORD" http://127.0.0.1:2333/v4/info >/dev/null
  '
  if grep -qs '^LAVALINK_YOUTUBE_OAUTH_ENABLED=true$' lavalink/.env; then
    read_lavalink_oauth | python3 -c '
import json, sys
if not json.load(sys.stdin).get("refreshToken"):
    sys.exit("Lavalink did not load its saved OAuth session.")
print("Lavalink Android VR OAuth session loaded.")
    '
  fi
fi
if [ "$bot" = yes ]; then docker compose up -d --no-deps bot; fi
if [ "$register" = yes ]; then
  docker compose exec -T bot /app/sayu-bot-rs --register-commands
fi

docker image prune -f
printf '%s\n' "$target" > "$marker.tmp"
mv "$marker.tmp" "$marker"
echo "Deployment complete."
