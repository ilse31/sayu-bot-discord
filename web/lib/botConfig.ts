/**
 * Guild the bot is configured for, from the environment.
 */
export function getBotGuildId(): string | null {
    const env = process.env.APP_ENV || 'production';
    const guildId = env === 'development' ? process.env.DEV_GUILD_ID : process.env.GUILD_ID;

    return guildId || null;
}
