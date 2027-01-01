import { NextResponse } from 'next/server';
import { getServerSession } from 'next-auth';
import { authOptions } from '@/lib/auth';
import { isAdminInDB } from '@/lib/settingsDB';

/**
 * Returns an error response unless the caller is an admin right now.
 * The list is checked on every request, so a removed admin loses access
 * even while their session cookie is still valid.
 */
export async function requireAdmin(): Promise<NextResponse | null> {
    const session = await getServerSession(authOptions);
    const userId = (session?.user as { id?: string } | undefined)?.id;
    if (!userId) {
        return NextResponse.json({ error: 'Unauthorized' }, { status: 401 });
    }
    if (userId !== process.env.ADMIN_ID && !isAdminInDB(userId)) {
        return NextResponse.json({ error: 'Forbidden' }, { status: 403 });
    }
    return null;
}
