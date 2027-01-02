<!-- SPDX-FileCopyrightText: Cadasto B.V. -->
<!-- SPDX-License-Identifier: BUSL-1.1 -->

# Upgrading the server

**Audience:** operators who move a running FerroPIX to a newer release.

Only the newest release is supported
([Releases, upgrades and support](releases.md#support)), so plan to follow
each release. [What FerroPIX stores](deployment.md#what-ferropix-stores)
lists the state an upgrade carries across.

## Before the upgrade

1. **Read the changelog** for every version you skip. A change that asks
   something of you, such as a configuration key renamed or removed, says
   what to change ([Changelog](../changelog.md)).
2. **Check the configuration with the new binary.** Run `ferropix config
   check` of the new release over your configuration
   ([Commands](configuration.md#commands)). A key a release
   renamed or removed is refused by name in that one release, and as an
   unknown key from the next release on, so upgrade one release at a time
   when you skip several, or read each skipped section's Removed entries.
3. **Back up the store** with the command of
   [Back up and restore](backup.md#back-up), and keep the file
   `db.data_key_file` names in your secret store: the identifiers in the
   dump open only with that key. The migrations only move forward, so the backup is
   your way back.

## The rollout

- **Migrations.** `serve` applies the pending migrations of its release
  when it starts, under the migrator's advisory lock, so servers that start
  together apply each file once
  ([The store](configuration.md#the-store)). With `db.migrate = false`, run
  `ferropix db migrate` of the new release first, as the role that may
  create in the schema, then start the new servers; a server that does not
  migrate refuses to start while a migration of its release is missing.
- **Scoring fields.** When a release changes how the matcher normalises a
  field, the same step rewrites the stored scoring fields and blocking keys
  of every record, a thousand at a time, before the server takes traffic.
  A large store takes longer to start on such a release. Stop every server of the
  older release first: it cannot read the rewritten fields. v0.0.74, v0.0.76
  and v0.0.82 are such releases. In v0.0.82 the step took 35 to 44
  seconds for 300,000 records on a build runner, which is about 2.5 minutes for each million. Feeds
  are refused meanwhile, so have your sources queue their messages. Servers that start together share the
  work. A server of the older release that still runs then refuses feeds and matches,
  and a record it writes stops the new one until its next start. On Kubernetes scale
  the Deployment to 0 before `helm upgrade`. The chart runs this step in an init
  container, which no probe watches, so a long rewrite is never cut short.
- **The images.** With the chart, `helm upgrade` to the chart version of the
  release ([The Helm chart](helm-chart.md)); with compose, download the
  release's `compose.yaml` or set `FERROPIX_VERSION`. Upgrade the console to
  the same release: it reads the operator documents of its own release.
- **The audit spool** keeps its records across the restart, and the new
  server delivers them. Stop the old server with `SIGTERM`, so the requests
  in flight finish within `server.shutdown_timeout`.

## Numbers that end or pass on, from v0.0.77

This concerns you when a source sends the last day of a number in an `authoritative`
domain (`Patient.identifier.period.end` or CX-8), or when such a number is given to another
patient.

**A last day that was sent once now stands** until a message states another period. Up to
v0.0.76 the next message without a period took it away. From the day after it:

- the number no longer finds the patient;
- a message without a period that changes the family name, the first given name, the birth
  date or the sex begins a second patient. The source gets a warning, and the two wait for a
  steward.

Many insurance numbers end on 31 December. A source that sends the expiry date of a card at
the admission and leaves it out afterwards has set such a last day.

**Before the upgrade, list the numbers that end within a month or have ended.** The query
reads a store of v0.0.76, names no number and writes nothing. An older release kept no last
day, so there it does not run:

```sql
SELECT l.person_id, d.name AS source, r.own_period AS period, r.own_doubt_at AS ends
FROM pix.source_record r
JOIN pix.identifier_domain d ON d.id = r.domain_id AND d.kind = 'authoritative'
LEFT JOIN pix.link l ON l.record_id = r.id AND upper_inf(l.valid)
WHERE r.active AND r.removed_at IS NULL AND r.former = 0
  AND r.own_doubt_at < now() + interval '1 month'
ORDER BY r.own_doubt_at
```

**Is a last day no real end?** Have the source send that patient unchanged with the first day
of the number and no last day: `Patient.identifier.period` with `start` alone, or CX-7 filled
and CX-8 empty, over HL7 v2 with a new EVN-2. From v0.0.78 the answer can have a warning that the
last day is taken away. It is expected here: do not send the last day again. Then run the query
again: the patient is no longer in it. Have the source
leave out the expiry date of a card, or the next message sets it again.

**A number that was given to another patient before the upgrade is not protected.** When the
second patient was written over the first, or was sent after the first was removed, the store
holds one record, and does not know that two patients had the number. A late message about
the first one can still be written over the second, and a removal that is sent again removes
the second.

**Find the patients this can have happened to.** Three places show it, and none is a proof: a
corrected name and a newborn who got a name are there too. Compare each with the source.

- The audit records whose `outcomeDesc` names the given name or the birth year, written since
  v0.0.76 ([The audit trail](audit-trail.md)).
- The records in which the first given name or the birth year changed, from any release:

```sql
SELECT l.person_id, d.name AS source, v.version, v.received_at, c.changed
FROM pix.source_record r
JOIN pix.identifier_domain d ON d.id = r.domain_id AND d.kind = 'authoritative'
JOIN pix.source_record_version v ON v.record_id = r.id
JOIN pix.source_record_version p ON p.record_id = r.id AND p.version = v.version - 1
LEFT JOIN pix.link l ON l.record_id = r.id AND upper_inf(l.valid)
CROSS JOIN LATERAL (VALUES
  ('given name', v.demographics #>> '{name,0,given,0}', p.demographics #>> '{name,0,given,0}'),
  ('birth year', left(v.demographics ->> 'birthDate', 4), left(p.demographics ->> 'birthDate', 4))
) AS c (changed, new_value, old_value)
WHERE c.new_value <> c.old_value
ORDER BY v.received_at DESC, l.person_id
```

- The records that were removed and then sent again:

```sql
SELECT l.person_id, d.name AS source, max(a.at) AS removed_at
FROM pix.steward_action a
JOIN pix.source_record r ON r.id = a.record_id
JOIN pix.identifier_domain d ON d.id = r.domain_id AND d.kind = 'authoritative'
LEFT JOIN pix.link l ON l.record_id = r.id AND upper_inf(l.valid)
WHERE a.kind = 'remove'
  AND EXISTS (SELECT 1 FROM pix.steward_action f
              WHERE f.record_id = a.record_id AND f.kind = 'feed' AND f.at > a.at)
GROUP BY l.person_id, d.name
ORDER BY removed_at DESC
```

A death or an address that an older HL7 v2 message filled in on the wrong patient is in none
of them. Open a patient in the console by its `person_id`.

**Put a patient right** by having the source send the patient who has the number now again.
Then let a steward look at what that patient is linked to. The patient who was written over
gets no record back by this: have them sent under a number that is theirs now.

## Numbers that were removed or passed on, from v0.0.78

**Under the numbers a hospital gives itself, those of a `local` domain, a message about another
person is still written over the patient who has the number, until v0.0.79**
([#1428](https://github.com/FerroHEALTH/FerroPIX/issues/1428)). Nothing is refused there. The source
gets a warning at `Patient.name` or `Patient.birthDate`, or at PID-5 or PID-7, which says that the
given name, the birth date, or the family name and the birth date were changed and asks whether it
is another patient ([when it is sent](matching.md#a-message-that-is-refused)).

- Have somebody read these warnings and compare each patient with the source.
- Never give a used number to another person.
- If it happened, send the patient who had the number again, and the other one under a number of
  their own. Then let a steward look at what both are linked to, and look in the systems that asked
  FerroPIX in between: what they stored for the second person can be in the record of the first.

The rest concerns the numbers of an `authoritative` domain. A source sees more messages refused
than under v0.0.77, each with `422` or `AE` and a text that says what to send:

- **another given name and another birth date in one message,** also within one birth year.
  Up to v0.0.77 only another birth year was refused. Send the two corrections in two
  messages: the new name first, then the new birth date;
- **a name for a nameless child, one sent with the use `temp` or `anonymous`, with another sex,**
  also on the same birth date, or with a birth date more than 7 days from the one held. Up to
  v0.0.77 any birth date of the same year and any sex were stored, and none of another year.
  Now a birth date at most 7 days away is stored, also across New Year
  ([how it is read](matching.md#a-message-that-is-refused));
- **a change of a patient whose number was removed once** and who was sent again. Send the
  patient unchanged with the first day of the number, then the change with that same day;
- **a change of a patient whose number another patient had before,** when the message states
  a first day and FerroPIX holds none of this patient. Under such a number a last day alone,
  such as 31 December for everybody of one insurer, no longer says who the patient is. The same
  two messages put it right.

A source that sends no periods has to send the first day in these two messages. A marriage is
such a change as well.

**Many numbers end on 31 December** ([the section above](#numbers-that-end-or-pass-on-from-v0077)).
From 1 January, under a number whose last day is over:

- a patient sent unchanged stays one patient, with a new period, with the old one or with none.
  One without a full birth date or a given name does so only with the period sent before. A
  message with a last day alone that another patient of that number had too is of the one it alone
  agrees with. Otherwise it is refused: send a period with a first day;
- a change that states the period sent before stays with the patient. When that was a last day
  alone, such as the expiry date of a card, this holds only for a number that nobody else had
  and that was never removed;
- **any other change begins a second patient, with a new period as well as without one,** and
  the two wait for a steward: a marriage, a corrected birth date, a baby who gets a name.

To keep one patient, have the source send the patient unchanged with the new period first, then
the change. This does not keep a patient without a full birth date or a given name. Send the new
period of such a patient before the last day is over, or send both periods in one message, the
old one with its first day.

**A number listed twice in one message, with its old and its new period, needs the first day of
the old one.** With the old last day alone v0.0.77 kept one patient. Now a change in such a
message begins a second one.

**List the numbers another patient had before and of which no first day is held.** Their next
correction is refused. The query reads a store of v0.0.77 or later and names no number. Have
the source send each of these patients unchanged with the first day of the number:

```sql
SELECT l.person_id, d.name AS source, r.own_period AS period
FROM pix.source_record r
JOIN pix.identifier_domain d ON d.id = r.domain_id AND d.kind = 'authoritative'
LEFT JOIN pix.link l ON l.record_id = r.id AND upper_inf(l.valid)
WHERE r.active AND r.removed_at IS NULL AND r.former = 0 AND r.reissued
  AND coalesce(split_part(r.own_period, '/', 1), '') = ''
ORDER BY d.name, l.person_id
```

Nothing is stored of a refused message, so have somebody read the refusals in the first days.

**A number that was removed before the upgrade counts as removed once,** as far as the store still
holds the record of the removal. So a change of a patient who was sent again after a removal is
refused from the first day. The last query of
[the section above](#numbers-that-end-or-pass-on-from-v0077) lists these numbers. Have the
source send each of these patients unchanged with the first day of the number.

**The first and the last day of a number have an order of their own over HL7 v2.** EVN-2 says
which of two messages is older. An older message with the first day alone left the last day as it
was under v0.0.77 too, but the source was not told, and a last day could not be taken away once a
newer message without one had come. On the day of the upgrade:

- **Check that the source fills EVN-2** to the minute at least, with the time the change was
  entered, and that a message that is sent again keeps it. Without it FerroPIX takes the message
  that arrives last, as before. Two systems that feed one domain need clocks that agree;
- **to take a last day away, or to correct it, send a message with a new EVN-2.** An old message
  with another CX-8 in it is not enough: its period is not stored, and the answer now says so;
- **a last day from before the upgrade has no time.** The next message with a period is ordered as
  under v0.0.77, and has a warning when it takes the last day away;
- **up to v0.0.78 a last day that arrives after a newer message without days is lost, and nobody is
  told,** while FerroPIX holds no period with a time for the number. From v0.0.79 it is held. When a
  period without a time is held, it is not, and the answer has a warning. A last day that was lost
  before stays lost: have the source send it again with a new EVN-2;
- **up to v0.0.78 the last day of an old card, sent over HL7 v2 with a new EVN-2 after the new
  period, replaces it,** and from the first day of the new period the number finds nobody. Before that
  day the answer has no warning. From v0.0.79 the new period stands and the answer has one. The upgrade
  repairs no number that ended this way: have the source send the patient unchanged with the new
  period and a new EVN-2.

**Find the numbers that ended this way.** The query lists the last day held and the period it
replaced. Compare each patient with the source:

```sql
SELECT l.person_id, d.name AS source, r.own_period AS held, s.period AS replaced
FROM pix.source_record r
JOIN pix.identifier_domain d ON d.id = r.domain_id AND d.kind = 'authoritative'
JOIN LATERAL (
    SELECT a.period FROM pix.identifier_ahead a
    WHERE a.record_id = r.id AND a.domain_id = r.domain_id
      AND a.identifier_hmac = r.identifier_hmac
      AND (a.due_at IS NULL OR NOT pix.still_ahead(a.record_id, a.version, r.head_version))
    UNION
    SELECT p.period FROM pix.identifier_period p
    JOIN pix.carried_identifier c ON c.id = p.carried_id
    WHERE p.record_id = r.id AND c.domain_id = r.domain_id
      AND c.identifier_hmac = r.identifier_hmac
) s ON split_part(s.period, '/', 1) > split_part(r.own_period, '/', 2)
LEFT JOIN pix.link l ON l.record_id = r.id AND upper_inf(l.valid)
WHERE r.active AND r.removed_at IS NULL AND r.former = 0 AND r.own_over_at IS NOT NULL
ORDER BY l.person_id
```

**Over ITI-104 the first day alone still takes a last day away,** also when the request is an old
one that is sent again: a request says no time. The answer now has a warning, which is expected when
the source takes the last day away on purpose. When the request was an old one, send the patient
again with the last day. Up to v0.0.80 the next patient without a first day could then be written
over the one before. From v0.0.81 such a message waits for a data steward
([A last day that is taken back](#a-last-day-that-is-taken-back-from-v0081)).

## A message about another person under a hospital's own number, from v0.0.79

**Do you run FerroBRIDGE? Let one person answer in both, in FerroPIX first and then the same in
FerroBRIDGE.** FerroBRIDGE asks its own operator when the given name and the birth date both differ
(`number-of-another-person` in its failures queue), and it does not know what a data steward answered
here. This is read in the code of FerroBRIDGE v0.0.50, but for what is said to be tried:

- **"One patient" here:** have the message sent again, or retry the entry there. FerroBRIDGE asks the
  index again and takes it.
- **"Another patient" here:** dismiss the entry there, and have the source send the second person under a
  number of their own.
- **"Same patient" there on a result that waits, and "another patient" or no answer yet here:** that
  message goes into the record of the first patient, also when it is of the second person, and so can one
  more message about the same two people. So nobody says "same patient" there before the answer here, but
  for a registration that came through FerroBRIDGE (below).
- **An answer here alone:** FerroBRIDGE stores nothing of the message until it is sent again.
- **A registration that reaches FerroPIX through FerroBRIDGE** waits there first, and nothing is asked
  here yet. Look in the source system. When both are one patient, say so there. FerroPIX then asks here,
  and the entry there is `parked` with the reason `feed-refused`. Answer "one patient" here, and retry the
  entry. This was tried with FerroBRIDGE as it was developed after v0.0.50: until the answer here the
  results of the second person got `AE` and were stored nowhere, and those of the first went on. After
  "another patient" they stay `AE`, and the entry can be dismissed. What got `AE` has to be sent again.
- **When only the given name or only the birth date differs,** FerroBRIDGE stores the message in the record
  of the first patient with a warning, also while a question about it is open here. Look at those
  warnings.

This concerns the numbers a system gives itself, those of a `local` domain. A message with
another given name and another birth date than the patient who has the number was written over
that patient, with a warning. So was one with another national number and one of these two. Now
it waits for a data steward, and nothing of it is in the index
until they answer ([who decides, and how](steward-guide.md#same-patient)).

**Stop every replica of v0.0.78 before the first one of v0.0.79 starts,** when you run more than
one. A replica of v0.0.78 still writes such a message over the patient. From v0.0.79 the
`CapabilityStatement` states that a number keeps its patient, and a source can send messages on
the strength of it ([what it can rely on](../integrate/pixm-manager.md#what-a-source-can-rely-on)).
A new replica cannot see that an old one runs beside it, so it states this all the same. After a
rollback to v0.0.78 the statement is gone.

**Is there no data steward yet who answers, also at night? Then stay on v0.0.78 over the change of the
year,** and do what [its page](https://github.com/FerroHEALTH/FerroPIX/releases/tag/v0.0.78) asks for
31 December and 1 January. Until you upgrade, v0.0.78 still writes another person over the patient who
has the number. Upgrade when the steward is named.

**Before the upgrade, agree who answers.** It is a data steward, somebody who can look in the
source system or ask the ward. Agree also who does it at night and at the weekend: until the
answer, the results and letters filed under the number are found under the patient who had it
first. Set an alarm on the two gauges `ferropix_questions_open` and
`ferropix_questions_oldest_age_seconds` of [`GET {base}/metrics`](operations.md#the-questions-for-a-data-steward).
**Set a sharper one on a death: `ferropix_questions_deaths` above 0.** Until the answer nobody who
asks the index learns that the patient died. `ferropix_questions_oldest_death_age_seconds` tells how long the oldest waits.

**From v0.0.82 a message that says that the patient lives no longer ends that mark** while the question is
open, since it can be about another patient. A question from before the upgrade gets its mark back
at its next message only. So open each question that waits once, and look for a death among its messages.

**Count before the upgrade how much work to expect.** This query counts by month how often a
number of a hospital got another person: two versions of one record that follow each other, with
another first given name and another birth date. It names no patient. It reads every version of
every record, so run it at a quiet hour:

```sql
WITH named AS (
    SELECT v.record_id, v.version, v.received_at, v.demographics ->> 'birthDate' AS born,
           ARRAY(SELECT lower(one #>> '{given,0}')
                 FROM jsonb_path_query(v.demographics, '$.name[*]') AS one
                 WHERE one #>> '{given,0}' IS NOT NULL
                   AND coalesce(one ->> 'use', '') NOT IN ('temp', 'anonymous')) AS given
    FROM pix.source_record_version v
    JOIN pix.source_record r ON r.id = v.record_id
    JOIN pix.identifier_domain d ON d.id = r.domain_id AND d.kind = 'local'
), pairs AS (
    SELECT received_at, born, given, lag(born) OVER one AS born_before,
           lag(given) OVER one AS given_before
    FROM named WINDOW one AS (PARTITION BY record_id ORDER BY version)
)
SELECT to_char(received_at, 'YYYY-MM') AS month, count(*) AS changes
FROM pairs
WHERE given <> '{}' AND given_before <> '{}' AND NOT given && given_before
  AND NOT starts_with(born, born_before) AND NOT starts_with(born_before, born)
GROUP BY 1 ORDER BY 1
```

The number of a month is about how many questions the data stewards get in a month for this reason.
A death with one difference waits as well, and so does another national number with another name or
birth date: the query counts neither.

**List the records it counted,** and look at each in the source system. A pair can be a correction:
a patient who was registered under a wrong name and birth date looks the same here. The patient of
before is in the **History** of the person. The list has the person, the version that brought the
other one and when it came:

```sql
WITH named AS (
    SELECT v.record_id, v.version, v.received_at, v.demographics ->> 'birthDate' AS born,
           ARRAY(SELECT lower(one #>> '{given,0}')
                 FROM jsonb_path_query(v.demographics, '$.name[*]') AS one
                 WHERE one #>> '{given,0}' IS NOT NULL
                   AND coalesce(one ->> 'use', '') NOT IN ('temp', 'anonymous')) AS given
    FROM pix.source_record_version v
    JOIN pix.source_record r ON r.id = v.record_id
    JOIN pix.identifier_domain d ON d.id = r.domain_id AND d.kind = 'local'
), pairs AS (
    SELECT record_id, version, received_at, born, given, lag(born) OVER one AS born_before,
           lag(given) OVER one AS given_before
    FROM named WINDOW one AS (PARTITION BY record_id ORDER BY version)
)
SELECT l.person_id, p.version, p.received_at
FROM pairs p
LEFT JOIN pix.link l ON l.record_id = p.record_id AND upper_inf(l.valid)
WHERE given <> '{}' AND given_before <> '{}' AND NOT given && given_before
  AND NOT starts_with(born, born_before) AND NOT starts_with(born_before, born)
ORDER BY l.person_id, p.version
```

**What an interface engine sees:**

- **over HL7 v2, `AA` with a warning, and it does not mean done.** The ERR segment has the place
  `PID^1^3^1^1`, the code `207`, the severity `W`, `kept-for-data-steward` in ERR-5 and a text that begins with "not yet in the
  index, kept for a data steward". The message is kept, so the engine goes on and does not send
  it again. An engine that reads only MSA-1 sees no difference: have it report this ERR;
- **over ITI-104, `422`** with the same words. Its code is `kept-for-data-steward`. FHIR R4 has no answer to an update that says
  "kept". The request is kept all the same, so do not send it again;
- **`AE` or `422` with "a data steward said that this is another patient"** once a steward said
  so. The source has to send that patient under a number of their own. An `AE` can stop the queue
  of an engine.

**While a question is open,** a message under that number that states neither the given name nor
the birth date of the patient in the index waits as well, such as a death without a birth date. The
steward sees that a death waits, and it stands first in the list.
A message that states one of them is taken as before, with one exception: the first name of the
person who waits, with the birth date of the patient in the index and without the national number
that the waiting message had. That can be a twin, so it waits too.

**Tell the wards what they see at night.** Until the answer the number shows the first patient, and
the second is not found by name, birth date or number. When the patient in the bed is the second
one, do not use what the number shows: register them under a new number and send that. It works
without a steward.

**An urgent correction does not have to wait.** The source sends one change at a
time: the national number, the name and the birth date each in a message of its own. All are taken,
and the question ends.

**Have the systems that register an unknown patient or a newborn send the name with the use
`temp`,** or `TEMP` in XPN-7. Then the real name is taken in one message in the ordinary cases
([which ones](matching.md#the-number-a-record-is-fed-under)). Without that use FerroPIX reads
"Unknown" as a name, and the message that names the patient waits.

**A death waits at one difference.** A message that says that the patient died is not written on a
living patient with another first given name, birth date or national number. Over a `local` number it
waits for a data steward, first in the list. Under an `authoritative` one it is refused with `AE` or
`422`, and nobody in FerroPIX is told: have somebody read the refused deaths each day, and send the
correction by hand for a system that repeats the death in every message. The death then needs a new
MSH-10. A desk that corrects the birth date in the message of the death sends two: the correction
first, then the death. A death of the same patient is written at once. Count such messages of the
last months before the upgrade, and tell the desk that registers deaths.

**A corrected national number alone is taken as before,** and so are a marriage and a second name. A
number corrected in one message with the first given name or the birth date waits. So does a newborn
who was registered under the mother's national number without `temp`, and gets a name and a number in
one message, and a patient whose name and birth date change together when a desk fetches the official
data.

**Not every second patient is caught.** Twins, or a father and son with one given name, of whom one
has never had a national number in a message, a missing name or birth date, and a person sent one change at
a time are still written over the patient who has the number ([the whole list](matching.md#the-number-a-record-is-fed-under)).

**Under the numbers of an `authoritative` domain, a second name or an initial in common no longer
counts as the same given name.** "Mira" and "Ilse M." with another birth date are two patients, so
such a message is refused with `AE` or `422`, which says what to send.

A patient who was written over before the upgrade stays as they are. Nothing asks about them: the
second query above finds the ones who had another first given name and birth date.
The next message of the patient who had the number first waits, since the number now shows the other
one. When the papers say that the number is theirs, "one patient" gives it back to them. "Another
patient" is wrong here: the rightful patient is refused from then on, until you undo it. The other
person then needs a number of their own. When that person also has a record of another source, "one
patient" is refused while both are one person. [Undo the merge that joined
them](steward-guide.md#same-patient) first, and then answer.

## Records taken out of a person, from v0.0.80

This concerns you when a consumer reads pseudonyms, and a steward used **Take out** before or a
source corrected the number of another source that had put its record into a person. The
pseudonyms then stayed with the person the record left, so results of one patient could be
shown at the other. The upgrade asks a steward about each pseudonym that can be of the patient
whose record left: one that was made for them, or while both were one person, and the current one
of the first patient, whoever it was made for. One that was given back is asked about when it is
the current one, or when the record it was given back by is the one that left.

**Before the upgrade, count the questions it will ask.** The query names nobody and writes
nothing:

```sql
WITH RECURSIVE same (action, id) AS (
    SELECT s.id, s.record_id FROM pix.steward_action s WHERE s.kind IN ('separate', 'correct-number')
    UNION
    SELECT a.action, r.id FROM same a JOIN pix.source_record r ON r.replaced_by = a.id
), now (action, id) AS (
    SELECT s.id, s.record_id FROM pix.steward_action s WHERE s.kind IN ('separate', 'correct-number')
    UNION
    SELECT n.action, r.replaced_by FROM now n JOIN pix.source_record r ON r.id = n.id
    WHERE r.replaced_by IS NOT NULL
), doubt AS (
    SELECT p.value, p.minted_at, p.person_id AS holder, s.id AS action, s.at,
           s.person_id AS taken_from, l.person_id AS second_person
    FROM pix.steward_action s
    JOIN now n ON n.action = s.id
    JOIN pix.link l ON l.record_id = n.id AND upper_inf(l.valid)
    JOIN same a ON a.action = s.id
    JOIN pix.link w ON w.record_id = a.id
    JOIN pix.pseudonym p ON p.person_id = w.person_id AND NOT p.returned
                        AND p.minted_at < s.at AND (w.valid @> p.minted_at
                            OR w.person_id = s.person_id)
    UNION
    SELECT p.value, p.minted_at, CASE WHEN c.current THEN s.person_id ELSE h.id END,
           s.id, s.at, s.person_id, l.person_id
    FROM pix.steward_action s
    JOIN now n ON n.action = s.id
    JOIN pix.link l ON l.record_id = n.id AND upper_inf(l.valid)
    JOIN pix.person h ON h.merged_into = s.person_id AND h.changed_at < s.at
    JOIN pix.pseudonym p ON p.person_id = h.id AND p.returned
    CROSS JOIN LATERAL (
        SELECT NOT EXISTS (SELECT 1 FROM pix.pseudonym o
                           WHERE o.person_id = s.person_id AND o.domain_id = p.domain_id)
               AND NOT EXISTS (
                   SELECT 1 FROM pix.person k JOIN pix.pseudonym g ON g.person_id = k.id
                   WHERE k.merged_into = s.person_id AND g.returned
                     AND g.domain_id = p.domain_id
                     AND (k.changed_at, k.id) > (h.changed_at, h.id)) AS current) c
    WHERE c.current OR EXISTS (
        SELECT 1 FROM same a JOIN pix.steward_action r ON r.record_id = a.id
        JOIN pix.merge m ON m.id = r.merge_id AND m.merged_id = h.id
        WHERE a.action = s.id AND r.kind = 'pseudonym-return')
), up (named, id, merged_into) AS (
    SELECT p.id, p.id, p.merged_into FROM pix.person p
    WHERE p.id IN (SELECT holder FROM doubt UNION SELECT taken_from FROM doubt)
    UNION
    SELECT u.named, p.id, p.merged_into FROM up u JOIN pix.person p ON p.id = u.merged_into
), shown AS (
    SELECT d.*, h.id AS person,
           NOT EXISTS (SELECT 1 FROM pix.link o
                       WHERE o.person_id = h.id AND upper_inf(o.valid)) AS empty,
           f.id = h.id AS theirs
    FROM doubt d
    JOIN up h ON h.named = d.holder AND h.merged_into IS NULL
    LEFT JOIN up f ON f.named = d.taken_from AND f.merged_into IS NULL
)
SELECT count(DISTINCT d.value) AS questions,
       count(DISTINCT d.value) FILTER (WHERE d.empty OR d.person <> d.holder) AS shown_at_nobody
FROM shown d
WHERE d.person <> d.second_person AND (d.theirs OR d.empty);
```

When `questions` is above 0, have a steward ready on the day of the upgrade. They answer under
**Same patient?** ([Whose results](steward-guide.md#whose-results)):

- `shown_at_nobody` counts the former pseudonyms, and those that **Undo latest merge** after
  **Take out** left at no patient. From the upgrade on, what is filed under them
  is shown at neither patient, so earlier results, allergies and medicines can be missing from
  a record until the answer.
- The others are the current pseudonym of the patient the record left, and stay there until
  the answer, so results of the other patient can be shown there. They stand first in the list, and
  `ferropix_questions_pseudonyms_current` counts them.

**With FerroEHR 6.0.0-rc22 the steward's answer alone does not bring a record to its patient.** Seen in a run of
v0.0.80 beside the code of rc22
([run 53039353000](https://github.com/FerroHEALTH/FerroEHR/actions/runs/53039353000)), with FerroEHR in
`subscriber_client_ids` and without:

- After "the other patient" or "A mix of both, or nobody can tell" about a current pseudonym, the record opens
  by the number of neither patient until somebody corrects the `PERSON`.
- After a corrected number that gives a former pseudonym to the other patient, which happens with nobody
  present, what is filed under it still opens by the first patient's number.
- The answer that leaves a current pseudonym with the first patient changes nothing in FerroEHR.

From v0.0.81 a record also leaves the first patient when its numbers are corrected to ones nobody has. When it was a
patient of its own before, what is filed under its pseudonym still opens by the first patient's number, as with
v0.0.80, with FerroEHR on the list and without
([run 53099985328](https://github.com/FerroHEALTH/FerroEHR/actions/runs/53099985328)). On the list rc22 refuses that message too.

**Keep FerroEHR out of `subscriber_client_ids` with rc22.** The files of rc22 do not name it there. On the list,
rc22 refuses each message that gives a pseudonym to another patient as `pseudonym-held`, with every other patient
in it, and then the later changes of that patient too. When it is on the list already, leave it there: no run shows
what happens when it is taken off. Run `ferroehr pmir list` every day then, and look for `pseudonym-held`.

This holds until [FerroHEALTH/FerroEHR#8840](https://github.com/FerroHEALTH/FerroEHR/issues/8840) is
in the release you run.

**The upgrade tells the subscribers.** Each one that gets the pseudonyms of a domain with a question is
sent the patients in question, 50 to a message and only while nothing else waits for it. The messages say
which pseudonyms are open ([PMIR Registry](../integrate/pmir-registry.md)). Any other
system that keeps pseudonyms learns of a change when it asks again.

The upgrade does not ask about a merge that was undone without a record taken out before.

## Subscribers that get no pseudonyms, from v0.0.80

This concerns you when a system subscribes to the PMIR feed and opens records by
pseudonym. Since v0.0.72 its feed carries pseudonyms only when the domain names its client
in `subscriber_client_ids`, and until v0.0.80 nothing told you that it did not.

After the upgrade, look for the warning `a subscriber may read the pseudonyms of a domain
and its feed carries none` in the log of the start. It names the client and the domain. If
that system takes pseudonyms, add the client to the list on the page of the domain in the
console. FerroPIX then sends the ones that exist
([Pseudonyms](../integrate/pseudonyms.md)). The list itself does not change with the upgrade.

## Two children who were joined after their fifth birthday, from v0.0.81

Two patients who wait for a steward because they may be two children of one birth go on
waiting after their fifth birthday
([A young child with two numbers of one source](matching.md)). Up to v0.0.80 the next message
of either one joined them, and nobody was asked. The same holds for two adults of whom a pair with
the conflict `unnamed` or `two_numbers` is open, such as one person who was registered twice. So the
queue no longer shrinks by itself: look at it every day.

The upgrade takes nobody apart. To find the pairs that were joined that way, run this on the
store after the upgrade:

```sql
SELECT DISTINCT m.id AS merge, m.survivor_id AS person, m.made_at
FROM pix.candidate c
JOIN pix.merge_effect e ON e.record_id IN (c.record_a, c.record_b)
JOIN pix.merge m ON m.id = e.merge_id AND m.made_at = c.decided_at
JOIN pix.source_record r ON r.id = c.record_a
JOIN pix.source_record_version v ON v.record_id = r.id AND v.version = r.head_version
WHERE c.status = 'linked' AND m.reverted_at IS NULL
  AND m.kind IN ('deterministic', 'probabilistic')
  AND (position('\x09'::bytea IN substring(c.evidence FROM 5 FOR get_byte(c.evidence, 3))) > 0
    OR position('\x0a'::bytea IN substring(c.evidence FROM 5 FOR get_byte(c.evidence, 3))) > 0)
  AND length(v.demographics ->> 'birthDate') = 10
  AND m.made_at >= (v.demographics ->> 'birthDate')::date + interval '5 years'
ORDER BY m.made_at;
```

It also lists adults. It misses two children for whom no pair ever waited. It shows no name and no
number. A person it lists can well be one patient, such as a child who got a name since. Open each one in the console and compare the records with the papers. When
they are of two children, undo the merge
([Undo a merge](steward-guide.md#undo-a-merge)): FerroPIX then keeps the two apart.

## A last day that is taken back, from v0.0.81

This concerns you when a source sends the last day of a number in an `authoritative` domain. When
that day is over and a message takes it back without saying that it is the later one, the number can
be the next patient's. A message under it that differs from the patient who has it in family name,
first given name, birth date or sex now waits under **Same patient?**
([What to answer](steward-guide.md#same-patient)). Up to v0.0.80 it was written over that patient when
the given name or the birth date was the same.

- **A marriage and a corrected birth date wait too.** One answer settles the messages after it. A source
  that sends the first day of the number with the change, after the patient unchanged with that same
  first day, is not asked about.
- **Only what is taken back after the upgrade is marked.** Nothing in the store says which last days were
  taken back before, so under those numbers a message is still treated as before.

Count the numbers it reaches, after the upgrade and again each month. `taken_back` are those marked,
and `over` those that are marked as soon as their last day is taken back:

```sql
SELECT count(*) FILTER (WHERE r.lifted) AS taken_back,
       count(*) FILTER (WHERE r.own_over_at <= now()) AS over
FROM pix.source_record r
WHERE r.active AND r.removed_at IS NULL AND r.former = 0;
```

## A new period that has still to begin, from v0.0.82

This concerns you when a source sends the first and the last day of a number in an `authoritative`
domain.

- **A message with the new period alone no longer takes the old last day away.** Up to v0.0.81 the
  number found the patient on the days between the two periods as well, and a late message over HL7 v2
  could take the number out of the record. Now the patient has the number until the last day held and
  again from the new first day
  ([The number a record is fed under](matching.md#the-number-a-record-is-fed-under)).
- **The same for an insurance number that a hospital lists beside its own number.** Up to v0.0.81 the
  patient lost it from the message with the new period alone until the new first day.
- **The upgrade repairs nothing that was sent before.** The next message with the period does.
- **Do not run v0.0.81 beside v0.0.82 over a day on which a period begins,** such as 1 January. The
  older server passes over the new period, and the number then finds nobody.
- **More answers have a warning.** When one last day replaces another, and FerroPIX does not know
  which message is the later one, the answer names the day replaced. Over ITI-104 that is each time a
  source moves the last day.

## Young children joined by a name their source took back, from v0.0.82

This is for the data steward. A hospital calls a child Emma and keeps "Baby girl" as an old name.
Up to v0.0.81 a late record that said "Baby girl" joined Emma, although it can be of her twin.
Such a pair now waits under five years, with the conflict `unnamed`.

The upgrade takes nobody apart. After the first start run this, which writes nothing:

```sh
ferropix matching unconfirmed
```

Look at every line with the reason `unnamed` and compare the records with the papers. Where they are
of two children, undo the merge
([Undo a merge](steward-guide.md#undo-a-merge)): FerroPIX then keeps the two apart.

The list does not show:

- two children who were joined although their second given names differ;
- two children of whom neither source replaced "Baby girl";
- a late record that joined the twin who is still "Baby girl" while the other one was renamed and the
  hospital did not keep the old name. From v0.0.82 such a record waits, also when the other one has
  her own number since or was removed, and also when that one was still "Baby girl" then or got another birth
  date;
- two children whom a score alone joined, with `auto_link` on, when the source kept no old name.

**More pairs can wait.** A child whose source keeps an old name waits once for each further source
that still sends that name. So can the late record of a single child who got a name and then a number of
their own. When two sources still send "Baby girl" under the mother's number, the record of the second waits
beside that of the first. Up to v0.0.81 it joined it. A child under five whom a source registered twice
waits once for each further late source when the source removed one of the two records or made it inactive,
and did not merge them.

**A number that too many patients hold** counts again once at most five patients hold it. This
count takes each patient by itself, also children of one birth. So link the records
that wait under a child's own number until five patients or fewer hold it.

## Deaths that another source states, from v0.0.82

A death that one source states is shown for the patient while another source's record leads
([A death that another source states](../integrate/pixm-manager.md#a-death-that-another-source-states)).
Up to v0.0.81 it was hidden. So after the upgrade some patients are shown as dead who were not before.

- **Which patients:** those with a death in a record that stands and does not lead.
- **Which not:** those whose death is only in a record that was removed, replaced by its source or of a retired
  domain before the upgrade. They are shown as before, without the death. Such a number can have been removed
  because it was registered under the wrong person. What a source removes after the upgrade keeps its death.
- **A subscriber of ITI-93 gets them by itself.** The upgrade sends each subscription the patients concerned as
  updates, 50 to a message. The next message is written when nothing else waits for that subscription, so
  ordinary changes go first. A system without a subscription, such as one that only asks over ITI-78 or ITI-119,
  sees the death the next time it asks.
- **The time it takes** grows with the records. On our CI runners a store of 200,000 records, 2,000 of them with a
  death that was hidden, took 2 seconds on PostgreSQL 19 and 4 on PostgreSQL 18.
- **Do not run v0.0.81 beside v0.0.82 for long.** A server of v0.0.81 on the upgraded store still hides the death.

## Rolling back

[Restore the backup](backup.md#restore) and start the release it was taken
under. Do not start
an older release against a store a newer one migrated: with `db.migrate =
true` it refuses the migrations it does not know, and with `db.migrate =
false` it would run against tables its code was not written for.

## After the upgrade

- `GET {base}/health/readiness` answers `200`, and
  `GET {base}/operator/dependencies` shows each upstream's last outcome
  ([Operations](operations.md)).
- `ferropix config check` prints the configuration the server runs on,
  with the source of each value.
- The sealing key is untouched by an upgrade;
  [rotating it](configuration.md#the-store) is its own step.
