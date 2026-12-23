// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import {
    AppLink,
    Button,
    Card,
    CardContent,
    ChoiceField,
    FieldError,
    Input,
    Label,
    PageHeader,
    Select,
    SelectContent,
    SelectItem,
    SelectTrigger,
    SelectValue,
    SwitchField,
    Textarea,
    buttonVariants,
} from '@ferrohealth/ui';
import { Head, router, setLayoutProps, usePage } from '@inertiajs/react';
import { useState, type FormEvent } from 'react';

import { useConsoleMessages } from '@/lang';
import { useRefusal } from '@/lib/refusal';
import { systemText } from '@/lib/registry';
import type { Domain } from '@/types/domain';
import type { Source } from '@/types/source';

/** Each identifier type the operator API takes, by its code. */
const types = ['PI', 'MR', 'NI', 'SS', 'PPN', 'NH', 'JHN', 'HC', 'HI', 'HIN', 'REGPID', 'REGION'] as const;

/** The type an identifier of each kind has until another is picked. */
const usualType = { local: 'PI', national: 'NI' } as const;

/** One labelled field with its hint and, after a refusal, why under it. */
function Labelled({
    id,
    label,
    hint,
    refusal,
    children,
}: Readonly<{ id: string; label: string; hint?: string; refusal?: string; children: React.ReactNode }>) {
    return (
        <div className="grid gap-2">
            <Label htmlFor={id}>{label}</Label>
            {children}
            {hint ? <p className="text-sm text-muted-foreground">{hint}</p> : null}
            <FieldError id={`${id}-refusal`}>{refusal}</FieldError>
        </div>
    );
}

