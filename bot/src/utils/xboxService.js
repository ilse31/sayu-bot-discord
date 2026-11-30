// Xbox Service - Fetch deals, free games, and Game Pass data from Microsoft APIs
const { EmbedBuilder } = require('discord.js');

const RECO_BASE = 'https://reco-public.rec.mp.microsoft.com/channels/Reco/V8.0/Lists/api/list';
const CATALOG_BASE = 'https://displaycatalog.mp.microsoft.com/v7.0/products';
const GAMEPASS_BASE = 'https://catalog.gamepass.com/products/api/v1.1/games';

const DEFAULT_PARAMS = {
    market: 'id',
    language: 'id-id',
    itemType: 'Game',
    deviceFamily: 'Windows.Xbox',
    count: '20',
    skipItems: '0'
};

/**
 * Fetch Xbox Deals (discounted games)
 */
async function fetchDeals() {
    try {
        const params = new URLSearchParams(DEFAULT_PARAMS);
        const url = `${RECO_BASE}/Computed/Deal?${params}`;
        const response = await fetch(url, { signal: AbortSignal.timeout(15000) });

        if (!response.ok) {
            console.error(`[Xbox] Deals API error: ${response.status}`);
            return { games: [], error: `API returned ${response.status}` };
        }

        const data = await response.json();
        const items = data?.Items || data?.items || [];

        const games = items.slice(0, 10).map(item => {
            const price = item.PurchaseOptions?.[0] || {};
            const originalPrice = parseFloat(price.ListPrice?.replace(/[^0-9.]/g, '') || 0);
            const salePrice = parseFloat(price.Price?.replace(/[^0-9.]/g, '') || 0);
            const discount = originalPrice > 0 ? Math.round(((originalPrice - salePrice) / originalPrice) * 100) : 0;

            return {
                id: item.ID || item.id || '',
                title: item.Title || item.title || 'Unknown',
                image: item.ImageBoxArt || item.image || '',
                originalPrice: price.ListPrice || 'N/A',
                salePrice: price.Price || 'N/A',
                discount: discount,
                url: `https://www.xbox.com/games/store/${item.ID || item.id || ''}`
            };
        });

        return { games, error: null };
    } catch (error) {
        console.error('[Xbox] fetchDeals error:', error.message);
        return { games: [], error: error.message };
    }
}

/**
 * Fetch Free Play Days / Free Games
 */
async function fetchFreeGames() {
    try {
        const params = new URLSearchParams(DEFAULT_PARAMS);
        const url = `${RECO_BASE}/collection/FreePlayDays?${params}`;
        const response = await fetch(url, { signal: AbortSignal.timeout(15000) });

        if (!response.ok) {
            console.error(`[Xbox] Free Games API error: ${response.status}`);
            return { games: [], error: `API returned ${response.status}` };
        }

        const data = await response.json();
        const items = data?.Items || data?.items || [];

        const games = items.slice(0, 10).map(item => ({
            id: item.ID || item.id || '',
            title: item.Title || item.title || 'Unknown',
            image: item.ImageBoxArt || item.image || '',
            description: item.Description || item.description || '',
            url: `https://www.xbox.com/games/store/${item.ID || item.id || ''}`
        }));

        return { games, error: null };
    } catch (error) {
        console.error('[Xbox] fetchFreeGames error:', error.message);
        return { games: [], error: error.message };
    }
}

/**
 * Fetch Game Pass catalog (new & leaving games)
 */
async function fetchGamePass() {
    try {
        const params = new URLSearchParams({ market: 'id', language: 'id-id' });
        const url = `${GAMEPASS_BASE}?${params}`;
        const response = await fetch(url, { signal: AbortSignal.timeout(15000) });

        if (!response.ok) {
            console.error(`[Xbox] Game Pass API error: ${response.status}`);
            return { newGames: [], leavingGames: [], error: `API returned ${response.status}` };
        }

        const data = await response.json();
        const allGames = data?.products || data?.games || [];

        const now = new Date();
        const thirtyDaysAgo = new Date(now.getTime() - 30 * 24 * 60 * 60 * 1000);

        const newGames = allGames
            .filter(g => {
                const added = new Date(g.dateAdded || g.date_added);
                return added >= thirtyDaysAgo;
            })
            .slice(0, 10)
            .map(g => ({
                id: g.id || g.productId || '',
                title: g.title || g.name || 'Unknown',
                image: g.imageTile || g.image || '',
                platforms: g.platforms || {},
                dateAdded: g.dateAdded || g.date_added || ''
            }));

        const leavingGames = allGames
            .filter(g => g.leavingDate || g.leaving_date)
            .slice(0, 5)
            .map(g => ({
                id: g.id || g.productId || '',
                title: g.title || g.name || 'Unknown',
                image: g.imageTile || g.image || '',
                leavingDate: g.leavingDate || g.leaving_date || ''
            }));

        return { newGames, leavingGames, error: null };
    } catch (error) {
        console.error('[Xbox] fetchGamePass error:', error.message);
        return { newGames: [], leavingGames: [], error: error.message };
    }
}

