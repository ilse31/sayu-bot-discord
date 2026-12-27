import type { ReactNode } from 'react';
import Link from 'next/link';

type PolicyPageProps = {
    title: string;
    effectiveDate?: string;
    children: ReactNode;
};

export default function PolicyPage({ title, effectiveDate, children }: PolicyPageProps) {
    return (
        <main className="mx-auto min-h-[70vh] max-w-3xl px-6 py-14 sm:py-20">
            <Link href="/" className="text-sm text-indigo-300 underline underline-offset-4">
                Sayu Bot
            </Link>
            <h1 className="mt-5 text-3xl font-bold tracking-tight sm:text-4xl">{title}</h1>
            <p className="mt-3 text-sm text-slate-400">
                {effectiveDate ? `Effective ${effectiveDate}` : 'Draft preview. Publication details pending.'}
            </p>
            <div className="mt-10 space-y-4 leading-7 text-slate-300 [&_a]:text-indigo-300 [&_a]:underline [&_h2]:mt-8 [&_h2]:text-lg [&_h2]:font-semibold [&_h2]:text-white [&_ul]:list-disc [&_ul]:space-y-3 [&_ul]:pl-6">
                {children}
            </div>
        </main>
    );
}