/** The form of a new identifier domain, or of a change of `domain`; the server takes it from an administrator alone. */
export default function DomainEdit({ domain, sources }: Readonly<{ domain: Domain | null; sources: Source[] }>) {
    const t = useConsoleMessages();
    const f = t.domainForm;
    const refusal = useRefusal();
    // What a refused field carries for a screen reader.
    const marked = (field: string) =>
        refusal(field) ? { 'aria-invalid': true, 'aria-describedby': `domain-${field}-refusal` } : {};
    const admin = usePage().props.operator?.role === 'admin';
    const [name, setName] = useState(domain?.name ?? '');
    const [system, setSystem] = useState(domain ? systemText(domain.system) : '');
    const [source, setSource] = useState(domain?.source_client_id ?? '');
    const [kind, setKind] = useState<'local' | 'national'>('local');
    const [picked, setPicked] = useState<string | null>(null);
    const type = picked ?? usualType[kind];
    const [sensitive, setSensitive] = useState(true);
    const [retire, setRetire] = useState(false);
    const [reason, setReason] = useState('');
    const [processing, setProcessing] = useState(false);
    const back = domain ? `/domains/${domain.id}` : '/domains';
    const title = domain ? f.editTitle(domain.name) : f.newTitle;
    setLayoutProps({
        crumbs: [
            { title: t.domains.title, href: '/domains' },
            ...(domain ? [{ title: domain.name, href: back }] : []),
            { title: domain ? t.domain.edit : t.domains.create },
        ],
    });

    const ready =
        admin &&
        name.trim() !== '' &&
        source !== '' &&
        (domain ? reason.trim() !== '' : system.trim() !== '') &&
        !processing;
    const send = (event: FormEvent<HTMLFormElement>) => {
        event.preventDefault();
        if (!ready) {
            return;
        }
        const options = { onStart: () => setProcessing(true), onFinish: () => setProcessing(false) };
        if (domain) {
            router.post(back, { name, source, retire: String(retire), reason }, options);
        } else {
            router.post(
                '/domains',
                { name, system, source, kind, identifier_type: type, sensitive: String(sensitive), reason },
                options,
            );
        }
    };

    return (
        <>
            <Head title={title} />
            <PageHeader title={title} description={f.adminOnly} />
            <Card className="max-w-2xl">
                <CardContent>
                    <form onSubmit={send} className="flex flex-col gap-6">
                        <Labelled id="domain-name" label={f.name}>
                            <Input
                                id="domain-name"
                                value={name}
                                onChange={(event) => setName(event.target.value)}
                                required
                                autoComplete="off"
                            />
                        </Labelled>
                        {domain ? null : (
                            <Labelled
                                id="domain-system"
                                label={f.system}
                                hint={f.systemHint}
                                refusal={refusal('system')}
                            >
                                <Input
                                    {...marked('system')}
                                    id="domain-system"
                                    value={system}
                                    onChange={(event) => setSystem(event.target.value)}
                                    className="font-mono"
                                    required
                                    autoComplete="off"
                                />
                            </Labelled>
                        )}
                        <Labelled id="domain-source" label={f.source} hint={f.sourceHint} refusal={refusal('source')}>
                            <Select value={source} onValueChange={(value) => setSource(String(value ?? ''))}>
                                <SelectTrigger {...marked('source')} id="domain-source" className="w-full">
                                    <SelectValue placeholder={f.sourcePick}>
                                        {sources.find((candidate) => candidate.id === source)?.name}
                                    </SelectValue>
                                </SelectTrigger>
                                <SelectContent>
                                    {sources
                                        .filter((candidate) => candidate.admission.kind === 'identity_provider')
                                        .map((candidate) => (
                                            <SelectItem key={candidate.id} value={candidate.id}>
                                                {candidate.name}
                                            </SelectItem>
                                        ))}
                                </SelectContent>
                            </Select>
                        </Labelled>
                        {domain ? (
                            <>
                                <SwitchField
                                    label={f.retire}
                                    description={f.retireHint}
                                    name="retire"
                                    checked={retire}
                                    onChange={setRetire}
                                />
                            </>
                        ) : (
                            <>
                                <ChoiceField
                                    legend={f.kind}
                                    name="kind"
                                    choices={[
                                        { value: 'local', title: f.local, description: f.localHint },
                                        { value: 'national', title: f.national, description: f.nationalHint },
                                    ]}
                                    value={kind}
                                    onChange={(value) => setKind(value === 'national' ? 'national' : 'local')}
                                />
                                <Labelled id="domain-type" label={f.type} hint={f.typeHint}>
                                    <Select
                                        value={type}
                                        onValueChange={(value) => setPicked(String(value ?? '') || null)}
                                    >
                                        <SelectTrigger id="domain-type" className="w-full">
                                            <SelectValue>{f.types[type]}</SelectValue>
                                        </SelectTrigger>
                                        <SelectContent>
                                            {types.map((code) => (
                                                <SelectItem key={code} value={code}>
                                                    {f.types[code]}
                                                </SelectItem>
                                            ))}
                                        </SelectContent>
                                    </Select>
                                </Labelled>
                                <SwitchField
                                    label={f.sensitive}
                                    description={f.sensitiveHint}
                                    name="sensitive"
                                    checked={sensitive}
                                    onChange={setSensitive}
                                />
                            </>
                        )}
                        <Labelled
                            id="domain-reason"
                            label={domain ? f.reason : f.reasonOptional}
                            hint={f.reasonHint}
                            refusal={refusal('reason')}
                        >
                            <Textarea
                                {...marked('reason')}
                                id="domain-reason"
                                value={reason}
                                maxLength={500}
                                required={domain !== null}
                                onChange={(event) => setReason(event.target.value)}
                            />
                        </Labelled>
                        <FieldError>{refusal('form')}</FieldError>
                        <div className="flex gap-2">
                            <Button type="submit" disabled={!ready}>
                                {domain ? f.save : f.create}
                            </Button>
                            <AppLink href={back} className={buttonVariants({ variant: 'outline' })}>
                                {f.cancel}
                            </AppLink>
                        </div>
                    </form>
                </CardContent>
            </Card>
        </>
    );
}
