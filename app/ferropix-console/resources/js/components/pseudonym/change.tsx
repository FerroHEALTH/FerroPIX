// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import {
    Button,
    FieldError,
    Input,
    Label,
    Sheet,
    SheetContent,
    SheetDescription,
    SheetFooter,
    SheetHeader,
    SheetTitle,
    SwitchField,
    Textarea,
} from '@ferrohealth/ui';
import { router } from '@inertiajs/react';
import { useState, type FormEvent } from 'react';

import { useConsoleMessages } from '@/lang';
import { useRefusal } from '@/lib/refusal';
import type { PseudonymDomain } from '@/types/pseudonym';

/** "Change": a side sheet that renames `domain`, names its recipients or retires it, with a reason. */
export function ChangeSheet({
    domain,
    open,
    onOpenChange,
}: Readonly<{ domain: PseudonymDomain; open: boolean; onOpenChange: (open: boolean) => void }>) {
    const t = useConsoleMessages();
    const p = t.pseudonyms;
    const c = t.pseudonymDomain;
    const refusal = useRefusal();
    const [name, setName] = useState(domain.name);
    const [recipients, setRecipients] = useState(domain.consumer_client_ids.join('\n'));
    const [readers, setReaders] = useState(domain.reader_client_ids.join('\n'));
    const [subscribers, setSubscribers] = useState(domain.subscriber_client_ids.join('\n'));
    const [retire, setRetire] = useState(false);
    const [reason, setReason] = useState('');
    const [processing, setProcessing] = useState(false);
    const ready = name.trim() !== '' && reason.trim() !== '' && !processing;
    const send = (event: FormEvent<HTMLFormElement>) => {
        event.preventDefault();
        if (ready) {
            router.post(
                `/pseudonym-domains/${domain.id}`,
                { name, recipients, readers, subscribers, retire: String(retire), reason },
                {
                    onStart: () => setProcessing(true),
                    onSuccess: () => onOpenChange(false),
                    onFinish: () => setProcessing(false),
                },
            );
        }
    };
    return (
        <Sheet open={open} onOpenChange={onOpenChange}>
            <SheetContent size="lg" className="flex flex-col gap-4">
                <form onSubmit={send} className="flex h-full flex-col gap-4">
                    <SheetHeader>
                        <SheetTitle>{c.changeTitle}</SheetTitle>
                        <SheetDescription>{c.changeLine}</SheetDescription>
                    </SheetHeader>
                    <div className="flex flex-col gap-4 overflow-y-auto px-4">
                        <div className="grid gap-2">
                            <Label htmlFor="change-name">{p.name}</Label>
                            <Input
                                id="change-name"
                                value={name}
                                onChange={(event) => setName(event.target.value)}
                                autoComplete="off"
                                required
                            />
                        </div>
                        <div className="grid gap-2">
                            <Label htmlFor="change-recipients">{p.recipients}</Label>
                            <Textarea
                                id="change-recipients"
                                value={recipients}
                                onChange={(event) => setRecipients(event.target.value)}
                                autoComplete="off"
                                aria-describedby="change-recipients-hint"
                            />
                            <p id="change-recipients-hint" className="text-sm text-muted-foreground">
                                {p.recipientsHint}
                            </p>
                        </div>
                        <div className="grid gap-2">
                            <Label htmlFor="change-readers">{p.readers}</Label>
                            <Textarea
                                id="change-readers"
                                value={readers}
                                onChange={(event) => setReaders(event.target.value)}
                                autoComplete="off"
                                aria-describedby="change-readers-hint"
                            />
                            <p id="change-readers-hint" className="text-sm text-muted-foreground">
                                {p.readersHint}
                            </p>
                        </div>
                        <div className="grid gap-2">
                            <Label htmlFor="change-subscribers">{p.subscribers}</Label>
                            <Textarea
                                id="change-subscribers"
                                value={subscribers}
                                onChange={(event) => setSubscribers(event.target.value)}
                                autoComplete="off"
                                aria-describedby="change-subscribers-hint"
                            />
                            <p id="change-subscribers-hint" className="text-sm text-muted-foreground">
                                {p.subscribersHint}
                            </p>
                        </div>
                        <SwitchField
                            label={c.retire}
                            description={c.retireHint}
                            name="retire"
                            checked={retire}
                            onChange={setRetire}
                        />
                        <div className="grid gap-2">
                            <Label htmlFor="change-reason">{p.reason}</Label>
                            <Textarea
                                id="change-reason"
                                value={reason}
                                maxLength={500}
                                required
                                onChange={(event) => setReason(event.target.value)}
                                aria-invalid={refusal('reason') ? true : undefined}
                                aria-describedby="change-reason-refusal"
                            />
                            <FieldError id="change-reason-refusal">{refusal('reason')}</FieldError>
                        </div>
                        <FieldError>{refusal('form')}</FieldError>
                    </div>
                    <SheetFooter className="mt-auto">
                        <Button type="submit" variant={retire ? 'destructive' : 'default'} disabled={!ready}>
                            {retire ? c.saveRetire : c.saveChange}
                        </Button>
                        <Button type="button" variant="outline" onClick={() => onOpenChange(false)}>
                            {p.cancel}
                        </Button>
                    </SheetFooter>
                </form>
            </SheetContent>
        </Sheet>
    );
}
