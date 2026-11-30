#!/bin/sh
# yt-dlp.conf selalu ada: --extractor-args menunjuk ke container pot-provider.
# --cookies hanya ditulis kalau file ada — yt-dlp error kalau menunjuk file kosong.
if [ -f /app/data/cookies.txt ]; then
    printf '%s\n' '--cookies /app/data/cookies.txt' > /etc/yt-dlp.conf
else
    : > /etc/yt-dlp.conf
fi
printf '%s\n' '--extractor-args youtubepot-bgutilhttp:base_url=http://pot-provider:4416' >> /etc/yt-dlp.conf
exec /app/sayu-bot-rs
