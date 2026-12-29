<!-- SPDX-FileCopyrightText: Cadasto B.V. -->
<!-- SPDX-License-Identifier: BUSL-1.1 -->

# What is kept, and erasing a person

**FerroPIX cannot erase a person today.** A patient whose data you have to
destroy, because they asked for it or because your retention period ended,
stays in the database with every version of their name, birth date, address
and numbers. The design and the work are in
[#1349](https://github.com/FerroHEALTH/FerroPIX/issues/1349).

A message by which a source deletes a patient is no erasure. After an ITI-104
Remove Patient or an ITI-93 `DELETE` nobody is answered that number any more.
The versions stay, and the next message of the source brings the patient back.

| What | How long it stays |
|---|---|
| Records with all their versions and numbers, removed ones too | without an end |
| Persons, links, waiting and decided pairs, merges, pseudonyms | without an end |
| The actions of stewards and administrators, with their reasons | without an end |
| What an outbound message says of a patient (ITI-93, ITI-10, XCPD) | until it is delivered or given up; a message that a recipient does not take waits until it does, or until you pass over it |
| The row of a delivered or abandoned message: when, to whom, the outcome | [`outbox.retention`](configuration.md#outbox), 30 days by default |
| The receipt of an HL7 v2 message | 30 days |
| An HMAC of the own number of an erased record, with its domain, so that the source does not bring the patient back; it is personal data, and your record of processing names its ground (GDPR Art. 9(2), 17(3) and 30) | `erasure.keep_numbers` after a source last sent the number. Each refused message starts the time again, so the HMAC stays for as long as a source sends the number |
| An HMAC of each pseudonym of an erased person, so that nobody else is given it: the record under it may be kept longer (GDPR Art. 17(3)(b)) | as long as the store |
| A line of the [journal of erasures](configuration.md#erasure), when you keep one: the act and the random ids of the records, sealed | `erasure.keep_numbers`; its number and date stay |
| An audit record | until your audit repository took it; the period there is the repository's |

"Until" is what a reader of the database sees. On disk a row that is emptied or
deleted stays until PostgreSQL vacuums the table, and in the archived
write-ahead log and on a standby for as long as you keep those. A backup holds
what the database held when you made it, for as long as you keep the backup.

The row of a settled message names no patient. An administrator can still trace
it to the merge that wrote it, and so to the persons, so treat it as personal
data until it is pruned.

Name these periods in your record of processing activities (GDPR
Art. 30(1)(f)).
