<!-- SPDX-FileCopyrightText: Cadasto B.V. -->
<!-- SPDX-License-Identifier: BUSL-1.1 -->

# The steward's guide

A data steward decides what the matcher could not: whether two records
describe one patient. This page walks the work in the order you do it, in
the operator console ([The operator console](console.md)). Every decision,
merge and revert is one steward action in the audit trail with your name
and your reason, and one BALP record on the server's audit trail. A
decision deletes nothing: a record stays a record, and a merge can be
reverted.

## The review queue

The matcher links a pair it is certain of by itself, and leaves a pair
below its possible threshold alone ([Matching](matching.md)). Every pair in
between waits in the review queue at `/queue`: the probable pairs first,
then by score, then the longest wait. Each row shows both leading names,
their birth dates and domains, the score and the grade.

- **Review next pair** opens the first pair of the list.
- A pair's id opens it in a side panel beside the list, with its fields
  side by side, the reason and the three decisions. **Open full
  comparison** opens its page.
- `j` and `k` move along the list, Enter opens the focused pair and `x`
  closes it.
- The filters narrow the queue by grade, source, days waiting, or to the
  pairs deferred until a later day. They identify no one, so they sit in
  the address you can bookmark.

## Compare and decide

The pair's page has three tabs. **Compare** puts the two records side by
side, the fields that differ first, with what linking would do and why the
pair scored as it did: each field's weight and the review and auto-link
thresholds. **Identifiers** shows the two persons the records are in,
with their identifiers masked, and what a link would move or keep.
**Other candidates** lists the other pairs that wait and hold either record, deferred ones too.

A death that a record states stands first and in red, on the page and in the queue.

