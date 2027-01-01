import { NextResponse } from 'next/server';
import { requireAdmin } from '@/lib/adminAuth';
import { getBotGuildId } from '@/lib/botConfig';

export async function GET(request: Request) {
    const denied = await requireAdmin();
    if (denied) return denied;

    try {
        const guildId = getBotGuildId();
        return NextResponse.json({ guildId });
    } catch (error) {
        console.error('Bot Config API Error:', error);
        return NextResponse.json({ error: 'Internal Server Error' }, { status: 500 });
    }
}
