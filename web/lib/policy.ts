import { notFound } from 'next/navigation';

export function getPolicyDetails() {
    const email = process.env.SAYU_POLICY_EMAIL?.trim();
    const effectiveDate = process.env.SAYU_POLICY_EFFECTIVE_DATE?.trim();
    const retention = process.env.SAYU_POLICY_RETENTION?.trim();
    const audioProcessing = process.env.SAYU_POLICY_AUDIO_PROCESSING?.trim();

    if (email && effectiveDate && retention && audioProcessing) {
        return { email, effectiveDate, retention, audioProcessing };
    }

    if (process.env.NODE_ENV !== 'development') {
        notFound();
    }

    return null;
}
