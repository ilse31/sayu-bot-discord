import type { Metadata } from 'next';
import Link from 'next/link';
import PolicyPage from '@/components/PolicyPage';
import { getPolicyDetails } from '@/lib/policy';

export const dynamic = 'force-dynamic';
export const metadata: Metadata = { title: 'Privacy Policy | Sayu Bot' };

export default function PrivacyPolicy() {
    const details = getPolicyDetails();

    return (
        <PolicyPage title="Privacy Policy" effectiveDate={details?.effectiveDate}>
            <h2>Who operates Sayu</h2>
            <p>Sayu is a Discord application operated by the Sayu team. This policy covers the bot and its dashboard. Discord describes how it handles data in its own <a href="https://discord.com/privacy">Privacy Policy</a>.</p>

            <h2>Data Sayu processes</h2>
            <ul>
                <li><strong>Account and server data.</strong> Sayu processes Discord user, server, channel, role, and message identifiers for its features. Sayu may store usernames, display names, and avatar URLs for analytics and the dashboard.</li>
                <li><strong>Messages, moderation, and voice activity.</strong> Sayu can store the text, sender and channel identifiers, and timestamps of non-empty messages it receives from users, including messages that do not mention Sayu. It can record moderation events and when users join or leave voice channels and how long they stay. Server staff may receive reports and logs according to their server’s configuration.</li>
                <li><strong>AI features.</strong> Sayu can store conversations to preserve context. To generate a response or summarize a conversation, Sayu sends the relevant prompts, earlier context, or images submitted for analysis to Xiaomi MiMo.</li>
                <li><strong>Audio and media.</strong> {details?.audioProcessing ?? 'Production services and the data they receive are pending operator confirmation.'}</li>
                <li><strong>Feature settings and dashboard access.</strong> Sayu can store birthday details, poll votes, report settings, and uploaded soundboard clips. Dashboard administrators sign in through Discord OAuth. Sayu checks their Discord account identifier for authorization and uses a session cookie to keep them signed in.</li>
            </ul>

            <h2>Storage, access, and retention</h2>
            <p>Sayu stores bot data in databases used by its features. Authorized operators can access the data to administer the service. Server staff may receive reports or logs in their configured channels. The relevant feature providers receive data as described above.</p>
            <p className="whitespace-pre-line">{details?.retention ?? 'Retention periods, backup handling, and what happens after a server removes Sayu are pending operator confirmation.'}</p>

            <h2>Data requests</h2>
            <p>To ask for access to, correction of, or deletion of your data, contact {details ? <a href={`mailto:${details.email}`}>{details.email}</a> : 'the Sayu team (contact pending)'}. Include your Discord user ID and, when relevant, the server or channel where you used Sayu. Send requests privately and never include passwords, Discord tokens, or authentication codes.</p>
            <p>See also the <Link href="/terms-of-service">Sayu Bot Terms of Service</Link>.</p>
        </PolicyPage>
    );
}
