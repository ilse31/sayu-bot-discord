// Xbox Scheduler - Periodic checks for deals, free games, and Game Pass updates
const cron = require('node-cron');
const { getAllXboxConfigs, updateLastPosted } = require('./xboxDB');
const {
    fetchDeals,
    fetchFreeGames,
    fetchGamePass,
    formatDealsEmbed,
    formatFreeEmbed,
    formatGamePassEmbed,
    getDataSignature
} = require('./xboxService');

/**
 * Send Xbox update to a configured channel
 */
async function sendXboxUpdate(client, config) {
    try {
        const channel = await client.channels.fetch(config.channel_id);
        if (!channel) {
            console.error(`[Xbox] Channel ${config.channel_id} not found for guild ${config.guild_id}`);
            return;
        }

        const mention = config.role_id ? `<@&${config.role_id}>` : '';

        // Fetch Deals
        if (config.enable_deals) {
            const dealsResult = await fetchDeals();
            if (dealsResult.games.length > 0) {
                const signature = getDataSignature(dealsResult.games);
                if (signature !== config.last_posted_deals) {
                    const embed = formatDealsEmbed(dealsResult.games);
                    await channel.send({ content: mention || undefined, embeds: [embed] });
                    updateLastPosted(config.guild_id, 'deals', signature);
                    console.log(`[Xbox] Sent deals update to guild ${config.guild_id}`);
                } else {
                    console.log(`[Xbox] No new deals for guild ${config.guild_id}`);
                }
            }
        }

        // Fetch Free Games
        if (config.enable_free) {
            const freeResult = await fetchFreeGames();
            if (freeResult.games.length > 0) {
                const signature = getDataSignature(freeResult.games);
                if (signature !== config.last_posted_free) {
                    const embed = formatFreeEmbed(freeResult.games);
                    await channel.send({ content: mention || undefined, embeds: [embed] });
                    updateLastPosted(config.guild_id, 'free', signature);
                    console.log(`[Xbox] Sent free games update to guild ${config.guild_id}`);
                } else {
                    console.log(`[Xbox] No new free games for guild ${config.guild_id}`);
                }
            }
        }

        // Fetch Game Pass
        if (config.enable_gamepass) {
            const gpResult = await fetchGamePass();
            const allGpItems = [...(gpResult.newGames || []), ...(gpResult.leavingGames || [])];
            if (allGpItems.length > 0) {
                const signature = getDataSignature(allGpItems);
                if (signature !== config.last_posted_gamepass) {
                    const embed = formatGamePassEmbed(gpResult.newGames, gpResult.leavingGames);
                    await channel.send({ content: mention || undefined, embeds: [embed] });
                    updateLastPosted(config.guild_id, 'gamepass', signature);
                    console.log(`[Xbox] Sent Game Pass update to guild ${config.guild_id}`);
                } else {
                    console.log(`[Xbox] No new Game Pass changes for guild ${config.guild_id}`);
                }
            }
        }

    } catch (error) {
        console.error(`[Xbox] Send error for guild ${config.guild_id}:`, error.message);
    }
}

/**
 * Start the Xbox scheduler - runs every 6 hours
 */
function startXboxScheduler(client) {
    // Check every 6 hours: 00:00, 06:00, 12:00, 18:00
    cron.schedule('0 */6 * * *', async () => {
        console.log(`[Xbox] Running scheduled check at ${new Date().toISOString()}`);
        const configs = getAllXboxConfigs();

        for (const config of configs) {
            await sendXboxUpdate(client, config);
            // Small delay between guilds to avoid rate limits
            await new Promise(resolve => setTimeout(resolve, 2000));
        }

        console.log(`[Xbox] Scheduled check complete. Processed ${configs.length} guilds.`);
    });

    console.log('[Xbox] Scheduler started - checking every 6 hours');
    console.log(`[Xbox] Current System Time: ${new Date().toString()}`);
}

module.exports = {
    startXboxScheduler,
    sendXboxUpdate
};
