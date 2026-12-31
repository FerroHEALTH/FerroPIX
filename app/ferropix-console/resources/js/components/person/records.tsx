// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import { Button, Table, TableBody, TableCell, TableHead, TableHeader, TableRow, useFormat } from '@ferrohealth/ui';

import { RecordStatus } from '@/components/person/identifiers';
import { useSeparate } from '@/components/person/separate';
import { useConsoleMessages } from '@/lang';
import { sexWord } from '@/lib/words';
import type { Demographics, Person, SourceRecord } from '@/types/person';

type Field = 'family' | 'given' | 'birth' | 'sex' | 'postcode' | 'phone';

const fields: readonly Field[] = ['family', 'given', 'birth', 'sex', 'postcode', 'phone'];

/** Every value of `field` that `demographics` states, each once: a record may hold several names, addresses and numbers. */
function valuesOf(demographics: Demographics, field: Field): string[] {
    const all = (): (string | undefined)[] => {
        switch (field) {
            case 'family':
                return (demographics.names ?? []).map((name) => name.family);
            case 'given':
                return (demographics.names ?? []).map((name) => name.given?.join(' '));
            case 'birth':
                return [demographics.birth_date];
            case 'sex':
                return [demographics.gender];
            case 'postcode':
                return (demographics.addresses ?? []).map((address) => address.postal_code);
            case 'phone':
                return (demographics.telecom ?? [])
                    .filter((telecom) => telecom.system === 'phone')
                    .map((telecom) => telecom.value);
        }
    };
    return [...new Set(all().filter((value): value is string => Boolean(value)))];
}

/** The record the person's leading demographics come from, else its first record. */
function leadingRecord(person: Person): SourceRecord | undefined {
    const leading = JSON.stringify(person.leading ?? {});
    return (
        person.records.find((record) => JSON.stringify(record.demographics) === leading) ??
        person.records.find((record) => record.state === 'active') ??
        person.records[0]
    );
}

/** Every record of the person side by side, each field marked against the leading record. */
export function Records({ person }: Readonly<{ person: Person }>) {
    const t = useConsoleMessages();
    const r = t.records;
    const format = useFormat();
    const leading = leadingRecord(person);
    const separable =
        person.status === 'active' && person.records.filter((record) => record.state === 'active').length > 1;
    const records = leading ? [leading, ...person.records.filter((record) => record.id !== leading.id)] : [];
    const { separate, dialog } = useSeparate(person.id, records);
    const shown = (field: Field, value: string): string => {
        if (field === 'birth') {
            return format.date(value);
        }
        return field === 'sex' ? sexWord(t, value) : value;
    };
    return (
        <div className="flex flex-col gap-2">
            <Table>
                <TableHeader>
                    <TableRow>
                        <TableHead>{r.field}</TableHead>
                        {records.map((record) => (
                            <TableHead key={record.id}>{record.domain.name}</TableHead>
                        ))}
                    </TableRow>
                </TableHeader>
                <TableBody>
                    {fields.map((field) => (
                        <TableRow key={field}>
                            <TableHead scope="row">{r.fields[field]}</TableHead>
                            {records.map((record, index) => {
                                const values = valuesOf(record.demographics, field);
                                const lead = leading ? valuesOf(leading.demographics, field) : [];
                                const same = values.some((value) => lead.includes(value));
                                return (
                                    <TableCell key={record.id}>
                                        {values.length === 0 ? (
                                            <span aria-label={r.absent} className="text-muted-foreground">
                                                –
                                            </span>
                                        ) : (
                                            <span className="flex items-center gap-1">
                                                {values.map((value) => shown(field, value)).join(', ')}
                                                {index > 0 && lead.length > 0 ? (
                                                    <span
                                                        aria-label={same ? r.agrees : r.differs}
                                                        className={
                                                            same
                                                                ? 'text-muted-foreground'
                                                                : 'font-semibold text-destructive'
                                                        }
                                                    >
                                                        {same ? '✓' : '≠'}
                                                    </span>
                                                ) : null}
                                            </span>
                                        )}
                                    </TableCell>
                                );
                            })}
                        </TableRow>
                    ))}
                    <TableRow>
                        <TableHead scope="row">{t.person.state}</TableHead>
                        {records.map((record) => (
                            <TableCell key={record.id}>
                                <RecordStatus state={record.state} retired={record.retired} />
                            </TableCell>
                        ))}
                    </TableRow>
                    <TableRow>
                        <TableHead scope="row">{r.lastFed}</TableHead>
                        {records.map((record) => (
                            <TableCell oneLine key={record.id}>
                                {format.moment(record.received_at)}
                            </TableCell>
                        ))}
                    </TableRow>
                    {separable ? (
                        <TableRow>
                            <TableHead scope="row">{t.separate.row}</TableHead>
                            {records.map((record) => (
                                <TableCell key={record.id}>
                                    {record.state === 'active' ? (
                                        <Button variant="outline" size="sm" onClick={() => separate(record)}>
                                            {t.separate.action}
                                            <span className="sr-only">{record.domain.name}</span>
                                        </Button>
                                    ) : null}
                                </TableCell>
                            ))}
                        </TableRow>
                    ) : null}
                </TableBody>
            </Table>
            {leading ? <p className="text-sm text-muted-foreground">{r.compared(leading.domain.name)}</p> : null}
            {dialog}
        </div>
    );
}