When the two persons hold different numbers in a domain that gives a person
one, such as two BSNs, the page, the side panel and the link dialog say so
first, with the last characters of both. Such a pair cannot be linked
([Hard conflicts](matching.md#hard-conflicts)). First find out which number is wrong:

- **The new number is a typing error:** choose **Defer**, and ask the source to correct it. The pair
  [closes by itself](matching.md#grades) once it has, unless the name and the birth date make it a
  pair too: then choose **Not a match**.
- **The old number was wrong,** and the record is of the other patient: do not answer the pair yet.
  **Not a match** keeps the two apart for good, also when every later message agrees.
  1. [Take out](#take-one-record-out) the record with the corrected number, and then each record that names
     it, such as the laboratory's.
  2. Choose **Link records** on the pair of the corrected record and the other patient.
  3. Answer [whose the earlier results are](#whose-results) now. That does not wait for step 4.
  4. Link the other records that you took out to the same patient. One that still states the old number
     cannot be linked: ask its source to send it with the right number, then link it if it does not join
     by itself. Until then it stands alone, and new results under it are at neither patient.
- **You do not know:** choose **Defer**.

You decide in the bar at the foot of the page, always with a reason. The
keys `l`, `n` and `d` start a decision, and `[` and `]` go to the previous
and next pair.

- **Link:** the records are one patient. When they sit in two
  patients, linking merges the second into the first, and the console asks
  first in a dialog that names what moves.
- **Not a match:** the records are two patients. The pair stays out
  of the queue until a record's demographics change.
- **Defer:** decide later. Give the day the pair comes back. A deferred pair
  can be decided on any day, also before it comes back.

A source can change a record while its pair waits. The list and the page then
show what the records state now, and say that the pair changed since it was
found; the page scores it again on that. When a source removed one of the
records, the pair can no longer be linked: choose **Not a match** to take it out
of the queue.

When a source merges the two records of a pair itself, the pair leaves the queue, and
**Merges** names it with that merge. A pair of the replaced record with a record of
another patient stays, because the source said nothing of the two. Decide the pair of the
record that took its place, when there is one: **Link records** there closes both.
**Not a match** on the old pair holds for the record that took its place.

Previous and Next lead to the neighbouring pairs. After a decision the next
pair opens. If another steward decided the
pair first, or a source changed a record's demographics after you opened
it, the server refuses with `409` and nothing is written: the bar says so
and offers a reload. A feed that changes only a record's
identifiers or other fields the matcher does not compare leaves your
decision standing, and leaves the pair's score, evidence and versions as
they were.

### One number, two names

A pair can share a national number and state another name, for example after a
marriage. FerroPIX does not join the two by itself, since the same number is
sometimes typed for two patients. The pair waits in the queue, and its score
card names the reason: one number, but not one name and birth date.

- **It is one patient:** choose **Link records**. That settles it. Later messages
  of either record keep the person as it is, and the pair does not come back.
- **Two young children who share the number, such as twins:** read [May be twins](#may-be-twins) first. A
  late "Baby girl" can be of a child who has a name now.
- **They are two patients:** choose **Not a match**, and have the source with the
  wrong number correct it. The pair comes back only when a source changes a name,
  a birth date or another field the matcher compares. Without your answer it closes by itself once the
  source states another number in its place.

### May be twins

A pair of a newborn or a young child can agree on every field and still be two children.
**May be twins** then stands above the fields, in the side panel and on the page, with the
reason, what each record states of the birth, since when FerroPIX knows it, and the numbers
of each patient.

- **Do not link on the fields alone.** Ask the ward, or the source, which child each record
  is about. Most of these pairs are one child, and the few that are not look the same.
- **Two orders, or two numbers of one hospital:** ask the hospital whether it registered one
  child twice. If so, let it send the merge.
- **A number both patients carry** may be the mother's. The page shows the numbers of the
  sources' own records and of `authoritative` domains; for another number a record carries,
  look in its source.
- **A late "Baby girl" beside two children of one birth:** it can be of either, also of the one who has a name
  now. The page shows that she was "Baby girl" before, with the days her source said so, and shows no other
  earlier name of hers. Open **Other candidates** first: the record waits beside each child. When no pair
  leads to that child any more, the page says only that there is another child, and whether a death is
  reported for that child. Ask the source which child it is about. Link it to that one, and
  choose **Not a match** on the other pair. Choose **Defer** when nobody knows.

## Same patient?

A hospital's own number belongs to one patient. When a message gives it two of
another given name, another birth date and another national number, somebody corrected a registration, or a second patient was entered under the
number of the first. FerroPIX cannot tell which, so it keeps the message and asks you. A message that
the patient died waits when one of the three differs. Until you
answer, the number stays with the patient who had it.

A message under a national or insurance number waits in one case: the last day of the number was over and
was taken back, so it can be the next patient's. Then one difference in family name, first given name,
birth date or sex is enough, and a marriage waits as well. With **another patient** the number may have
passed on: ask the source to send the first patient with the last day, and then the other one.

### Whose number is this?

A message under a national or insurance number waits in one more case: another patient had the number
before, or it was removed once, and the message fits the patient who has it now without saying that it is
theirs. That is a child without a name, or a patient without a full birth date, whose source sends
no first day of the number. Nothing on the page then contradicts, so look in the source who was meant.

- **One patient:** what waits is stored for the patient who has the number. With a first day in it
  the next messages say whose they are by themselves.
- **Another patient:** the number goes to a new record, and what waits is stored there.
  The patient who had it keeps the old record, and the two wait for you as a pair. Results that were filed
  under the number meanwhile do not move: ask which came in since the day the question was asked. This
  answer cannot be undone.
- **Neither:** the number was mistyped, or the messages that wait are of more than one patient. They are
  deleted, and nothing of them is stored. The number stays with the patient who has it. Before you confirm, the page names what
  goes, a death first. The source is not told, so ask it to send each patient right. Who answered,
  when and why are kept. This answer cannot be undone.

**A death that waits stays until you answer.** An unchanged message, or a later one that says nothing of the
death, leaves it first in the list. So does one that says that the patient lives: the two can be about two
patients, such as twins, so both wait, and the page shows both. Ask the source before you answer. With
**one patient**, and where **another patient** stores what waits, the newest word holds: over HL7 v2 that is
the one whose event was recorded last (EVN-2), whichever arrived last. The page says beside each answer, and
once more before you confirm it, whether the death is stored. Where the patient is stored as living and did
die, have the source send the death again, as a new message, after your answer.

Until you answer, the source cannot remove the number, so what waits is not lost with it, and it is told
to ask you. The number shows the patient who has it, and later messages that fit either of
the two wait as well. The same message sent again after your answer asks nothing. One with something
new in it, such as the first day, asks once more. When the number passes on or is merged while the
question is open, the question stays, and **another patient** is the one answer left: what waits is deleted,
so ask the source to send it again.

### What the page shows

**Same patient?** (`/questions`) lists what waits: first the messages that report a death, then the
oldest. One that asks whose the number is says so in the list. The overview says how many there are and how many of them report a death. Open one to see
the patient who has the number beside each message that waits, with the name and the death that message
states and when it came. Two messages can be of two patients, so the page never joins them into one. It shows the
national numbers too, masked, and whether those are the same. The
page also shows what is linked to the number, when the messages came and what each brings: a death,
a correction of the name, birth date or sex, or an address. **Another national number is the best
sign of two patients,** such as twins, or a father and son with one name. It can also be a mistyped
number put right together with the spelling of the name: then the birth date is the same and the
names are nearly so, as with twins. A newborn who was registered under the mother's national number,
and a desk that fetches the official data with the number, change several of them at once too. Look in the source system, or ask the ward, before you answer. Give a reason and
choose:

- **One patient:** the messages are applied in the order they came in, all of them or none.
  Everything they state replaces what the number has: also the address, the contact and the
  national numbers, by which the record can join or leave others. A FHIR message is the whole
  patient, so what it leaves out goes. A death the number has stays. The number keeps its pseudonym,
  and other systems see the change at once. When the source has sent newer data since, nothing
  changes, and the console says so.
- **Another patient:** when the page asks [whose the number is](#whose-number-is-this), the number goes to a
  new record with what waits. On every other question the messages are deleted, and the person's first given name, birth date and national
  number stay as keyed digests where they differ from the first patient's. The source is refused when
  it sends any of them under this number again, with the request to use a number of their own. Tell the source as well, and ask
  which results were filed under the wrong number: FerroPIX does not move those.

**At night, when nobody answers:** the number shows the first patient. The second one is not found by
name, birth date or number. When the patient in the bed is the second one, do not use what the
number shows. One of two things helps without a steward:

- **it is another patient:** register them under a new number and send that. A national or insurance number cannot be
  given anew: register them under a number of the hospital alone, and answer the question in the morning;
- **it is the same patient with a correction:** send one change at a time: the national number, the name and the
  birth date each in a message of its own.

**Answer a death first.** It waits also when only the name, the birth date or the national number
differs. Until you answer, nobody who asks the index learns of it. The source can go on without
you: it sends the correction first, then the death. Over ITI-104 the question stays after the
correction, with the same person on both sides, until the death arrives again: "one patient" writes
it. The page
says so above both persons, with the day the message states. "Another patient" deletes it with the
messages, also when it was of the patient who has the number: then have the source send it again.

**After "one patient" a death that was kept stays** when the source sends the same message again, or
another one that says nothing of the death. It goes once the source says anew that the patient
lives. When the death is stored for a national number, of this record or of another one of the
patient, the page first asks you, with two other answers:

- **The patient lives:** the death goes from this number, and the rest of the message is stored.
  A death on another record of the patient stays there until its own source takes it back.
- **The patient died:** the message is deleted and the death stays. The same message does not ask
  again, and a later one that says so does.

A question can also end by itself: the source sends the corrections one at a time, or removes the
number. When the number is merged into another one, the question stays, and only "another patient"
is left: have the source send that person again.

**When the number passes on to another patient while a message waits,** the page says so, and only
"another patient" is left. What waited is deleted. When it is a marriage, a correction or a death of the
former patient, have the source send it again with the first and the last day they had the number
(`Patient.identifier.period`, CX-7 and CX-8). It is then stored for them, and the patient who has the
number now stays as they are.

**One person answers in both products.** Where FerroBRIDGE holds results for the same question, answer
here first, and there in the same words.

**"One patient" can be refused,** when a message that waits cannot be stored any more. The page says
so, and nothing was changed. Have the source send two messages: the new name with the birth date as
it was, and then the birth date. That answers the question. When the domain of the number was
retired, no message under it is taken any more.

**Read above both persons whether "one patient" can join another person.** Somebody else can have the
national number that the message states: most often the other person, with a record of their own from
another source. The page then says how many records they have, from which sources, and whether both have
a pseudonym. "One patient" can make both one person. With
[`matching.auto_link`](configuration.md) on, a record can also join on the name and the birth date
alone, and the page does not say that.

**When "one patient" joined two patients, undo the merge first and then the answer.** The undo of the answer
is refused as long as both are one person, and nothing is changed. The page leads to the person:

1. Go by the time. Was the latest merge in **History** made at the time of the answer, or when the number got
   the other patient? Then choose **Undo latest merge**, also when the dialog shows one name twice. Each
   patient has their own records and their own pseudonym again. When a later merge stands on top, undo
   that one first, and make it again afterwards.
2. When there is no such merge, or a record of the other patient is still there, [take that record
   out](#take-one-record-out): it joined by a number, after the answer.
3. Undo the answer at once. Until then the hospital's number still shows the other patient.

**Take out** does the same as step 1 when the latest merge brought that record alone.

"One patient" that gives the number back to a patient who was written over is refused in the same way while
the other person is still with them. The steps are the same, and then you answer again.

**Results can be in the wrong record: those stored between the answer and the undo of the merge.** The
histories of both persons give the two times. In that time both patients had one current pseudonym, that
of the person who was in the index first. FerroBRIDGE stores what comes in for either of them under it, and
FerroEHR shows the records of both as one patient's (both read in the code, of v0.0.50 and 6.0.0-rc21). Have the people who
look after those systems compare the two records over that time and move what is with the wrong person.
Until that is done, nobody uses either record alone.

**Undo** is under **Show**, **Answered**. After "one patient" the patient of before gets the number
back, as long as the source has changed nothing since. After that the undo is refused, and the source
has to send the right patient. What the source sent in the meantime about the patient of before is
stored as well, a death too, and its question ends. A death that states another name, birth date or
national number stays for you to answer. Systems are told of the change, but what they filed in between stays
where it is. After "another patient" the next message about that
person is asked again. When something changed since you opened the page, your answer is refused and
you read it again.

Three limits:

- after "another patient", a message with no given name and no birth date is written on the patient who has
  the number;
- after a [key rotation](configuration.md#the-store) FerroPIX no longer knows the digests, and asks once more;
- an erasure of the second person does not find what waits under the number of the first. Answer
  "another patient" first, which deletes it.

## Merge

A merge joins two persons when you know they are one, outside the queue.
On a person's page choose **Merge with…**, name the other person by the id
FerroPIX gave it, from a search or a pair, and choose which person to
keep. **Preview** shows, before anything is written:

- different numbers in a domain that gives a person one, first, since a merge
  over them is refused;
- both persons, the one you keep surviving, each with its name, birth date, sex
  and identifiers;
- the identifiers that move to the survivor;
- the pseudonyms that then resolve to the survivor, whose values never
  change ([Pseudonyms](../integrate/pseudonyms.md));
- the PMIR subscriptions that are told ([The PMIR Registry](../integrate/pmir-registry.md));
- the candidates between the two patients that close as linked.

**Merge** needs your reason. It merges the two persons the preview showed,
at the versions it read: a change of the form clears the preview, and a
person that changed in the meantime is refused with `409`, so you preview
again. When FerroPIX does not answer, the sheet says so; preview again to
see whether the merge was made.

## Undo a merge

A merge can be undone while it is the survivor's latest, so undos unwind
in order (the local unmerge policy PMIR 1.6.0 §2:3.93.4.1.3 admits). On
the survivor's page choose **Undo latest merge**, or **Undo this merge**
on that merge in its History tab. The dialog shows what the undo moves
back and needs your reason, or names the later merge to undo first.

After the undo each number leads to the person it belonged to before the
merge, also when a source sent the merge. The dialog names the numbers that
stay with the survivor because they arrived during the merge: FerroPIX does
not decide whose they are, so check each of them. Results that other systems
filed under the merged number during the merge are in the survivor's record
there, and FerroPIX does not move them.

A number that the merge itself gave the survivor, such as the BSN of the merged
patient, goes back with the undo, unless the source has listed it for the survivor
since. A patient of another source who joined the survivor by such a number
stays, so look at the numbers the dialog names and take apart what does not belong.

A source can also merge two numbers without a second person in FerroPIX: both
were one person already, or FerroPIX never had the merged number. Merges lists
such a merge with "No second person", and you undo it the same way. A number
FerroPIX already had stands on its own again. A number it knows from the merge
alone is removed, and the source's next message adds it as a new patient.

The person's History tab shows the merge and its undo, and the audit
trail lists both with their reasons ([Security](security-and-audit.md)).

## Take one record out

A record can belong to another patient than the person it is in, with no merge to
undo: it joined as it arrived, because it stated the same number, name and birth
date. When the latest merge brought that record alone, **Take out** undoes the merge. Open the person, choose **Records**, and **Take out** under the record that
does not belong. The dialog needs your reason.

The record gets a person of its own, and the subscribers are told of both.
Matching does not join the two again; a steward can, and so can a merge the
source sends ([What a steward keeps apart](matching.md#what-a-steward-keeps-apart)). Each of the two has a pseudonym of
their own, and you are asked [whose the results are](#whose-results). Tell the systems that filed results under the record's number, since FerroPIX does not
move those.

The person's only record cannot be taken out, and neither can the record of a
master identity, which its own source moves. Both persons' histories and the audit
trail name the decision.

### Whose results

While both patients were one person, results, allergies and medicines of either can have been filed
under their pseudonyms. **Take out** and **Undo latest merge** leave the current pseudonym with the
person the record leaves, so no record is emptied. An undo also gives each pseudonym that a patient had before the merge back
to them. When you take out the record that all the others joined by the latest merge, the current
pseudonym stays with that record. Each can hold data of the other patient until somebody answers. So the console
opens the question at once, with every patient it can be of. Do you know whose the results are? Choose
**Answer** there:

| Your answer | What is filed under that pseudonym |
|---|---|
| the patient who has it now | stays there |
| another patient | is shown at that patient, beside what they have. The one who had it gets a new, empty record |
| a mix, or nobody can tell | is shown at no patient, and the question closes. The record of the one who had it is empty until somebody has moved each document |
| cancel, when you cannot tell yet | stays where it is, and the question stays on the list |

Look at every document, and choose a patient only when all of them are theirs. Are only a few of
the other patient? Cancel, have those moved in the system that filed them, and then choose the first
patient. Keep "a mix" for what nobody can sort. The choice shows the
numbers of each patient, masked, which tell twins of one name and one birth date apart.

There can be more than one question: one for each pseudonym that was in use while the patients were
one. A former pseudonym can be of either when a record of each was in its person since it was made.
It stays with the patient the record left until you answer. Only one that was made while the records
of both were there is shown at no patient until then. You are not asked about a former pseudonym that
only the patient who stays had, though results of the other can stand under it. When a second record leaves the
same person before you answered, its patient joins the open question, and one answer is enough.

An open question stands under **Same patient?**, above the messages that wait. Show the
whole pseudonym in the list, which is logged with your reason, look in the record under it, and
answer the same day: until then results, allergies and medicines of one patient can stand in the
record of the other, or be missing where the list says that they are shown at no patient. The patient you name gets the pseudonym beside their
own. "A mix of both, or nobody can tell" closes the question: what is filed stays under that
pseudonym, at no patient, so documents can be missing from the record of each until somebody moves
each one to its patient in the system that filed it. When nobody can tell yet, cancel: the question
stays on the list and on the gauge. An answer that named the
wrong patient is a merge under **Merges**. Undo it there, and the question opens again for the right
answer. One answer makes no merge: that a pseudonym stays with the patient who has it. If that was
wrong, choose **Answered** under **Same patient?** and **Answer again** there.

**The questions at the top come first.** A source can correct the number that put its record into
a person. No steward is there to answer at once, so the record leaves and the first patient keeps the
pseudonym their record is read by: a doctor who opened an empty record would see no allergies and no
warning. Until you answer, results of the other patient can stand in that record. The list says for
whom the pseudonym was made when that was one of the two alone. That is a hint: look in the record,
since results of both were filed under it while they were one person. Only a message
that reports a death stands above such a question.

Answer an open question about a patient before you erase that patient: results of theirs can
stand under the pseudonym it asks about.

## Persons with two numbers

In some domains a person has one number: those whose `identifier_type` is `NI`,
`SS`, `JHN` or `HI`, whatever country they are from. A person that holds two
different numbers there is probably two patients. No match, link or merge a steward makes joins two such persons
([Hard conflicts](matching.md#hard-conflicts)). Three ways remain: a
source merges two of its own records, a source changes the number of a record
that is already linked, or the store holds the person from before v0.0.69.

The overview counts these persons under **Needs attention**, and **Persons**
lists them with the filter **Numbers**. The person's page names both numbers
first, masked, with the sources that state each one.

To repair it:

- **A merge joined two patients:** open **History**, and undo the merge. Undos
  unwind from the newest merge, as [above](#undo-a-merge).
- **One source has the wrong number:** ask it to send the record again with the
  right one, or with the wrong one marked as retired (`use` is `old`). The
  person leaves the list with that message.

## A number with too many holders

A number that more than five persons hold, children under five of one birth date and one
family name counted once, is one a source types when it does not
know the patient's own. It links nobody and queues no pair
([A shared number](matching.md#a-shared-number)). The overview names each such
number under **Needs attention**, masked, with how many persons hold it. Open it
to see them.

There is nothing to decide per person. Tell the sources to send those records
without the number, or with the patient's own. The number leaves the overview
within an hour after at most five persons hold it. Pairs that waited for a review
before the sixth person came stay in the queue.

## The merges

**Merges** (`/merges`) lists every merge, the newest first, with both
persons, the kind (a steward's, a source's, or the matcher's on a shared
identifier or on its score), who made it, when and whether it stands.
Filter by kind, maker and state, or type a merge id, a name or the start
of a person id: the typed text is posted. Each row's menu opens the merge,
the survivor or its history, and undoes the merge when it is the
survivor's latest.

A merge's page shows the retired person and the survivor, who decided it
and why, the pair it came from, and what it changed: the identifiers that
moved, the pseudonyms re-pointed, the sources told and the pairs it
closed.
