<!-- SPDX-FileCopyrightText: Cadasto B.V. -->
<!-- SPDX-License-Identifier: BUSL-1.1 -->

# The HL7 v2 face

FerroPIX answers the HL7 v2 PIX and PDQ transactions on one MLLP listener,
beside the FHIR face and on the same cross-reference: ITI-8 Patient
Identity Feed, ITI-9 PIX Query and ITI-21 Patient Demographics Query, as
the IHE ITI Technical Framework Volume 2 texts prescribe them. A v2 feed
and a FHIR feed of the same patient land in one person, and a v2 query and
a FHIR query answer the same cross-reference. The face reads messages with
FerroBRIDGE's HL7 v2 parser and MLLP codec, so the family has one parser.

Turn it on with `[hl7v2] enabled = true` and list every sender
([Configuration](../operate/configuration.md#hl7v2)):

```toml
[hl7v2]
enabled = true
listen = "0.0.0.0:2575"

[[hl7v2.senders]]
application = "ADT"
facility = "EAST"
domain = "urn:oid:2.999.1.1"

[[hl7v2.senders]]
application = "PORTAL"
facility = "NORTH"

[hl7v2.namespaces]
"urn:oid:2.999.1.1" = "HOSP"
```

## The listener

- **Framing:** MLLP Release 1, one message per frame. A frame that does not
  open with the start block, holds a start block inside it, runs past
  `frame_limit` or does not complete within `frame_timeout` is
  answered `AR` when its header can be read, and the connection closes. A
  connection idle past `idle_timeout` closes.
- **Connections:** at most `max_connections` (256 by default) are open at
  once; a connection accepted past it is closed and logged before any byte
  is read. A failed `accept` is logged and the listener goes on accepting.
- **Character sets:** MSH-18 names the set a message is read in; a message
  with an empty MSH-18 is read in `default_charset`. The answer is written
  in the set the message came in, by `ferrobridge-hl7v2`'s writer, and an
  RSP^K23 is checked against its structure before it leaves, so a response that does not conform is
  answered `AE` instead.
- **Senders:** each `[[hl7v2.senders]]` entry names a sending application
  (MSH-3) and facility (MSH-4), matched by namespace id or universal id.
  A message from a sender not listed is answered `AR` and not applied. A
  sender with a `domain` is that domain's one Patient Identity Source and
  may feed it; a sender without one may only query.
- **Assigning authorities:** a domain is the `system` of a FHIR identifier.
  An assigning authority with a universal id of type `ISO` names the domain
  `urn:oid:<oid>`, one of type `URI` names the domain by that URI, and a
  namespace id names the domain `[hl7v2.namespaces]` gives it. When a message
  sends both, the universal id with its type decides. An OID sent without the
  type `ISO` leaves it to the name, unless it is the OID of another domain:
  then the authority names no domain, and the number is not filed under
  either. Every
  identifier in an answer carries all three subcomponents; the namespace id
  is empty for a domain the configuration names none for. The map follows
  IHE ITI TF-2 Appendix Z.9.1, where an actor maps an HL7 v2 assigning
  authority to the URI of a FHIR `Identifier.system` by configuration and
  writes an OID as `urn:oid:`.
- **The drain:** on `SIGTERM` the listener stops accepting, finishes the
  messages it is answering within `[server] shutdown_timeout`, and closes.
  Readiness carries the `hl7v2_listener` indicator, down once the listener
  stops accepting.

No byte of a message reaches a log line: the server logs each message by
MSH-10, its type and the acknowledgment code.

## ITI-8, the identity feed

ADT^A01, A04, A05 and A08 add or revise a patient, and ADT^A40 merges the
MRG-1 identifier into the PID-3 identifier. The identifier fed is the PID-3
repetition in the sender's domain; a repetition with no assigning authority
takes the sender's domain. The other repetitions in domains FerroPIX holds,
a BSN among them, are carried as a FHIR feed carries them. A number of another
hospital or laboratory (a local domain) is kept, and finds the patient once the
source of that domain has fed it and the two records are linked.

An identifier that is not stored is named in the answer: the `AA` carries one ERR
of severity `W` for each, with its place and never its value. The patient cannot be
found by it. HL7 v2.5.1 §2.15.5.4 has the severity; ITI-8 has no rule for such an
identifier, so telling the sender is our own design.

The face reads PID as the `Patient` a FHIR Source would send for the same
patient (name, birth date, gender, address, telecom and the mother's maiden
name, through the HL7 v2-to-FHIR structure maps that FerroBRIDGE's
`ferrobridge-hl7v2` is built with, every table value translated on the
[terminology server](#the-terminology-server)) and applies it through the same feed
transaction as ITI-104, so the deterministic match and the merge are the same.
An A40 is the Resolve Duplicate message: the
subsumed record is replaced by the survivor, its person merged into the
survivor's. PID-3 lists the numbers of the patient who survives (ITI TF-2
§3.8.4.2.2.4), so a number the surviving record does not hold yet is added to it,
and the patient is found by it. The numbers of the merged patient, such as a BSN,
are added too, also when the message does not repeat them (§3.8.4.2.3). Nothing
else of the survivor changes; send an A08 for that.

- A second number where a person has one, such as a second BSN, is not added, and
  the `AA` says so. For a number of the merged patient, one that another source
  gave the survivor counts too. Of two such numbers in one PID-3 neither is added, since
  nothing tells which is the patient's.
- A list of numbers in a newer message replaces the added ones. When an A08 of the
  survivor leaves one out, the `AA` says that this record no longer holds it.
- The undo of a merge takes back the numbers that merge added. A number another
  merge added too stays, and so does one the source has listed itself since.
- FerroPIX before this rule added no number of a merged patient. For such a merge,
  send an A08 of the survivor with all numbers.

### What a message changes

An ITI-104 revision states the whole patient; only a death it leaves out
[stays](pixm-manager.md#a-death-that-a-revision-leaves-out). An ITI-8 message states what
changed, as HL7 v2.4 §2.7 has it:

| In PID | What happens |
|---|---|
| a field left empty | what this source said before stays |
| a field that holds `""` | the value is deleted |
| a field with a value | the value replaces the one before it, a list as a whole |
| a field with a value FerroPIX cannot read | what this source said before stays, and the `AA` names the field |

So an A08 without PID-7, PID-8, PID-29 and PID-30 leaves the birth date, the sex
and the death as they were. Only what the same source said of the same identifier
is kept, never what another source said.

- **The death after a removal:** when the number of a patient who died was removed, a message that
  says nothing of the death keeps it, and the `AA` has a warning at `PID^1^30`. Does the patient live?
  Send PID-30 `N`.
- **The death:** PID-30 `N` ends a death, also one with a time. A death that another
  source states stays, and the `AA` has no warning of it
  ([A death that another source states](pixm-manager.md#a-death-that-another-source-states)). PID-30 `Y` keeps
  the time sent before. A PID-29 with a time and no time zone is kept as its day.
- **A code that is not read:** each field is judged by itself. `""` in PID-29 deletes
  the time of a death also when PID-30 is not read, and PID-24 `Y` marks a twin also
  when PID-25 is no number. Two twins marked so wait for a data steward,
  and a shared number does not join them. PID-25 `1` beside PID-24 `N` is a single child:
  the order is not kept, and the `AA` has no warning.
- **A sex or a birth order that is not read** is not taken for none. Where nothing
  was known, the record keeps that there was a value, and a newborn's record waits for a
  data steward instead of joining another one
  ([Hard conflicts](../operate/matching.md#hard-conflicts)). An empty field does not end
  this. Send a value that can be read, or `""` when you know none.
- **A birth order that corrects another** and is not read ends the one before it: the
  patient is then one of several, of whom the order is not known.
  A single birth sent before does not stay, since the new value may correct it.
- **The order:** EVN-2 orders the messages of a source. An older message that
  arrives after a newer one gives only the fields no newer message stated, so a
  late death still arrives and an old name takes no new one away. A late death that states another
  first given name, birth date or national number than the patient now has is
  [not written](../operate/matching.md#the-number-a-record-is-fed-under). A message
  without an EVN-2 to the minute, or with one more than a day ahead, counts as the
  newest. Write the times of one source alike, all with a time zone or all without.
- **The first and the last day of the number you feed** have an order of their own. An older
  message does not change the ones held, and one without CX-7 and CX-8 leaves them as they are.
  So a last day that arrives after a newer message without days still counts. When the days held
  have no time, as those of an ITI-104 request, FerroPIX does not know which are the later ones:
  the late message changes nothing, and its answer has a warning. Send the days again with a new
  EVN-2. EVN-6 and MSH-7 are not looked at: they say when the event happened and when the message was written, and EVN-2
  when the change was entered.
- **After an ITI-104 revision** or an undone merge, the messages count as they
  arrive.

HL7 has no rule for a late message, and none for how long a value stays: both are
our own design.

### Values lost before v0.0.72

FerroPIX up to v0.0.71 stored each add or revise as the whole patient. An upgrade
gives nothing back by itself. Two kinds of values may be missing:

- **A value a later message left out,** since v0.0.4. The older versions still
  hold it, so this query on the database lists the patients, each with the source
  that said it. It names no patient by a number and writes nothing:

  ```sql
  SELECT l.person_id, d.name AS source, k.lost
  FROM pix.source_record r
  JOIN pix.identifier_domain d ON d.id = r.domain_id
  JOIN pix.link l ON l.record_id = r.id AND upper_inf(l.valid)
  JOIN pix.source_record_version h ON h.record_id = r.id AND h.version = r.head_version
  CROSS JOIN (VALUES ('death', ARRAY['deceasedDateTime', 'deceasedBoolean']),
                     ('birth date', ARRAY['birthDate']),
                     ('sex', ARRAY['gender'])) AS k (lost, members)
  WHERE r.active AND r.removed_at IS NULL AND h.channel = 'v2'
    AND NOT h.demographics ?| k.members
    AND EXISTS (SELECT 1 FROM pix.source_record_version p
                WHERE p.record_id = r.id AND p.channel = 'v2'
                  AND p.demographics ?| k.members
                  AND NOT p.demographics @> '{"deceasedBoolean": false}')
  ORDER BY k.lost, l.person_id
  ```

  A value the source deleted with `""` since the upgrade is listed too.
- **A death at a time without a time zone.** From v0.0.22 to v0.0.71 such a PID-29
  was left out, and PID-30 beside it. Before v0.0.22 no death was read from an
  HL7 v2 message at all. FerroPIX kept no trace of either, so no query finds them.
  Ask the source for its list of deceased patients.

For both, let the source send an A08 with the value for each of these patients.
Open a patient in the console by its `person_id`.

The acknowledgment is in original mode, the one IHE prescribes here (ITI TF-2 §C.2.3),
also when MSH-15 or MSH-16 asks for another:

| Answer | When |
|---|---|
| `AA` | The message is applied. |
| `AA`, ERR `PID^1^3^n^4` code `204`, `W` | The assigning authority of repetition `n` names no domain in use here, or its name and its OID name two. Add the domain or correct the authority, then send the message with a new MSH-10. |
| `AA`, ERR `PID^1^3^n` code `0`, `W` | Repetition `n` is a further number of the sender's own domain. A message feeds the first one alone, so the patient is not found by this one unless it was fed or merged on its own. |
| `AA`, ERR `PID^1^3^n` code `0`, `W` | The number you feed the patient under was another patient's before: this message began a new patient, and a steward sees the two. If it is one person, [this is how to send it](../operate/matching.md#the-number-a-record-is-fed-under). |
| `AE`, ERR `PID^1^3^1^1` code `207` | The number you feed the patient under is or was another patient's, and the message does not say whose it is, states another given name and another birth date, names a nameless child with another sex, reports the death of a living patient who differs in given name, birth date or national number, comes before the first day, or merges two who differ. Nothing is stored, and ERR-8 says what to send ([each case](../operate/matching.md#a-message-that-is-refused)). |
| `AA`, ERR `PID^1^3^1^1` code `207`, `W`, "not yet in the index, kept for a data steward" | **Not done yet.** The number is one of the sender's own and belongs to a patient who differs in two of the given name, the birth date and the national number, or the message says that the patient died and one of the three differs. The message is kept and a data steward says whether both are one patient ([Same patient?](../operate/steward-guide.md#same-patient)). Do not send it again. Another patient: send them under a number of their own. The same patient, and it cannot wait: send one change at a time, a death last. It is also the answer under a national or insurance number whose last day was over and was taken back, when the patient differs in name, birth date or sex: ERR-8 then says what to send. And it is the answer under such a number that another patient had before or that was removed once, when the message fits the patient who has it but does not say that it is theirs: it is stored after the data steward's answer. |
| `AA`, ERR `PID^1^3^n^8` code `0`, `W` | The last valid day of repetition `n` is over. It is not stored, and when it is the number you feed the patient under, the patient stays and is not found by it. |
| `AA`, ERR `PID^1^3^n` code `0`, `W` | A message with a later EVN-2 stated other valid days of the number you feed the patient under. Those stand. To change them, send them with a new EVN-2. |
| `AA`, ERR `PID^1^3^n` code `0`, `W`, "which days are the later ones is not known" | The valid days are not stored: others are held, and a message with a later EVN-2 without days came in between. Look the patient up, and resend only when the number really ends, with a new EVN-2. |
| `AA`, ERR `PID^1^3^n^8` code `0`, `W`, "it is before the first valid day held" | The last valid day is that of the period before, such as an old card. The days held stand, and the patient is still found by the number. When the first day held is wrong, send the right one alone, and then the last day. |
| `AA`, ERR `PID^1^3^n^8` code `0`, `W` | The last valid day sent before is taken away: this message has none, and its EVN-2 does not say that it is the later one. Expected when you take it away on purpose. If the number does end, send the last day again. |
| `AA`, ERR `PID^1^3^n^7` code `0`, `W` | Only for a merge: the first valid day of repetition `n` has not begun, and the surviving patient does not get the number. Send an A08 of that patient with it. |
| `AA`, ERR `PID^1^3^n^7` or `PID^1^3^n^8` code `102`, `W` | The first or the last valid day of repetition `n` is no date. The number is stored as one without that limit. Send `YYYYMMDD`. |
| `AA`, ERR `PID^1^5` or `PID^1^7` code `0`, `W` | The first given name or the birth year is another one than the record had, or none any more, or the birth date changed together with the given or the family name. It is stored. If the message is about another person, it was written over the one who had the number: [this is what to do](../operate/matching.md#a-message-that-is-refused). |
| `AA`, ERR `PID^1^8` code `103`, `W` | The terminology server does not translate the sex. What the source said of it before stays. If it said none, the record joins no other that states a sex. Send a code of table 0001. |
| `AA`, ERR `PID^1^30` or `PID^1^24` code `103`, `W` | The field does not read as yes or no: what the source said of the death or the multiple birth before stays, except a single birth. After a PID-24 like this, a newborn's record not known as one of a multiple birth may wait for a data steward. Send `Y` or `N`, or `""` when you do not know; an empty field does not end it. |
| `AA`, ERR `PID^1^25` code `102`, `W` | The birth order is no number from 1 and is not stored. PID-24 is read without it, and an order sent before goes. A newborn's record may wait for a data steward. Send the order, or `""` when you do not know; an empty field does not end it. |
| `AA`, ERR `PID^1^2`, `4`, `19` or `20` code `0`, `W` | The field holds a number PID-3 does not. It is not stored: send it in PID-3 with its assigning authority. |
| `AA`, ERR `PID^1^21` code `0`, `W` | The mother's identifier is not stored. |
| `AA` to an A40, ERR `PID^1^3^n` code `0`, `W` | The surviving patient has another number of that domain, PID-3 has two of it, or a newer message stated the list. Send the list in an A08 of that patient. |
| `AA` to an A40, ERR `MRG^1^1` code `0`, `W` | A number the merged patient had is not given to the surviving record, for one of the same reasons. |
| `AA` to an A08, ERR `PID^1^3` code `0`, `W` | PID-3 leaves out a number a merge gave the patient, so this record no longer holds it. If it is the patient's, send an A08 with it. |
| `AA` to an A40, ERR `MRG^1^1^n` code `0`, `W` | Repetition `n` of MRG-1 is not merged: a merge takes the first. Send an A40 for each other one. |
| `AE`, ERR `PID^2^3` or `MRG^2^1` code `100` | An A40 holds more than one pair of patients, and nothing of it is applied. Send one A40 for each pair (ITI TF-2 §3.8.4.2.2). |
| `AE`, ERR `PID^1^3^1^4` code `204` | PID-3 carries no identifier in the sender's domain. |
| `AE`, ERR code `101` | PID-3 or MRG-1 is missing. |
| `AE`, ERR `MRG^1^1^1^4` code `204` | MRG-1 is not in the sender's domain. |
| `AE`, ERR `PID^1^7` code `102` | PID-7 is no date. |
| `AE`, ERR `PID^1^29` code `102` | PID-29 is no date. |
| `AE`, ERR code `204` | An A40 names a survivor FerroPIX does not hold. |
| `AE`, ERR `PID^1^3^1^1` code `207`, "a data steward said that this is another patient" | Send that patient under a number of their own. When the number passed on to them, send first the one who has it with the last day in CX-8. If it is the same patient after all, ask the data steward. |
| `AE`, ERR `PID^1^3^1^1` code `207`, "the record of this identifier was erased" | The hospital had the record of this number erased. Find out first whether the number is in use: the patient is in care again, or the number was given to somebody else. Then send that patient under a new number, since this one is refused each time. Take a message out of your queue only when it is about the erased patient. |
| `AR`, ERR code `200` | Any other message type or trigger event. |
| `AR`, ERR `MSH^1^12` code `203` | MSH-12 names a version FerroPIX has no tables of. It reads 2.3, 2.3.1, 2.4, 2.5, 2.5.1, 2.6, 2.7, 2.7.1, 2.8, 2.8.1, 2.8.2 and later. |
| `AR`, ERR code `207` | The store, the audit spool or the terminology server cannot take the message; send it again. |

**An ERR beside an `AA` is no refusal.** The message is applied. An interface engine
that takes any ERR for a refusal may stop its queue or send the message again, for
example for each patient with an insurer's number FerroPIX has no domain for, or with
a number in PID-2, PID-4, PID-19, PID-20 or PID-21. Let it
read MSA-1, or ERR-4: `W` is a warning and `E` an error. Or add the domain.

**ERR-5 has the code of a refusal of ITI-8,** such as `another-patient^^99PIX`: the same one that
ITI-104 gives, with `99PIX` as the coding system
([the codes](pixm-manager.md#the-code-of-a-refusal)). A message that is kept for a data steward has
`kept-for-data-steward^^99PIX` there, beside its `AA`. ERR-5 is empty in an ERR for another
reason, such as a missing field, and in the answer to a message that is sent again with the same
MSH-10. Let the engine read the code: the text of ERR-8 can change between releases.

### When a message is refused

An `AE` does not pass by itself. The same message gets an `AE` each time, so an
interface engine that repeats it until it gets an `AA` stands still at one patient, and the
messages of all others wait behind it. Set the engine up like this:

- **At an `AE`:** put the message aside, go on with the next one, and show the message to a
  person with its ERR. That person corrects it and sends it with a new MSH-10. With the old
  MSH-10 it stays refused, also when the cause is gone.
- **At an `AR`:** wait and send the same message again. The server could not take it, and
  the next one would meet the same. Codes `200` and `203` are the exception: treat them as
  an `AE`.

The messages after it can go first. Keep EVN-2 in the corrected message, so it takes nothing
newer away ([the order](#what-a-message-changes)). When an A40 is refused, correct it before
you send the next A40 of either number.

### A message sent again

A message sent again with the same MSH-10 from the same sender is
acknowledged with the code it got the first time and is not applied again.
When something was left out the first time, the answer says so again, by one ERR
of severity `W`.
The server keeps the receipt of each message for 30 days, so a resend
within 30 days is recognised; an older MSH-10 sent again is a new message.

## The terminology server

The face maps PID to a `Patient`, and a `Patient` back into the PID of an
ITI-21 answer, through the structure maps of the HL7 v2-to-FHIR 1.0.0 guide
(`hl7.fhir.uv.v2mappings`) with FerroBRIDGE's corrections, which
`ferrobridge-hl7v2` is built with. A table value (PID-8 by table 0001, PID-24
and PID-30 by table 0136, the
name type by 0200, the address type by 0190, the telecommunication use and
equipment type by 0201 and 0202) is a code of a terminology, so the face
translates each one by `ConceptMap/$translate` on the FHIR R4 terminology
server `[terminology]` names, and holds no copy of a table. A message's
translations go in one FHIR `batch` request, so the server must accept a
`batch` Bundle at its base. FerroTERM is the family's terminology server.

With FerroTERM 0.8.6 or later, name two directories in its
`terminology.code_systems`:

```toml,ferroterm
[terminology]
code_systems = [
  "/usr/share/ferroterm/hl7v2",
  "/srv/ferrobridge-hl7v2-values",
]
```

- **`/usr/share/ferroterm/hl7v2`** is in FerroTERM's image. It holds HL7's version 2
  tables, the guide's maps of them and FerroBRIDGE's two corrections for table 0202.
- **The second** is FerroBRIDGE's value package, `terminology/hl7v2-values/` of its
  release v0.0.44 or later. It holds the five maps from FHIR to version 2, which only the
  answers to a demographics query (ITI-21) need.

Load three FHIR packages into any other terminology server, or an older FerroTERM: HL7
Terminology (`hl7.terminology`, which holds the v2 tables' code systems and the value sets
the table maps name), the guide's package `hl7.fhir.uv.v2mappings` 1.0.0 (both from the
FHIR package registry), and the value package of FerroBRIDGE v0.0.43, the last release
that holds all seven maps. FerroPIX {{version:ferropix}} asks for them through
`ferrobridge-hl7v2` {{dep:ferrobridge-hl7v2}}.

Then point FerroPIX's [`[terminology.endpoint]`](../operate/configuration.md#terminology)
`url` at the server's R4 base. The server refuses to start with the HL7
v2 face on and no terminology server. A call the terminology server refuses
or does not answer is answered `AR`, never mapped without the value, so
the sender sends the message again; a code its map translates to nothing
is left out of the `Patient`.

The guide writes the system of a PID-3 identifier from its assigning
authority (CX-4). An authority whose universal id is an ISO OID or a UUID
names the system itself. With a name beside it, the server is asked for both,
and the registered system is taken when it holds both for one. Any other
authority is searched on the same server
as an identifier `NamingSystem`, `NamingSystem?kind=identifier&value=<authority>`,
and the `uri` unique id of the one `NamingSystem` that holds the authority as
a unique id becomes the system. Register one such `NamingSystem` for each
assigning authority your senders use. An authority the server registers
none for, or more than one for, leaves that identifier's system unwritten;
a search the server refuses is answered `AR`. The answer for an authority is
held for 10 minutes across messages, so a steady feed searches once per
authority in that period and a registration changed on the server is in
force within it; a refused search is never held.

## ITI-9, the PIX query

**A query by a number, here and in ITI-21, can find its former holder** for up to 26 hours
around its last day, and without a limit when another Source states the number without an
end. Compare the name and the birth date
([why, and how the operator ends it](pixm-manager.md#a-number-that-passes-to-another-patient)).

QBP^Q23 names one identifier in QPD-3 and, in QPD-4, the domains whose
identifiers it wants. The answer, RSP^K23, holds what ITI-83 answers for the
same identifier: one PID whose PID-3 lists every identifier of the person
except the one asked, filtered to the QPD-4 domains, with a pseudo-name in
PID-5. A merged identifier answers the survivor's identifiers and a removed
one is not found, as on the FHIR face.

| MSA-1, QAK-2 | When |
|---|---|
| `AA`, `OK` | Identifiers are found. |
| `AA`, `NF` | The person holds no identifier in the requested domains. |
| `AE`, `AE`, ERR `QPD^1^3^1^1` code `204` | The identifier is not known. |
| `AE`, `AE`, ERR `QPD^1^3^1^4` code `204` | The identifier's domain is not known. |
| `AE`, `AE`, ERR `QPD^1^4^n` code `204` | The domain of QPD-4 repetition `n` is not known. |

## ITI-21, the demographics query

QBP^Q22 names its criteria as QPD-3 parameters and the domains whose
identifiers it wants in QPD-8. Each parameter is searched as its ITI-78
parameter, so the persons found are the ones a PDQm search finds:

| QPD-3 field | ITI-78 parameter |
|---|---|
| `@PID.3.1` with `@PID.3.4` | `identifier` |
| `@PID.5.1.1` | `family` |
| `@PID.5.2` | `given` |
| `@PID.6.1.1` | `mothersMaidenName` |
| `@PID.7` | `birthdate` |
| `@PID.8` | `gender` |
| `@PID.11.1` to `@PID.11.6` | `address`, `address-city`, `address-state`, `address-postalcode`, `address-country` |
| `@PID.13.1` | `telecom` |
| `@PID.18.1` with `@PID.18.4` | `identifier` |

The answer, RSP^K22, holds one PID per person with its identifiers and
demographics, written back through the same maps and checked against
RSP_K21 as IHE ITI TF-2 Table 3.21-6 constrains it (QRI optional): an
answer that does not conform, such as a PID with no name, is answered `AE`.
A QPD-8 domain FerroPIX does not know answers `AE` with an ERR at
`QPD^1^8^n`, and a field FerroPIX does not search on answers `AE`. When
the terminology server does not translate, the query is answered `AR`.

RCP-2 (`2^RD`) asks for increments of that many records. An answer that
holds fewer than match ends with a DSC whose pointer you send back in a DSC
segment for the next increment. A pointer lives ten minutes, is used once,
and is given up by QCN^J01; a pointer unknown or past its lifetime answers
`AE` with an ERR at `DSC^1^1`.

## ITI-22, the demographics and visit query

FerroPIX keeps no visit data, so it does not answer ITI-22 (QBP^ZV1): the
transaction returns a PV1 segment for every patient and searches visit
fields. A QBP^ZV1 is acknowledged `AR` with ERR code `200`. Query with
ITI-21, which searches the same demographics.

## Audit

Every message writes its audit record before the answer leaves: the Patient
Record event of ITI-8 (`C`, `U`, and for an A40 `U` for the survivor and `D`
for the subsumed identifier) and the Query event of ITI-9 and ITI-21 with
the whole query message, each with the sender as its source at the
connection's own network address
([Security](../operate/security-and-audit.md)). An audit spool
without room refuses the message with `AR`.

## ITI-10, the PIX update notification

After every change to the cross-reference (a feed that creates or links a
record, a merge, a revert, a removal), FerroPIX notifies each consumer
`[[hl7v2.consumers]]` names whose domains of interest the changed patient
holds an identifier in; a consumer with no `domains` is interested in every
domain. Each notification is an ADT^A31 in HL7 v2.5: MSH-9
`ADT^A31^ADT_A05`, an EVN, one PID whose PID-3 lists the patient's
identifiers in the consumer's domains with all three subcomponents of each
assigning authority and whose PID-5 is a single space, and a PV1 with
PV1-2 `N` (ITI TF-2 3.10.4.1.2), checked against the 2.5 `ADT_A05`
structure when it is written. A merge sends the survivor's identifiers;
a patient whose last record was removed holds none, so it sends nothing.

The notification is written to the outbox in the transaction that made the
change, and the outbox sender delivers each consumer's notifications in
order, one at a time, over MLLP. An acknowledgment `AA` whose MSA-2 names
the notification is a delivery; another code, a reply to another message,
a refused connection or a timeout is retried with a doubling wait, up to
`hl7v2.notification.max_backoff`, until the consumer takes it. The later ones
wait behind it. An administrator sees who is behind with
`GET /operator/deliveries` and can pass over a notification a consumer refuses
for good ([The operator API](../operate/operator-api.md)). When you
rename a consumer or take it out of `[[hl7v2.consumers]]`, the notifications already
written for it wait under the old name and `GET /operator/deliveries` lists it. Give
the name back to have them delivered, or pass over them one at a time if the
consumer is gone for good. Each notification that reaches the consumer writes the
Manager's audit record of ITI TF-2 3.10.5.1.1: a Patient Record read with
the consumer as the destination, a patient per identifier of PID-3 and
MSH-10 as a detail. The dependency report shows each consumer's latest
outcome ([Operations](../operate/operations.md)).
