// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import {
    Button,
    Dialog,
    DialogContent,
    DialogDescription,
    DialogFooter,
    DialogHeader,
    DialogTitle,
    Input,
    Label,
    Select,
    SelectContent,
    SelectItem,
    SelectTrigger,
    SelectValue,
    Textarea,
} from '@ferrohealth/ui';
import { router } from '@inertiajs/react';
import { useState, type FormEvent } from 'react';

import { useConsoleMessages } from '@/lang';
import type { PseudonymDomain } from '@/types/pseudonym';

/**
 * "Resolve a pseudonym": posts the pseudonym with the steward's reason and goes on to the person it resolves to.
 * The pseudonym lives in this dialog's state alone and is cleared once posted.
 */
export function ResolveDialog({
    domains,
    open,
    onOpenChange,
}: Readonly<{ domains: PseudonymDomain[]; open: boolean; onOpenChange: (open: boolean) => void }>) {
    const p = useConsoleMessages().pseudonyms;
    const active = domains.filter((domain) => domain.retired_at === undefined);
    const [namespace, setNamespace] = useState(active[0]?.namespace ?? '');
    const [pseudonym, setPseudonym] = useState('');
    const [reason, setReason] = useState('');
    const [touched, setTouched] = useState(false);
    const [processing, setProcessing] = useState(false);

    const send = (event: FormEvent<HTMLFormElement>) => {
        event.preventDefault();
        setTouched(true);
        if (namespace === '' || pseudonym.trim() === '' || reason.trim() === '') {
            return;
        }
        router.post(
            '/pseudonyms/resolve',
            { namespace, pseudonym: pseudonym.trim(), reason: reason.trim() },
            {
                onStart: () => setProcessing(true),
                onFinish: () => {
                    setProcessing(false);
                    setPseudonym('');
                },
            },
        );
    };

    return (
        <Dialog open={open} onOpenChange={onOpenChange}>
            <DialogContent>
                <form onSubmit={send} className="flex flex-col gap-4">
                    <DialogHeader>
                        <DialogTitle>{p.resolve}</DialogTitle>
                        <DialogDescription>{p.resolveLine}</DialogDescription>
                    </DialogHeader>
                    <div className="grid gap-2">
                        <Label htmlFor="resolve-namespace">{p.namespace}</Label>
                        <Select value={namespace} onValueChange={(value) => setNamespace(String(value ?? ''))}>
                            <SelectTrigger id="resolve-namespace" className="w-full">
                                <SelectValue />
                            </SelectTrigger>
                            <SelectContent>
                                {active.map((domain) => (
                                    <SelectItem key={domain.id} value={domain.namespace}>
                                        {domain.name}
                                    </SelectItem>
                                ))}
                            </SelectContent>
                        </Select>
                    </div>
                    <div className="grid gap-2">
                        <Label htmlFor="resolve-pseudonym">{p.pseudonym}</Label>
                        <Input
                            id="resolve-pseudonym"
                            value={pseudonym}
                            onChange={(event) => setPseudonym(event.target.value)}
                            className="font-mono"
                            autoComplete="off"
                            required
                        />
                    </div>
                    <div className="grid gap-2">
                        <Label htmlFor="resolve-reason">{p.reason}</Label>
                        <Textarea
                            id="resolve-reason"
                            value={reason}
                            maxLength={500}
                            aria-invalid={touched && reason.trim() === ''}
                            onChange={(event) => setReason(event.target.value)}
                        />
                        {touched && reason.trim() === '' ? (
                            <p className="text-sm text-destructive">{p.reasonRequired}</p>
                        ) : null}
                    </div>
                    <DialogFooter>
                        <Button type="button" variant="outline" onClick={() => onOpenChange(false)}>
                            {p.cancel}
                        </Button>
                        <Button type="submit" disabled={processing}>
                            {p.resolveAction}
                        </Button>
                    </DialogFooter>
                </form>
            </DialogContent>
        </Dialog>
    );
}
