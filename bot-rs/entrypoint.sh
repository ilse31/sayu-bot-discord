#!/bin/sh
# Tulis yt-dlp.conf hanya kalau cookies ada — yt-dlp error total kalau
# --cookies menunjuk file yang tidak ada.
if [ -f /app/data/cookies.txt ]; then
    printf '%s\n' '--cookies /app/data/cookies.txt' > /etc/yt-dlp.conf
else
    rm -f /etc/yt-dlp.conf
fi
exec /app/sayu-bot-rs
