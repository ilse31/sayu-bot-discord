import type { Metadata } from 'next';
import Link from 'next/link';
import PolicyPage from '@/components/PolicyPage';
import { getPolicyDetails } from '@/lib/policy';

export const dynamic = 'force-dynamic';
export const metadata: Metadata = { title: 'Terms of Service | Sayu Bot' };

export default function TermsOfService() {
    const details = getPolicyDetails();

    return (
        <PolicyPage title="Terms of Service" effectiveDate={details?.effectiveDate}>
            <h2>Using Sayu Bot</h2>
            <p>These terms apply to your use of Sayu Bot, a Discord application operated by the Sayu team. Sayu provides chat, server management, analytics, scheduling, and media features. The features available to you depend on your server configuration and Discord permissions. Discord’s own terms and community rules apply when you use Discord.</p>

            <h2>Server administration and acceptable use</h2>
            <p>Install Sayu only on servers you are authorized to manage. If you manage a server, review Sayu’s permissions and tell members about features that log or analyze their activity. Use moderation features only when authorized. Do not use Sayu to harass people, distribute unlawful content, abuse Discord, or infringe anyone’s rights. Share or play media only when you have permission to do so.</p>

            <h2>AI and external content</h2>
            <p>AI responses can be inaccurate or inappropriate. Check information before relying on it. Avoid sending passwords, access tokens, or sensitive personal information to Sayu. Media and informational features can depend on third-party services.</p>

            <h2>Availability and removal</h2>
            <p>The Sayu team may update or discontinue features, or restrict access to address abuse or protect the service. Server administrators can remove Sayu through Discord. See the <Link href="/privacy-policy">Sayu Bot Privacy Policy</Link> for how Sayu handles data.</p>

            <h2>Contact</h2>
            <p>For questions about these terms or to report misuse, contact {details ? <a href={`mailto:${details.email}`}>{details.email}</a> : 'the Sayu support team (contact pending)'}.</p>
        </PolicyPage>
    );
}
