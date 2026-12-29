<!-- SPDX-FileCopyrightText: Cadasto B.V. -->
<!-- SPDX-License-Identifier: BUSL-1.1 -->

# What is kept, and erasing a person

**No release of FerroPIX erases a person yet.** What this page describes is built and is
mounted under `profile = "development"` alone, with invented data, until the open points of
[#1352](https://github.com/FerroHEALTH/FerroPIX/issues/1352) are done. A release answers its
addresses like any address it does not know.

An erasure takes one record of a source at a time, and the person goes with the last
record. It asks for a scope of its own, `operator.erasure_scope`, which has no default, and
for a [journal of erasures](configuration.md#erasure); without either nothing is erased.
Nothing is erased by itself when a retention period ends ([#1349](https://github.com/FerroHEALTH/FerroPIX/issues/1349)).

1. Name the body that answers for the records of the identifier domain: `PATCH
   /operator/domains/{id}` with `answered_by` and a reason. A request for one body erases no
   record of another (GDPR Art. 4(7)), and a domain that names none erases nothing. That
   stops a mistake and no person: the scope reaches the records of every body, so give it
   only to somebody who may act for all of them.
2. **Check yourself that nobody needs the record.** FerroPIX cannot put a hold on a
   record yet ([#1360](https://github.com/FerroHEALTH/FerroPIX/issues/1360)): a legal
   claim (GDPR Art. 17(3)(e)) or a patient who asked for restriction (Art. 18(1)) stops
   no erasure here.
3. Ask what goes: `POST /operator/erasures/preview` with the `body`, the `system`,
   the id of the `record` and its `number` in that domain. A number that is not the
   record's answers `404`, so a wrong id erases nobody. The preview answers ids and
   versions, and the pseudonymisation domains the person is known in, each namespace with
   its name. Deal with the records under those pseudonyms first: nobody can say afterwards
   whose they are.
4. Erase: `POST /operator/erasures` with the same four, `records` and `persons` as the
   preview gave them, the `ground` (`no-longer-necessary`, `consent-withdrawn`,
   `objection`, `unlawful`, `legal-obligation` or `child`, the points of Art. 17(1)), a
   `case_number`, `pseudonym_domains` with the namespaces that are dealt with, all of the
   preview's, and `exceptions_checked` set to `true` once you did step 2. A case number
   that holds a number of the patient is refused, because it stays. Has the patient a
   pseudonym since the preview? Then the answer is `409`: ask for the preview again.
   It is `409` too while a message about the patient is being sent: ask again after some
   minutes.

It cannot be undone, so have a second person check it. Read the answer: `tell_yourself`
names the HL7 v2 consumers and the subscribers no message tells (Art. 19), `waiting_for`
those a message waits for and who may not have it yet. `subscriptions_ended` names each
PMIR subscription whose criteria named the patient: it is ended, and takes the message of
this erasure first. While `line_safe` is false, restore no backup.
When the answer is any `503`, or none came, ask for the preview again: it finds the
record when nothing was erased, and answers `404` when it was. An erasure is done whole or
not at all. Its audit record names the recipients too, `waiting-for` and `not-told`, so
you can read them there when the answer was lost or the patient asks for them (Art. 19).

A message by which a source deletes a patient is no erasure. After an ITI-104
Remove Patient or an ITI-93 `DELETE` nobody is answered that number any more.
The versions stay, and the next message of the source brings the patient back.

## Whom to tell yourself

`tell_yourself` names who FerroPIX knows and sends nothing. While `[pmir]` is off that is
each subscriber that did not ask for one other patient. It cannot name these, so look for
them yourself (Art. 19):

- a subscriber that ended its subscription before the erasure and kept what it had;
- a system that asked: by PIX, PIXm, PDQ, PDQm or XCPD. Your audit repository holds who
  asked for the patient;
- another source of the same patient, which answers for its own record.

## What the patient has to be told

Tell the patient that the record is erased and that a trace of its number stays, for how
long and why (Art. 12(3), 13 and 14). The trace is an HMAC under a key of your own. It
is health data still, so name its ground in Art. 9(2) before you erase. Where the hospital
treated the patient that is often point (h). Point (h) does not cover somebody who was recorded
unlawfully (Art. 17(1)(d)), such as a person who never was a patient. Decide with your data
protection officer whether another point does. FerroPIX cannot erase without the trace yet
([#1387](https://github.com/FerroHEALTH/FerroPIX/issues/1387)): where no ground covers it,
have the source stop sending the person first, and do not erase here before that is built.

The trace knows one number of one system, as the source wrote it. The same patient under
another system, or under the number written another way, is another number: it is taken.

## An erased number that is needed again

A source that sends an erased number is refused, so that the next load does not undo
the erasure. Does the source keep sending it for the same patient? Then have the record
erased there too. Was the number given to somebody else, or is the same patient
registered again? Then a steward or an administrator has it taken again: `POST
/operator/erased-numbers/accept` with the `system`, the `value`, `taken_for`
(`another-person` or `same-patient`) and a `reason` that names no patient: one that holds the number is refused. The source
sends its message again after that.

First tell those whom the erasure named under `tell_yourself`: they may still hold the
former patient under the number. While a record has the number, one that was left standing
after a restore, `another-person` answers `409` and nothing changes. Erase that record
first, or the new person's messages would be written over it.

The audit record names the number. The acceptance has a line of its own in the journal of
erasures, so a restored backup does not refuse the number again. While `line_safe` is
false, restore no backup. A pseudonym of an erased patient is never given out again.

## How long things stay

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
