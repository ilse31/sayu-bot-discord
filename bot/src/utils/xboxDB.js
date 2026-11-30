// Xbox Config Database - Store server notification preferences
const Database = require('better-sqlite3');
const path = require('path');
const fs = require('fs');

let db = null;

/**
 * Initialize Xbox database
 */
function initXboxDB() {
    if (db) return db;

    const dataDir = process.env.DATABASE_PATH || path.join(__dirname, '../../../data');
    const dbPath = path.join(dataDir, 'xbox.db');

    // Ensure data directory exists
    if (!fs.existsSync(dataDir)) {
        console.log(`[XboxDB] Creating data directory at: ${dataDir}`);
        fs.mkdirSync(dataDir, { recursive: true });
    }

    console.log(`[XboxDB] initXboxDB - DataDir: ${dataDir}`);
    console.log(`[XboxDB] initXboxDB - DBPath: ${dbPath}`);

    db = new Database(dbPath);

    db.exec(`
        CREATE TABLE IF NOT EXISTS xbox_config (
            guild_id TEXT PRIMARY KEY,
            channel_id TEXT NOT NULL,
            role_id TEXT,
            enable_deals INTEGER DEFAULT 0,
            enable_free INTEGER DEFAULT 0,
            enable_gamepass INTEGER DEFAULT 0,
            last_posted_deals TEXT,
            last_posted_free TEXT,
            last_posted_gamepass TEXT,
            enabled INTEGER DEFAULT 1
        )
    `);

    console.log('[XboxDB] Database initialized');
    return db;
}

/**
 * Save Xbox config for a server
 */
function saveXboxConfig(guildId, channelId, roleId, enableDeals, enableFree, enableGamepass) {
    initXboxDB();
    const stmt = db.prepare(`
        INSERT OR REPLACE INTO xbox_config 
        (guild_id, channel_id, role_id, enable_deals, enable_free, enable_gamepass, enabled)
        VALUES (?, ?, ?, ?, ?, ?, 1)
    `);
    stmt.run(guildId, channelId, roleId || null, enableDeals ? 1 : 0, enableFree ? 1 : 0, enableGamepass ? 1 : 0);
}

/**
 * Get Xbox config for a server
 */
function getXboxConfig(guildId) {
    initXboxDB();
    const stmt = db.prepare('SELECT * FROM xbox_config WHERE guild_id = ? AND enabled = 1');
    return stmt.get(guildId);
}

/**
 * Get all enabled Xbox configs
 */
function getAllXboxConfigs() {
    initXboxDB();
    const stmt = db.prepare('SELECT * FROM xbox_config WHERE enabled = 1');
    const rows = stmt.all();
    console.log(`[XboxDB] getAllXboxConfigs - Found ${rows.length} active configs`);
    return rows;
}

/**
 * Get ALL Xbox configs (active + disabled) for admin
 */
function getAllXboxConfigsRaw() {
    initXboxDB();
    const stmt = db.prepare('SELECT * FROM xbox_config');
    return stmt.all();
}

/**
 * Disable Xbox notifications for a server
 */
function disableXbox(guildId) {
    initXboxDB();
    const stmt = db.prepare('UPDATE xbox_config SET enabled = 0 WHERE guild_id = ?');
    return stmt.run(guildId);
}

/**
 * Update last posted signature for change detection
 */
function updateLastPosted(guildId, type, signature) {
    initXboxDB();
    const column = `last_posted_${type}`;
    const validColumns = ['last_posted_deals', 'last_posted_free', 'last_posted_gamepass'];
    if (!validColumns.includes(column)) return;

    const stmt = db.prepare(`UPDATE xbox_config SET ${column} = ? WHERE guild_id = ?`);
    stmt.run(signature, guildId);
}

module.exports = {
    initXboxDB,
    saveXboxConfig,
    getXboxConfig,
    getAllXboxConfigs,
    getAllXboxConfigsRaw,
    disableXbox,
    updateLastPosted
};