/**
 * Format deals into a Discord embed
 */
function formatDealsEmbed(games) {
    if (!games || games.length === 0) {
        return new EmbedBuilder()
            .setColor('#107C10')
            .setTitle('🎮 Xbox Deals')
            .setDescription('Tidak ada deals yang tersedia saat ini.')
            .setTimestamp();
    }

    const description = games.map((g, i) => {
        const discount = g.discount > 0 ? ` **-${g.discount}%**` : '';
        return `${i + 1}. **[${g.title}](${g.url})**${discount}\n   ~~${g.originalPrice}~~ → **${g.salePrice}**`;
    }).join('\n');

    return new EmbedBuilder()
        .setColor('#107C10')
        .setTitle('🎮 Xbox Deals - Diskon Game!')
        .setDescription(description)
        .setTimestamp()
        .setFooter({ text: 'Data dari Xbox Store' });
}

/**
 * Format free games into a Discord embed
 */
function formatFreeEmbed(games) {
    if (!games || games.length === 0) {
        return new EmbedBuilder()
            .setColor('#0078D4')
            .setTitle('🆓 Xbox Free Games')
            .setDescription('Tidak ada free games saat ini.')
            .setTimestamp();
    }

    const description = games.map((g, i) => {
        const desc = g.description ? `\n   _${g.description.substring(0, 80)}${g.description.length > 80 ? '...' : ''}_` : '';
        return `${i + 1}. **[${g.title}](${g.url})**${desc}`;
    }).join('\n');

    return new EmbedBuilder()
        .setColor('#0078D4')
        .setTitle('🆓 Xbox Free Play Days - Gratis!')
        .setDescription(description)
        .setTimestamp()
        .setFooter({ text: 'Data dari Xbox Store' });
}

/**
 * Format Game Pass updates into a Discord embed
 */
function formatGamePassEmbed(newGames, leavingGames) {
    const hasNew = newGames && newGames.length > 0;
    const hasLeaving = leavingGames && leavingGames.length > 0;

    if (!hasNew && !hasLeaving) {
        return new EmbedBuilder()
            .setColor('#9B1D20')
            .setTitle('🎯 Xbox Game Pass')
            .setDescription('Tidak ada update Game Pass saat ini.')
            .setTimestamp();
    }

    const embed = new EmbedBuilder()
        .setColor('#9B1D20')
        .setTitle('🎯 Xbox Game Pass Update!')
        .setTimestamp()
        .setFooter({ text: 'Data dari Xbox Game Pass' });

    if (hasNew) {
        const newList = newGames.map((g, i) => {
            const platforms = [];
            if (g.platforms?.one) platforms.push('Xbox One');
            if (g.platforms?.series) platforms.push('Series X|S');
            if (g.platforms?.cloud) platforms.push('Cloud');
            const platStr = platforms.length > 0 ? ` (${platforms.join(', ')})` : '';
            return `${i + 1}. **${g.title}**${platStr}`;
        }).join('\n');
        embed.addFields({ name: '🆕 Baru Masuk', value: newList, inline: false });
    }

    if (hasLeaving) {
        const leavingList = leavingGames.map((g, i) => {
            const leaveDate = g.leavingDate ? ` (keluar: ${g.leavingDate})` : '';
            return `${i + 1}. **${g.title}**${leaveDate}`;
        }).join('\n');
        embed.addFields({ name: '⚠️ Segera Keluar', value: leavingList, inline: false });
    }

    return embed;
}

/**
 * Get a signature/hash of current data to detect changes
 */
function getDataSignature(items) {
    if (!items || items.length === 0) return '';
    return items.map(i => i.id || i.title).sort().join(',');
}

module.exports = {
    fetchDeals,
    fetchFreeGames,
    fetchGamePass,
    formatDealsEmbed,
    formatFreeEmbed,
    formatGamePassEmbed,
    getDataSignature
};
