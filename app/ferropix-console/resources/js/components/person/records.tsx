// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow, useFormat } from '@ferrohealth/ui';

import { useConsoleMessages } from '@/lang';
import { sexWord } from '@/lib/words';
import type { Demographics, Person, SourceRecord } from '@/types/person';

type Field = 'family' | 'given' | 'birth' | 'sex' | 'postcode' | 'phone';

const fields: readonly Field[] = ['family', 'given', 'birth', 'sex', 'postcode', 'phone'];

/** The value of `field` that `demographics` states, as the comparison reads it. */
function valueOf(demographics: Demographics, field: Field): string | undefined {
    const name = demographics.names?.[0];
    switch (field) {
        case 'family':
            return name?.family;
        case 'given':
            return name?.given?.join(' ') || undefined;
        case 'birth':
            return demographics.birth_date;
        case 'sex':
            return demographics.gender;
        case 'postcode':
            return demographics.addresses?.find((address) => address.postal_code)?.postal_code;
        case 'phone':
            return demographics.telecom?.find((telecom) => telecom.system === 'phone')?.value;
    }
}

/** The record the person's leading demographics come from, else its first record. */
function leadingRecord(person: Person): SourceRecord | undefined {
    const leading = JSON.stringify(person.leading ?? {});
    return person.records.find((record) => JSON.stringify(record.demographics) === leading) ?? person.records[0];
}

/** Every record of the person side by side, each field marked against the leading record. */
export function Records({ person }: Readonly<{ person: Person }>) {
    const t = useConsoleMessages();
    const r = t.records;
    const format = useFormat();
    const leading = leadingRecord(person);
    const records = leading ? [leading, ...person.records.filter((record) => record.id !== leading.id)] : [];
    const shown = (record: SourceRecord, field: Field): string | undefined => {
        const value = valueOf(record.demographics, field);
        if (value === undefined) {
            return undefined;
        }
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
                                const value = shown(record, field);
                                const lead = leading ? valueOf(leading.demographics, field) : undefined;
                                const same = valueOf(record.demographics, field) === lead;
                                return (
                                    <TableCell key={record.id}>
                                        {value === undefined ? (
                                            <span aria-label={r.absent} className="text-muted-foreground">
                                                –
                                            </span>
                                        ) : (
                                            <span className="flex items-center gap-1">
                                                {value}
                                                {index > 0 ? (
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
                        <TableHead scope="row">{r.lastFed}</TableHead>
                        {records.map((record) => (
                            <TableCell key={record.id} className="whitespace-nowrap">
                                {format.moment(record.received_at)}
                            </TableCell>
                        ))}
                    </TableRow>
                </TableBody>
            </Table>
            {leading ? <p className="text-sm text-muted-foreground">{r.compared(leading.domain.name)}</p> : null}
        </div>
    );
}
