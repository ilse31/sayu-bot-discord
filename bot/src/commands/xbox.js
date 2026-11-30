const { SlashCommandBuilder, ChannelType, PermissionFlagsBits, EmbedBuilder } = require('discord.js');
const { saveXboxConfig, getXboxConfig, disableXbox, getAllXboxConfigsRaw } = require('../utils/xboxDB');
const { sendXboxUpdate } = require('../utils/xboxScheduler');
const {
    fetchDeals,
    fetchFreeGames,
    fetchGamePass,
    formatDealsEmbed,
    formatFreeEmbed,
    formatGamePassEmbed
} = require('../utils/xboxService');

module.exports = {
    data: new SlashCommandBuilder()
        .setName('xbox')
        .setDescription('Xbox Deals, Free Games & Game Pass notifications')
        .addSubcommand(subcommand =>
            subcommand
                .setName('set')
                .setDescription('Setup Xbox notifications (toggle deals, free games, Game Pass)')
                .addChannelOption(option =>
                    option.setName('channel')
                        .setDescription('Channel untuk mengirim update Xbox')
                        .setRequired(true)
                        .addChannelTypes(ChannelType.GuildText)
                )
                .addRoleOption(option =>
                    option.setName('role')
                        .setDescription('Role untuk di-tag saat ada update (optional)')
                        .setRequired(false)
                )
                .addBooleanOption(option =>
                    option.setName('deals')
                        .setDescription('Aktifkan notifikasi diskon Xbox (default: true)')
                        .setRequired(false)
                )
                .addBooleanOption(option =>
                    option.setName('free')
                        .setDescription('Aktifkan notifikasi game gratis (default: true)')
                        .setRequired(false)
                )
                .addBooleanOption(option =>
                    option.setName('gamepass')
                        .setDescription('Aktifkan notifikasi Game Pass (default: true)')
                        .setRequired(false)
                )
        )
        .addSubcommand(subcommand =>
            subcommand
                .setName('stop')
                .setDescription('Hentikan notifikasi Xbox di server ini')
        )
        .addSubcommand(subcommand =>
            subcommand
                .setName('status')
                .setDescription('Cek konfigurasi Xbox yang aktif')
        )
        .addSubcommand(subcommand =>
            subcommand
                .setName('now')
                .setDescription('Cek langsung deals/free/gamepass sekarang')
                .addStringOption(option =>
                    option.setName('type')
                        .setDescription('Tipe yang mau dicek')
                        .setRequired(false)
                        .addChoices(
                            { name: 'Deals (Diskon)', value: 'deals' },
                            { name: 'Free Games (Gratis)', value: 'free' },
                            { name: 'Game Pass', value: 'gamepass' },
                            { name: 'Semua', value: 'all' }
                        )
                )
        ),

    async execute(interaction) {
        const subcommand = interaction.options.getSubcommand();

        // ===== /xbox set =====
        if (subcommand === 'set') {
            if (!interaction.member.permissions.has(PermissionFlagsBits.ManageGuild)) {
                return interaction.reply({
                    embeds: [new EmbedBuilder().setColor('Red').setDescription('❌ Hanya admin yang bisa mengatur Xbox notifications!')],
                    ephemeral: true
                });
            }

            await interaction.deferReply({ ephemeral: true });

            const channel = interaction.options.getChannel('channel');
            const role = interaction.options.getRole('role');
            const enableDeals = interaction.options.getBoolean('deals') ?? true;
            const enableFree = interaction.options.getBoolean('free') ?? true;
            const enableGamepass = interaction.options.getBoolean('gamepass') ?? true;

            // At least one must be enabled
            if (!enableDeals && !enableFree && !enableGamepass) {
                return interaction.editReply({
                    embeds: [new EmbedBuilder().setColor('Red').setDescription('❌ Minimal pilih satu tipe notifikasi (deals, free, atau gamepass)!')]
                });
            }

            try {
                saveXboxConfig(
                    interaction.guildId,
                    channel.id,
                    role?.id || null,
                    enableDeals,
                    enableFree,
                    enableGamepass
                );

                const enabledList = [];
                if (enableDeals) enabledList.push('🎮 Deals (Diskon)');
                if (enableFree) enabledList.push('🆓 Free Games (Gratis)');
                if (enableGamepass) enabledList.push('🎯 Game Pass');

                const embed = new EmbedBuilder()
                    .setColor('#107C10')
                    .setTitle('✅ Xbox Notifications Configured!')
                    .setDescription(`Notifikasi Xbox berhasil diaktifkan!`)
                    .addFields(
                        { name: '📺 Channel', value: `${channel}`, inline: true },
                        { name: '🔔 Role Tag', value: role ? `${role}` : 'Tidak ada', inline: true },
                        { name: '📋 Notifikasi Aktif', value: enabledList.join('\n'), inline: false },
                        { name: '⏰ Jadwal', value: 'Setiap 6 jam (00:00, 06:00, 12:00, 18:00)', inline: false }
                    )
                    .setFooter({ text: 'Gunakan /xbox stop untuk menghentikan' });

                await interaction.editReply({ embeds: [embed] });

            } catch (error) {
                console.error('[Xbox] Set error:', error);
                await interaction.editReply({
                    embeds: [new EmbedBuilder().setColor('Red').setDescription('❌ Gagal menyimpan konfigurasi Xbox. Coba lagi.')]
                });
            }
        }

        // ===== /xbox stop =====
        else if (subcommand === 'stop') {
            if (!interaction.member.permissions.has(PermissionFlagsBits.ManageGuild)) {
                return interaction.reply({
                    embeds: [new EmbedBuilder().setColor('Red').setDescription('❌ Hanya admin yang bisa menghentikan Xbox notifications!')],
                    ephemeral: true
                });
            }

            const config = getXboxConfig(interaction.guildId);

            if (!config) {
                return interaction.reply({
                    embeds: [new EmbedBuilder().setColor('#ffaa00').setDescription('⚠️ Tidak ada notifikasi Xbox yang aktif di server ini.')],
                    ephemeral: true
                });
            }

            disableXbox(interaction.guildId);

            await interaction.reply({
                embeds: [new EmbedBuilder().setColor('#107C10').setDescription('✅ Notifikasi Xbox telah dihentikan untuk server ini.')],
                ephemeral: true
            });
        }

        // ===== /xbox status =====
        else if (subcommand === 'status') {
            const config = getXboxConfig(interaction.guildId);

            if (!config) {
                return interaction.reply({
                    embeds: [new EmbedBuilder().setColor('#ffaa00').setDescription('⚠️ Tidak ada notifikasi Xbox yang aktif di server ini.\n\nGunakan `/xbox set` untuk mengaktifkan.')],
                    ephemeral: true
                });
            }

            const statusDeals = config.enable_deals ? '✅ Aktif' : '❌ Nonaktif';
            const statusFree = config.enable_free ? '✅ Aktif' : '❌ Nonaktif';
            const statusGP = config.enable_gamepass ? '✅ Aktif' : '❌ Nonaktif';

            const embed = new EmbedBuilder()
                .setColor('#107C10')
                .setTitle('📊 Xbox Notification Status')
                .addFields(
                    { name: '📺 Channel', value: `<#${config.channel_id}>`, inline: true },
                    { name: '🔔 Role', value: config.role_id ? `<@&${config.role_id}>` : 'Tidak ada', inline: true },
                    { name: '🎮 Deals', value: statusDeals, inline: true },
                    { name: '🆓 Free Games', value: statusFree, inline: true },
                    { name: '🎯 Game Pass', value: statusGP, inline: true },
                    { name: '⏰ Jadwal', value: 'Setiap 6 jam', inline: true }
                )
                .setFooter({ text: 'Gunakan /xbox set untuk mengubah atau /xbox stop untuk menghentikan' });

            await interaction.reply({ embeds: [embed], ephemeral: true });
        }

        // ===== /xbox now =====
        else if (subcommand === 'now') {
            await interaction.deferReply();

            const type = interaction.options.getString('type') || 'all';
            const embeds = [];

            try {
                if (type === 'deals' || type === 'all') {
                    const deals = await fetchDeals();
                    embeds.push(formatDealsEmbed(deals.games));
                }

                if (type === 'free' || type === 'all') {
                    const free = await fetchFreeGames();
                    embeds.push(formatFreeEmbed(free.games));
                }

                if (type === 'gamepass' || type === 'all') {
                    const gp = await fetchGamePass();
                    embeds.push(formatGamePassEmbed(gp.newGames, gp.leavingGames));
                }

                await interaction.editReply({ embeds });

            } catch (error) {
                console.error('[Xbox] Now error:', error);
                await interaction.editReply({
                    embeds: [new EmbedBuilder().setColor('Red').setDescription('❌ Gagal mengambil data Xbox. Coba lagi nanti.')]
                });
            }
        }
    }
};
