<!-- SPDX-FileCopyrightText: Cadasto B.V. -->
<!-- SPDX-License-Identifier: BUSL-1.1 -->

# Changelog
<!-- ANCHOR: book -->

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).
Entries wait as fragments under `changelog.d/` until a release assembles them.

## [Unreleased]

## [0.0.81] - 2027-01-01

**A source that corrects a wrong patient number now takes its record out of the wrong patient, also when nobody
has the new number.** Up to v0.0.80 the record stayed there, and the source's own number went on naming the first
patient.

**A typing error can take a record out too.** That number then opens a patient without the earlier results,
allergies and medicines, until the source sends the right number again, which joins the two at once.

## Who has to act

| Who | What | When |
|---|---|---|
| The data steward | Look for the patients who are wrong already. The upgrade neither finds nor repairs them, and the same message sent again changes nothing. See below. | after |
| The data steward | Look every day at **Persons**, filter **Numbers**. A record with a mistyped national number can stay with its patient, and no question or alarm tells you. | from then on |
| The data steward | Answer each new question under **Same patient?**. New there: a marriage or a corrected birth date under a national number whose last day was taken back, and a message that a patient lives after your answer kept their death on a national number. Nothing of such a message is stored until you answer. A corrected number can also ask whose the pseudonym is; it stays with the first patient until then. | from then on |
| The data steward | Look through the answered questions of patients who had died. A death that an answer kept before the upgrade leaves at the next message that does not state it. | after |
| Who runs FerroPIX | Run the query on the [upgrade page](https://ferropix.eu/docs/operate/upgrades.html) that counts the numbers whose last day can be taken back, to know how many questions to expect. | after, and each month |
| Who arranges the interfaces | Ask each source to correct all wrong numbers of a record in one message. In two messages, with the national number last, the record stays with the wrong patient, unless it then states the other patient in full. | before |
| Who arranges the interfaces | Have each source send the first day of a national or insurance number with every change. A change without it can wait for a steward or be refused. | before |
| Who arranges the interfaces | Have sources leave PID-30 empty for a patient who lives. With `N` in every message, a national number asks a steward again after each "The patient died". | before |
| Who arranges the interfaces | When a steward's answer kept a death, a source that says over ITI-104 that the patient lives, word for word as the message that waited, is not heard, also when it is true. Undo the answer, or have the source send it with another change. | from then on |
| Who reads the refusals at the sources | Act on each newly refused message under a number that ends or passes on ([below](#numbers-that-end-or-pass-on)). No steward sees it: only the source is told. | from then on |
| Who reads the operator API | Accept the new status `withdrawn` of a pair, and `lives` and `passed` on a question. | before |
| Who runs FerroEHR 6.0.0-rc22 | The limits of v0.0.80 stand, and one more kind of correction leads to them ([upgrade page](https://ferropix.eu/docs/operate/upgrades.html)). In the cases of [run 53099985328](https://github.com/FerroHEALTH/FerroEHR/actions/runs/53099985328), each patient's number opened the same records beside rc22 with v0.0.80 and with the code of v0.0.81. With FerroEHR on the subscriber list, where rc22 should not be, it refuses one message more (`pseudonym-held`), and with reason: a laboratory record that was a patient of its own once now leaves the patient it was wrongly joined to, and rc22 moves a pseudonym to another patient at a merge alone. | before |

The migrations add columns and admit one new status of a pair; they rewrite no record.

## How to find the patients who are wrong already

1. Open **Persons** and choose the filter **Numbers**. It lists the persons who hold two different numbers of a
   type of which a person has one (`NI`, `SS`, `JHN`, `HI`).
2. Compare the records on the page of the person, with the papers. Two numbers can also be a typing error.
3. Is a record of somebody else? Use **Take out** on it. FerroPIX then asks whose the pseudonym is.

**The filter misses** a patient when one of the two records states no such number, and when the two differ in a
hospital's or a laboratory's own number alone. Nothing lists those. Ask each source which patient numbers it
corrected, and look those up.

## When a record stays with its patient

- Another record of the patient names it by its own number. A hospital's record with a mistyped national number
  that nobody has stays beside the laboratory results that name it ([run 53062698665](https://github.com/FerroHEALTH/FerroPIX/actions/runs/53062698665)).
  When the number is the own number of another patient's record, such as a registry's, the record stays too and
  the pair of the two patients waits for a steward ([run 53078378135](https://github.com/FerroHEALTH/FerroPIX/actions/runs/53078378135)). It leaves, and the records that name it go along,
  only once it agrees with that other patient on name, birth date and sex and with no record that stays, and when none of
  those that go shares a number with one that stays ([run 53078378135](https://github.com/FerroHEALTH/FerroPIX/actions/runs/53078378135)). Otherwise a steward takes them apart: **Take out** the
  record and each one that names it, then **Link records** on the pair of the corrected record. A record that
  still states the old number cannot be linked: its source has to send the right one first. Until then it stands
  alone, and new results under it are at neither patient. The question whose the earlier results are can be answered
  at once. **Not a match** would keep them apart for good.
- Only a national number that both records state was corrected ([run 53062698665](https://github.com/FerroHEALTH/FerroPIX/actions/runs/53062698665)).
- The correction came in two messages, the other source's number first and the national number second, or after a
  message that left the wrong numbers out, unless the record then states the other patient in full ([run 53062698665](https://github.com/FerroHEALTH/FerroPIX/actions/runs/53062698665)).
- A steward linked the record, or a steward or a source merged it with a record that is still in the patient. A merge
  at which the record whose number it carried was already beside it no longer holds it ([run 53078378135](https://github.com/FerroHEALTH/FerroPIX/actions/runs/53078378135)).

In these cases the data of the other patient stays visible. Use **Take out**.

**A chart that is overwritten piece by piece looks like a repair.** The record and the results that name it then go
to the patient it names now, although the older results are of the first one. The question whose the pseudonym is is
the only sign. Compare with the papers before you answer it.

## What also changes

- **Two who wait for a steward go on waiting after the fifth birthday,** and so do two adults whose pair is open with
  the conflict `unnamed` or `two_numbers`. The queue no longer shrinks by itself: look at it every day ([run 53078378135](https://github.com/FerroHEALTH/FerroPIX/actions/runs/53078378135)).
- **Those who were joined before are not taken apart.** The [upgrade page](https://ferropix.eu/docs/operate/upgrades.html)
  has a query that lists them. Compare each with the papers, and undo the merge when they are two.
- **The upgrade repairs no record.** One that an unrelated merge kept with the wrong patient stays there, also when the
  same message is sent again. Use **Take out**.
- **For subscribers:** a `Patient` can carry two national numbers, with no mark. Key on `Patient.id` or the
  pseudonym, not on the national number.
- **There is no alarm** for persons with two numbers yet ([#1490](https://github.com/FerroHEALTH/FerroPIX/issues/1490)).
- **A pair that only a shared national number made closes by itself** once a message states another number in its place ([run 53095502014](https://github.com/FerroHEALTH/FerroPIX/actions/runs/53095502014)).
  Pairs that were open before the upgrade close only at such a later message. A pair that the name and the birth date
  make as well stays, and so does one of two who may be children of one birth. A message that only leaves the number
  out closes nothing, so correct a number in one message.
- **A death that "one patient" kept stays** when the source sends the same message again, or another one that says
  nothing of the death ([run 53098702634](https://github.com/FerroHEALTH/FerroPIX/actions/runs/53098702634)). A new message that says that the patient lives takes it out. When the death is stored
  for a national number, a steward is asked first, under **Same patient?**: **The patient lives** or **The patient
  died**. A death on another record of the patient stays until its own source takes it back. Answers given before the
  upgrade do not count.

## Numbers that end or pass on

This concerns numbers in an `authoritative` domain, such as a national or an insurance number, that end, pass to another
patient or were removed once. The cases are in [run 53089339726](https://github.com/FerroHEALTH/FerroPIX/actions/runs/53089339726).

- **The next patient is no longer written over the one before** when the last day was over and an old message took it
  back. Over ITI-104 any request with the first day alone does that. A message that differs from the patient in family
  name, first given name, birth date or sex now waits under **Same patient?**.
- **A marriage and a corrected birth date under such a number wait too.** One answer settles the later messages. A source
  avoids the question: first the patient unchanged with the first day of the number, then the change with that same day.
- **A number that passes on while a message waits** says so on the page of the question, and only **Another patient** is
  left. Is the message a marriage or a death of the former patient? Have the source send it again with the first and the
  last day they had the number ([run 53098702634](https://github.com/FerroHEALTH/FerroPIX/actions/runs/53098702634)).
- **Only last days taken back after the upgrade count.** Nothing in the store says which were taken back before. The
  [upgrade page](https://ferropix.eu/docs/operate/upgrades.html) has a query that counts the numbers it reaches: run it
  after the upgrade and each month, to know how many questions to expect.
- **Refused now:** a former patient's name without a full birth date, and a last day alone of a former patient when the
  message agrees with neither. Up to v0.0.80 they could change the wrong record.
- **Taken now:** the patient who has the number, sent unchanged with a last day that a former one has too.
- **A merge** under a number that was removed once, or whose last day was taken back, needs two patients who agree on
  name, birth date and sex.

### Changed

- A record whose source corrects its numbers stays with its person in three cases, and the book says so: when
  another record of the person carries its own number and it does not state the other patient in full, when only
  a national number both state is corrected, and when the correction comes in two messages with the national
  number last, or after a message without the wrong numbers. Use **Take out** when the record is of somebody else (#1488).
- A pair of two records that only shared a national number leaves the review queue once a message states another
  number in its place, as after a typing error or an import with its numbers shifted by a row. One that only leaves the
  number out closes nothing. The trail names each pair that closes (`withdraw-pair`), and the same number sent again makes
  the pair again. A pair that the name and the birth date make as well stays (#1493).

### Fixed

- Two patients who wait for a steward because they may be two children of one birth go on waiting after the fifth
  birthday. They became one patient at the next message before, and nobody was asked. Those that were joined are
  not taken apart (#1421).
- A merge into or out of a number that was removed once needs two patients who agree on name, birth date and sex,
  also when no period is held (#1430).
- A late message about a former patient of a number that states no full birth date no longer puts their name on the
  patient who has the number now. It is refused when a former patient had the name and the present one has another (#1431).
- The last day alone of a former patient of a number no longer writes a message on their record when it agrees with
  neither patient: it is refused. The patient who has the number now, sent unchanged with a last day that a former
  one has too, is taken (#1435).
- The next patient of a number whose last day was over and was taken back, as by an old ITI-104 request sent again, is
  no longer written over the one before when the given name or the birth date is the same. A message that differs
  waits for a data steward under **Same patient?**, also after a marriage, and one answer settles the later ones. Only
  a last day that is taken back after the upgrade counts. When the number passes on while a message waits, the
  question says so, and says what to do for a marriage or a death of the former patient (#1437).
- An older HL7 v2 message with the first day of a number and a former name, sent again after the last day, no longer
  begins a second patient (#1440).
- A merge by a steward or a source no longer keeps a record with its patient when the record whose number it carried
  was beside it at that merge, or when it came later, and its source corrects that number. A merge that joined it
  with a record that is still there does (#1478).
- When a source corrects, in one message, each number that put its record into a person, and nobody has the
  new ones, the record leaves that person and is matched as one that is new. It stayed with the first patient
  before, and the source's own number went on naming them. A typing error does the same, until the right number
  comes (#1485).
- A record that others name by its own number, such as a hospital's with a laboratory's results, stays with its patient
  when its source sends the number of another patient, and the pair waits for a steward. It leaves, and those that
  name it go along, once it agrees with that patient on name, birth date and sex and with no record that stays, and
  shares no number with one (#1489).
- A death that a data steward's "one patient" kept stays when the source sends the message that waited again over
  ITI-104, an earlier one whose place it took, or another one that says nothing of the death. A new message that says
  that the patient lives takes it out; when the death is stored for a national number, a steward is asked first, once. Answers given before the upgrade do
  not count (#1495).

## [0.0.80] - 2027-01-01

**With FerroEHR 6.0.0-rc22: keep FerroEHR out of `subscriber_client_ids` until the candidate after it**, because
rc22 refuses each message that gives a pseudonym to another patient, and then the later changes of that patient
too ([run 53039353000](https://github.com/FerroHEALTH/FerroEHR/actions/runs/53039353000)). The files of rc22 do
not name it there. **Is it on the list already?** No run shows what happens when FerroEHR is taken off, so leave
it there, and do what the table below asks of who runs FerroEHR "on the list".

**This release concerns every site where another system reads pseudonyms from FerroPIX, FerroEHR among
them.** When two patients were held for one by mistake, results of both were filed under one pseudonym.
Up to v0.0.79 that pseudonym stayed with the first patient when the records were taken apart, so results
of one patient could be shown at the other, and nobody was asked. Now each patient has a pseudonym of
their own, and a data steward is asked whose the old one is.

**No system reads pseudonyms from you? Then nobody has to do anything for this change.**

## Who has to act

| Who | What | When |
|---|---|---|
| Who runs FerroPIX | Count the questions the upgrade will ask, with the query of the [upgrade page](https://ferropix.eu/docs/operate/upgrades.html). It names nobody and writes nothing. | before |
| Who runs FerroPIX | Set an alarm on `ferropix_questions_pseudonyms_current` above 0: results of another patient can stand in a record that is open. | before |
| Who runs FerroPIX, when a system takes pseudonyms from the feed | Look for `its feed carries none` in the log of the start. The line names a client that may read a pseudonym domain and is sent no pseudonyms. If that system takes them, an administrator adds the client to the list on the page of the domain in the console ([upgrade page](https://ferropix.eu/docs/operate/upgrades.html)). | after |
| Who runs FerroEHR 6.0.0-rc22 | After the answer "the other patient" or "a mix of both", the record in question opens by the number of neither patient until somebody corrects the `PERSON`, on the list or not ([run 53039353000](https://github.com/FerroHEALTH/FerroEHR/actions/runs/53039353000)). Have somebody there who can. | before the first answer |
| Who runs FerroEHR 6.0.0-rc22, with FerroEHR on the list | Run `ferroehr pmir list` every day and look for `pseudonym-held`. A corrected number can cause one with nobody present ([run 53039353000](https://github.com/FerroHEALTH/FerroEHR/actions/runs/53039353000)). | from then on |
| Who runs FerroEHR, with FerroEHR on the list | Give FerroPIX's feed client the `write_care_relationship` grant before the first message. FerroEHR refuses each message that writes a pseudonym without it ([run 53021366754](https://github.com/FerroHEALTH/FerroEHR/actions/runs/53021366754)). | before |
| Who runs FerroEHR, with FerroEHR on the list | Look in `ferroehr pmir list` for `commit`. FerroEHR refuses to write the `PERSON` of a patient with a sign-in, and rc22 then refuses the whole message, in the run a load of 50 patients ([run 53039353000](https://github.com/FerroHEALTH/FerroEHR/actions/runs/53039353000), FerroHEALTH/FerroEHR#8867). | after |
| The data steward | Be there on the day of the upgrade when the count is above 0, and answer the same day. Look with a clinician whose results they are. | the day itself |
| The data steward | Answer each new question under **Same patient?**. The ones about a pseudonym a patient still has stand at the top, below the deaths alone. | from then on |
| Who builds another system that receives the messages | Read the `Patient` extension [`pseudonym-in-question`](https://ferropix.eu/fhir/StructureDefinition/pseudonym-in-question). Without it: stop showing a pseudonym that is no longer among a patient's identifiers. One message can be about both patients. | before |
| Who calls the operator API | `Take out` and the undo of a merge name the `questions` they leave. `GET /operator/pseudonyms/questions` lists them, and `POST .../{id}/answer` answers one. Passing over a message with an answer is refused with `answer-in-message` until `load` says whether the subscriber is sent the last words again. | before |

## What a clinician sees until the answer

- **The current pseudonym** stays with the first patient, so the record goes on and nothing is emptied.
  Results of the other patient can stand in it.
- **A former pseudonym** stays with the first patient too, unless a record of both was there when it was
  made. That one, and each former one the upgrade asks about, is named at neither patient: earlier
  results, allergies and medicines can be missing from a record until the answer.
- **After an undo** each patient has what they had before the merge, and results of the other can stand
  in it.

With the FerroEHR candidate after 6.0.0-rc22, and FerroEHR on the list, FerroEHR says on the records of both
patients that they are in doubt, and the record follows the steward's answer by itself ([run 53034985704](https://github.com/FerroHEALTH/FerroEHR/actions/runs/53034985704)). After a
**Take out** both patients can carry the same number of an authoritative domain. That candidate then keeps the
notice after the answer, until the number is corrected where it was entered ([run 53034985704](https://github.com/FerroHEALTH/FerroEHR/actions/runs/53034985704)).

## When a question is asked

- A source corrects the number that put its record into a person. Nobody is present then, so the
  question waits in the list (#1470).
- A steward uses **Take out** or undoes a merge. The console opens the question at once, with every
  patient it can be of and their masked numbers. "Cancel" leaves it on the list (#1472, #1473).
- A pseudonym that was given back after a restore: also when its record leaves (#1474).
- The upgrade finds a record that left a person before, in either way.

"A mix of both, or nobody can tell" empties the first patient's record when they still have the
pseudonym. Are only a few documents of the other patient? Cancel, have those moved, and then choose the
first patient.

An answer that was wrong can be given again, under **Answered**, or by the undo of its merge.

## A subscriber that gets no pseudonyms is told so

Since v0.0.72 a feed carries pseudonyms only when the domain names its client in
`subscriber_client_ids`. A client that was not on that list got a feed without them, and nobody was
told. Now each answer to its `Subscription` says it, and so do the log, the page of the domain in the
console, `GET /operator/subscriptions` and `ferropix config check`. Who gets pseudonyms does not change
(#1481).

A `[[pseudonym_domain]]` in the file is stored once, and a later change of it in the file does nothing.
The start now logs a warning when the two differ.

## Known, and not in this release

- **A laboratory that corrects each number of its patient to one that nobody has yet stays with the first
  patient** (#1485). In the run the laboratory first sent the national number and the hospital's number of another
  patient of the same name and birth date, and then corrected both. FerroPIX kept the record where it was
  (run 53044954473), and in FerroEHR the laboratory's number still opened the first patient's record, and the
  first patient's number the laboratory's earlier results. v0.0.79 has this too
  ([run 53039353000](https://github.com/FerroHEALTH/FerroEHR/actions/runs/53039353000)). It concerns each site where a
  laboratory sends the hospital's number with its own. After such a correction, look up the laboratory's number in
  the console. When it stands with the first patient, take the record out yourself. A correction to a
  number that another patient has did move the record to that patient in the same run.
- When a source corrects a number, its record stays in the wrong patient if a steward or a source merged
  that patient, also when the merge had nothing to do with the record. The pair waits in the queue: take
  the record out yourself (#1478). v0.0.78 and v0.0.79 have this too.
- Neither the upgrade nor a later Take out asks about a former pseudonym that only records of the first
  patient were there for, although results of the other can stand under it (#1477).
- Without a time zone for its domain, a number that passes to another patient is held by both for up to 26
  hours around the change of day, and ITI-83 answers `409` "pending review". Nobody has to resolve it: it ends
  by itself (#1480). v0.0.79 has this too, and its page says how to name the time zone.

### Added

- "Take out" and "Undo latest merge" open the question whose the results are that were filed while
  two patients were one person, with both patients and the answer. The current pseudonym stays with
  the person the record left until then, and one that the other patient had before goes back to
  them. The operator API names the questions in `questions`, and
  `GET /operator/pseudonyms/questions?ids=` lists them. The undo of an answer opens its question again.
  The third answer, `neither`, reads "A mix of both, or nobody can tell", and each patient of a
  question has their masked `numbers`, which tell twins apart (#1466).
- The messages to a subscriber that gets pseudonyms say which ones can be of two patients and what
  a steward answered, by the `Patient` extension
  `https://ferropix.eu/fhir/StructureDefinition/pseudonym-in-question` (#1470).
- An answer that left a pseudonym at the patient who had it can be given again, under "Same
  patient?", "Answered" (#1470).
- Passing over a message that says whose a pseudonym is asks whether the subscriber is sent the last
  word on each afterwards (`load` in `POST /operator/deliveries/{id}/skip`) (#1470).

### Changed

- The upgrade asks a steward about the pseudonyms that can be of a patient whose record was taken out
  in an earlier version: those made for them or while both were one person, and the current one of the
  first patient, whoever it was made for. What is filed under a former one is shown at neither patient
  until the answer, so count the questions first and answer them the same day ("Upgrading the server") (#1466).
- The upgrade also asks about records that left a person by a corrected number, and tells the
  subscribers which pseudonyms are open (#1470).

### Fixed

- After a record is taken out of a person, or a merge is undone, each of the two patients has a
  current pseudonym of their own at once. After **Take out**, every pseudonym stayed with the first
  patient before and nobody was asked, so a consumer found the results of both there (#1466).
- When a source corrects the number that put its record into a person, the current pseudonym stays
  with the first patient until a steward says whose it is, whoever it was made for: results of both
  can be filed under it. Each of the two has one of their own from then on. The question stands at the
  top of "Same patient?", below the deaths alone, and `ferropix_questions_pseudonyms_current` counts it (#1470).
- **Take out** and **Undo latest merge** ask about every pseudonym that can hold results of both
  patients. An undo gives each patient back what they had before the merge, whichever of the two was
  the survivor. A former pseudonym that can be of either stays with the patient the record left until
  the answer; only one made while the records of both were there is shown at neither (#1472).
- The question whose results these are says when an answer leaves the first patient's record empty,
  and what to do with a mix of both (#1472).
- The question whose a pseudonym is names every patient it can be of. When a second record left the
  same person before a steward answered, its patient was not in the question, and nobody asked about
  them afterwards. `others` in `GET /operator/pseudonyms/questions` has every patient but the first,
  and `whose` in the answer takes the `person` of one of them (#1473).
- When the first patient is erased before a subscriber got the answer that a pseudonym is theirs, the
  other patients are still told that it is not theirs (#1473).
- A pseudonym that was given back no longer leaves its patient without a question when the record it
  was given back by is taken out or moves by a corrected number. As the only one of the patient it
  stays with the person the record left, and a steward says whose the results under it are (#1474).
- A source that corrects a number takes its record out of the wrong patient also when a pseudonym was
  given back to that patient. The record stayed there before, so two patients went on as one (#1474).
- The start logs a warning when a `[[pseudonym_domain]]` in the file differs from the domain the
  store holds. It names the domain, the settings that differ and where to change them. The store's
  settings are used, as before, and `ferropix config check` says so. The warning ends when the file
  states the same settings or no longer has the entry (#1481).
- A subscriber whose feed carries no pseudonyms is told so. Each answer to its `Subscription`
  states it in the extension `subscription-pseudonyms`, in words it can log and without the name
  of a domain. The operator sees it in the log, in `GET /operator/subscriptions`, on the domain's
  page in the console and in `ferropix config check`. Who gets pseudonyms does not change
  ([Pseudonyms](https://ferropix.eu/docs/integrate/pseudonyms.html)) (#1481).

## [0.0.79] - 2026-12-31

**This release concerns every hospital that sends patients under its own numbers, those of a `local`
domain.** Up to v0.0.78 a message about another person under such a number was written over the
patient who has it. Now it waits until a data steward says whether both are one patient. **So
somebody has to answer, also at night, before you upgrade.** Under a number of an `authoritative`
domain, such as an insurance number, more messages are refused than under v0.0.78.

**It also repairs a fault that shows from 1 January 2027** (#1458): when last year's card is sent again after
this year's, the number finds nobody. See the change of the year below.

**You do not have to upgrade tonight.** This release needs a data steward who answers, also at night.
Without one, stay on v0.0.78 over the change of the year, and do what [its
page](https://github.com/FerroHEALTH/FerroPIX/releases/tag/v0.0.78) asks for 31 December and 1 January:

- send no batch that repeats last year's dates once the new ones are in;
- run the query of that page on 31 December and on 1 January;
- have the source send each patient it lists unchanged, with the new period and a new EVN-2. The number
  then finds them again (tried on v0.0.78, runs 52888516959 and 52889359752).

Until you upgrade, v0.0.78 still writes another person over the patient who has a hospital's own number.
Upgrade when the steward is named.

**Do you run FerroBRIDGE? Let one person answer in both, in FerroPIX first and then the same in
FerroBRIDGE.** FerroBRIDGE asks its own operator about such a message as well, and it does not know what a
data steward answered here. When somebody says "same patient" there on a result that waits, before "one
patient" here, that result goes into the record of the first patient, also when it is of the second person
(read in the code of v0.0.50). Said on a registration, it does no harm: the entry there is `parked` with the
reason `feed-refused` until the answer here, and nothing of the second person is stored (run 52902172352 of
FerroBRIDGE, with its code after v0.0.50). What got `AE` has to be sent again. The [upgrade
page](https://ferropix.eu/docs/operate/upgrades.html) has each case.

**Before the upgrade:**

1. **Say who the data steward is.** It is somebody who can look in the source system or ask the
   ward. Say also who answers at night and at the weekend. The
   [steward guide](https://ferropix.eu/docs/operate/steward-guide.html#same-patient) tells how.
2. **Say who reads the list and the gauges.** **Same patient?** in the console lists what waits,
   deaths first. Set an alarm on `ferropix_questions_deaths` above 0, and on
   `ferropix_questions_open` and `ferropix_questions_oldest_age_seconds`.
3. **Count the work.** The [upgrade page](https://ferropix.eu/docs/operate/upgrades.html) has two
   queries over your own store: how often a number got another person, by month, and in which
   records. A pair can also be a correction.
4. **Have your interface engine report the warning.** Over HL7 v2 a message that waits is answered
   with `AA` and an ERR segment: severity `W`, code `207`, `kept-for-data-steward` in ERR-5 and a
   text that begins with "not yet in the index, kept for a data steward". **That `AA` does not mean
   done.** An engine that reads MSA-1 alone sees no difference. Do not send the message again. Over
   ITI-104 the answer is `422` with the same code, and the message is kept all the same.
5. **Say who reads the refused messages each day.** Under an `authoritative` number a refused message
   is not kept, and nobody in FerroPIX is told, also when it reports a death (#1443).
6. **Tell the desk that registers deaths:** a death with another first given name, birth date or
   national number is not written at once. Send the correction first, then the death in a new message.
7. **Have the systems that register an unknown patient or a newborn send the name with the use
   `temp`,** `TEMP` in XPN-7. Then the real name is taken in the ordinary cases.
8. **Back up the store.** Two migrations run at the start: one makes the tables for what waits, one
   gives the rights on them. A rollback to v0.0.78 needs this backup.

**The change of the year, for the numbers of an `authoritative` domain:** a message that was sent before the
upgrade and is repeated after it was not tried; in the code, the period v0.0.78 stored counts like one
that v0.0.79 stored. Up to v0.0.78 last year's card,
sent over HL7 v2 with a new EVN-2 after this year's, replaced the new period, and from 1 January the
number found nobody (#1458). Now the new period stands and the source gets a warning. The upgrade
repairs no number that ended this way: the [upgrade page](https://ferropix.eu/docs/operate/upgrades.html)
has a query that lists them. Have the source send each patient unchanged with the new period and a new
EVN-2.

**On the day:**

- **Stop every replica of v0.0.78 before the first one of v0.0.79 starts.** An older one still writes
  another person over the patient, and the new one cannot see that it runs.
- Upgrade the console with the server: the list and the answers are in it.
- Open **Same patient?** a few times on the first day, and answer the deaths first.

**When the data was mixed before the upgrade:**

- **The upgrade repairs nothing and asks nothing by itself.** A patient who was written over stays so.
  The second query of the upgrade page finds the ones who had another first given name and birth date.
- **The next message of the patient who had the number first waits,** since the number now shows the
  other one. When the papers say that the number is theirs, "one patient" gives it back to them,
  with the pseudonym it always had. The other person then needs a number of their own. "Another
  patient" is wrong here: the rightful patient is refused from then on, until you undo it.
- **Does the other person have a record of their own, under their national number, from another source?**
  Then both became one person, and "one patient" is refused as long as they are. **Undo the merge that
  joined them first,** with **Undo latest merge** on the page of the person, and then answer: each has their
  own records and pseudonym again. Go by the time of the merge: the dialog can
  show one name twice. Do not take a record out instead: the first patient can then be left with the other
  one's pseudonym. The [steward
  guide](https://ferropix.eu/docs/operate/steward-guide.html#same-patient) has the steps.
- **What other systems stored in between stays where it is.** Look at what is linked to both, and in
  the systems that asked FerroPIX, such as the openEHR record.

**Known faults in this release:**

- **"One patient" that joined another person takes two steps to undo** (#1460): the merge first, and then the
  answer. The undo of the answer is refused until then. The page says above both persons whom "one patient"
  can join. What other systems stored between the answer and the undo of the merge can be in the record of
  the wrong one of the two, and FerroPIX does not move it. When a record was taken out first, the other
  patient keeps a new pseudonym. Until what was filed under the old one is moved, a system that asks for
  them finds an empty record: their earlier results, allergies and medicines are still under the old one.
- **After a wrong merge use Undo latest merge, not Take out:** Take out leaves the other person's pseudonym
  with the first patient, and a system that reads what is filed under former pseudonyms can show the other
  person's record (#1466, read in the code).
- **Two children who wait for a steward are joined at the next message after their fifth birthday, and
  nobody is asked** (#1421). A steward looks in the queue of pairs for children who turn five soon and
  decides each pair before that day: "not a match" when they are two, such as twins. When it has
  happened, undo the merge or take the record out on the page of the person.
- **Under an `authoritative` number a message with another given name and another birth date is refused
  and not kept,** and so is a death with one difference (#1443). A system that repeats the death in
  every message cannot send the correction without it: somebody has to send the correction by hand.
- **A death that one source states can be hidden by another source's later change** (#1420). Look at the
  records of the patient, not only at the answer. An XCPD answer never states a death (#1422).
- **An unchanged repeat of one hospital's record brings back what another removed,** such as an old
  address (#1382).
- **Not every second person under a hospital's own number is caught:** twins, or a father and son with
  one given name, of whom one never had a national number in a message; a message without a name or a
  birth date; and a person who is sent one change at a time.
- **Without periods a next patient who shares the given name or the birth date is written over the one
  before,** with a warning at the field that changed, and with none when both are the same (#1432).
- **Over ITI-104 an old request that is sent again can take a last day away** (#1437).
- **One last day replaces another without a warning** when FerroPIX does not know which message is the
  later one, as after an ITI-104 request (#1459).
- **Three rarer orders of messages:** a next period that has not begun is lost after a later message
  without days (#1439); an old message with a former name, sent again after the last day, begins a
  second patient (#1440); a last day alone that a former patient had too decides for the wrong one
  (#1435).
- **A patient without a full birth date or a given name** cannot be corrected under a number that was
  removed or passed on (#1417, #1433), and a late message without a full birth date can put a former
  patient's name on the present one (#1431).
- **A merge under a number that was removed once** does not ask whose it is (#1430).
- **Twins can still become one patient** when their records arrive more than 180 days after the birth
  (#1384).
- **The next holder of a number whose record was merged away is refused** (#1381).
- **A change of a domain's time zone leaves the days the store already read** (#1380).
- **Messages that already waited when a subscription reached its `end` still go out** (#1396).
- **`$match` calls a patient `certain` on little.** Have a person look before a system acts on it (#1239).

Most of these were found by reading the code, and no run shows them.

**For who builds on the crates:** `ihe-iti` 0.46.1 and `nl-generic-functions` 0.46.0.
`SourceError::Rejected` of `ihe-iti` has a new field, so code that names its fields does not compile
until it is changed.

### Added

- **Same patient?** in the console lists the messages that may be about another patient, shows both persons side by side, and takes one patient, another patient or the undo, with a reason. The operator API has it under `/operator/questions`, a message that reports a death says so with its day and stands first, the overview counts what waits and how many of them report a death, and `/metrics` has `ferropix_questions_open` and `ferropix_questions_oldest_age_seconds` (#1428).
- The upgrade page has two queries over your own store: how often a number of a hospital got another person, by month, and in which records (#1450).
- Each `422` of ITI-104 says why in `OperationOutcome.issue.details`, by a code of `https://ferropix.eu/fhir/CodeSystem/feed-refusal`, among them `kept-for-data-steward` and `said-another-patient`. The acknowledgment of ITI-8 has the same code in ERR-5. The texts stay as they were (#1453).
- The `CapabilityStatement` states with the extension `https://ferropix.eu/fhir/StructureDefinition/number-holder-kept` that a message about another person is never written over the patient who has the number. Stop every replica of an older release before the first new one starts (#1453).
- `ihe-iti` 0.46.1: `SourceError::Rejected` has the codings of a refused feed, `pixm::refusal::FeedRefusal` reads those of a FerroPIX and `pixm::refusal::NumberHolder` reads the statement. A server answer takes a coding with `Answer::coded`. `nl-generic-functions` 0.46.0 takes this `ihe-iti` (#1453).
- The metrics have `ferropix_questions_deaths`, the open questions with a message that reports a death, and `ferropix_questions_oldest_death_age_seconds`, how long ago the oldest was asked. Set an alarm on the first above 0 (#1456).
- **Same patient?** says above both persons whom "one patient" can join by a national number of the message: how many records, from which sources, and whether both have a pseudonym. `GET /operator/questions/{id}` has it in `joins`, and the read is recorded for each person it counts (#1460).

### Fixed

- A message that differs from the patient who has the number in two of the first given name, the birth date and the national number is no longer written over that patient under the numbers a hospital gives itself, those of a `local` domain. A second person took the place and the pseudonym of the first there. The message now waits, sealed, until a data steward says whether both are one patient. HL7 v2 answers `AA` with a warning that it is not yet in the index, and ITI-104 `422`. A message that the patient died waits when one of the three differs from the living patient who has the number. Twins, or a father and son with one name, without two national numbers, and changes sent one at a time are not caught, apart from such a death. Read [the upgrade page](https://ferropix.eu/docs/operate/upgrades.html) first: somebody has to answer (#1428).
- A last day of a number that arrives over HL7 v2 after a newer message without days is stored. It was dropped and the source was not told, so the next patient could be written over the one before. When the period held has no time, the late one is not stored, and the answer now has a warning (#1438).
- The quickstart starts on Linux with its commands as written. They wrote the
  secret files as `0600`, which the server (uid 65532) could not read. The
  files are now `0644` in a `./secrets` directory only you can open (`0700`).
  In a directory where the start failed, run `docker compose down --volumes`
  and then the commands of the page again: the database made its role without
  a password (#1445).
- With rootless Podman the quickstart's console step no longer fails: it
  leaves the running services as they are (`--no-recreate`) (#1445).
- A second name or an initial in common no longer lets another patient be written over the one who has a number. "Mira" and "Ilse M." with another birth date counted as one, in every domain. Such a message now waits for a data steward under a number a hospital gives itself, and is refused under an `authoritative` one, such as a national number (#1447).
- A message that a patient died is no longer written on a living patient who has the number and differs in the first given name, the birth date or the national number: one difference is enough. Under a number a hospital gives itself it waits for a data steward, and under an `authoritative` one it is refused with `AE` or `422`, which says to send the correction first and then the death (#1448).
- "One patient" on a message that waits says why it is refused, with what helps, in the console and as the problem `message-refused` or `retired`. It was answered with `500` and no reason. Nothing is changed by a refused answer (#1449).
- The undo of "one patient" stores what the source sent in the meantime about the patient who is back, and ends its question. That question asked whether a patient is the same as themselves, and "another patient" deleted the message, which could be a death (#1451).
- The last day of an old card, sent again after the new period, no longer replaces it. Over HL7 v2 with a new EVN-2 the number then found nobody, and before the first day of the new period the answer had no warning. The new period stands, and the source gets a warning (#1458).
- "One patient" and its undo are refused with the problem `still-one-person` while the other patient would stay in the person, by the merge the answer made or by a record of their own. The steward undoes that merge first, and each patient has their own records and pseudonym again. It was answered as done while two patients stayed one person (#1460).

## [0.0.78] - 2026-12-30

**This release concerns a hospital that sends patients under a number of an `authoritative`
domain, one that can end or pass to another patient, such as an insurance number.** Under such a
number a message about one patient was still written over another in some orders of messages. It is
now refused, or begins a patient of its own. **So a source sees more refusals than under v0.0.77,
and some corrections need two messages.** A few orders are still open: see the known faults.

**Not repaired: under your own patient numbers, those of a `local` domain, a message about another
person is still written over the patient who has the number** (#1428). When a system sends Ilse
under the number of Mira, Mira's record, with her pseudonym, then states Ilse. No message is
refused there. The source gets a warning in an answer that is otherwise a success:

- **Watch for it.** Over ITI-104 it reads `the given name of this record was changed: if the message
  is about another patient, it was written over the one who had the identifier; check the identifier,
  send that patient again, and this one under their own identifier`, or the same with `the birth date
  of this record was changed` or `the family name and the birth date of this record were changed
  together`. Over HL7 v2 it is in ERR-8 beside `AA` and begins `the given name of this record was
  changed; if it is another patient`, or the same with `the birth date of this record was changed` or
  `the family name and the birth date were changed together`. Have somebody compare each such
  patient with the source: a newborn who gets a name has the warning too, and so has a corrected
  birth year. Another birth date in the same year with the same names has none.
- **Never give a used number to another person.**
- **Did it happen?** Send the patient who had the number again, and the other one under a number of
  their own. Then let a steward look at what both patients are linked to, and look in the systems that
  asked FerroPIX in between, such as the openEHR record: what they stored for the second person can be
  in the record of the first.

Do you come from a release before v0.0.77? Then do what its section below asks as well.

**31 December and 1 January, for the numbers of an `authoritative` domain:**

- **Until 31 December is over, whichever release you run:** do what v0.0.77 asked. List the
  numbers that end, and have the source take away each last day that is no real end: the patient
  unchanged with the first day and no last day. The upgrade changes no last day that is held.
- **From 1 January, whichever release you run:** a number whose last day is over no longer finds
  the patient. A patient sent unchanged, with the new period, the old one or none, stays one
  patient, and with a new period the number finds them again. A changed name, birth date or sex
  begins a second patient who waits for a steward, unless the message states the period sent
  before. So send the patient unchanged with the new period first, then the change. A patient
  without a full birth date or a given name is not kept that way: send their new period before
  the last day is over.
- **You upgrade before midnight:** a correction of a last day over HL7 v2 needs a new EVN-2. The
  answer to a last day that is taken away can have a warning. When you do it on purpose, that is
  expected: do not send the last day again.
- **You upgrade after midnight:** the upgrade changes no last day that is held. Until then the
  rules of v0.0.77 hold: under a number of an `authoritative` domain without a last day, a next
  patient born in the same year, or with the same given name, is written over the one before. Compare
  the patients whose audit record names a changed given name or birth year with the source. After the upgrade a last day alone, such as 31 December for
  everybody of one insurer, no longer says who the patient is under a number that another patient
  had or that was removed once.

**Before the upgrade:**

1. **Back up the store.** Two migrations run at the start. One adds a column and marks the numbers
   that were removed once. In our measurement it took 2.3 s at most for 100,000 marks in 100,000 records with a million
   recorded actions; feeds wait meanwhile. No scoring field is rewritten.
2. **Run two queries** of [Upgrading the server](https://ferropix.eu/docs/operate/upgrades.html):
   the patients whose number another patient had before and of whom no first day is held, and those
   whose number was removed and sent again. Their next correction is refused until the source has
   sent them unchanged with the first day of the number. Do this before or right after the upgrade.
3. **Look at EVN-2 of each HL7 v2 source:** the time the change was entered, to the minute at
   least, the same when a message is sent again and new when it corrects something. Two systems that
   feed one domain need clocks that agree.
4. **Upgrade the console with the server.** The trail has a new `kind`, `correct-number`.

**After the upgrade a source is asked for two messages under a number of an `authoritative` domain
when:**

- the given name and the birth date both change, also within one birth year: first the new name,
  then the new birth date;
- a patient whose number was removed once, or belonged to another patient before, changes and the
  message does not state the first day that is held: first the patient unchanged with the first day,
  then the change with that same day. A marriage is such a change.

Nothing is stored of a refused message, so have somebody read the refusals in the first days. New
warnings are at an older period that is not taken, at a last day that is taken away, and at another
birth date beside another family name.

**Known faults in this release:**

- **A death that one source states can be hidden by another source's later change** (#1420). It is
  known and not repaired: look at the records of the patient, not only at the answer. An XCPD answer
  never states a death (#1422).
- **An unchanged repeat of one hospital's record brings back what another removed,** such as an old
  address (#1382).
- **Under a number of a `local` domain a message about another person is written over the patient who
  has it** (#1428): see above.
- **Without periods a next patient who shares the given name or the birth date is written over the
  one before,** with a warning at the field that changed, and with none when both are the same
  (#1432). Have your sources send the first and the last day of each number.
- **Over ITI-104 an old request that is sent again can take a last day away,** since a request says
  no time. The answer has a warning (#1437).
- **A last day that arrives over HL7 v2 after a newer message without days is dropped, and nobody is
  told,** while FerroPIX holds no period with a time. Send it again with a new EVN-2 (#1438).
- **Three rarer orders of messages:** a next period that has not begun is lost after a later message
  without days (#1439); an old message with a former name, sent again after the last day, begins a
  second patient (#1440); a last day alone that a former patient had too decides for the wrong one
  (#1435).
- **A patient without a full birth date or a given name** cannot be corrected under a number that was
  removed or passed on (#1417, #1433), and a late message without a full birth date can put a former
  patient's name on the present one (#1431).
- **A merge under a number that was removed once** does not ask whose it is (#1430).
- **Twins can still become one patient** when their records arrive more than 180 days after the birth
  (#1384). Two children who wait for a steward are joined at the next message after their fifth
  birthday, with nobody asked (#1421): decide such pairs before that day.
- **The next holder of a number whose record was merged away is refused** (#1381).
- **A change of a domain's time zone leaves the days the store already read.** Send those patients
  again (#1380).
- **Messages that already waited when a subscription reached its `end` still go out.** To stop it, end
  it yourself with `POST /operator/subscriptions/{id}/end` (#1396).
- **`$match` calls a patient `certain` on little.** Have a person look before a system acts on
  `certain` (#1239).

Most of these were found by reading the code, and no run shows them.

### Fixed

- `ihe-iti` 0.45.8: the ITI-93 reader completes a relative reference of a link to a `RelatedPerson` with the server that the `fullUrl` of the entry names (FHIR R4, resolving references in Bundles) (#1348).
- A relative reference to a `RelatedPerson`, such as `RelatedPerson/1`, is no longer served as if FerroPIX held that person. Two hospitals can both send it, for two mothers. It is completed from the `fullUrl` of its ITI-93 entry when that is an `http` or `https` address. Otherwise the link is not stored, and a `warning` asks for the full URL. A reference to one at `public_base_url` is not stored either, since FerroPIX holds no `RelatedPerson`. The message is accepted as before. A relative reference stored by an earlier release is not served any more. A source that sends such a patient again over ITI-104 leads once more with that message, so an address or a contact that another source removed since can come back once (#1348).
- Two children of one birth who wait for a steward no longer become one patient through a third record. A record that fits both, such as one loaded more than 180 days after the birth under "Baby girl", joined them; it now joins neither and waits too, unless it carries the own number of one of them. That holds when any of them is sent again, and after a steward said that the two are two patients. Two children under five years who share a number and a first given name, and differ in the second, such as "Maria Ada" and "Maria Eva", wait as well (#1384).
- A source that corrects the number of another source no longer makes two children one. A laboratory that sent the hospital's number of the wrong twin, and then the right one, joined both twins, also when they were called Ada and Eva. Its record now leaves the first child for the second, and nothing else moves. Any other number of that domain takes the record away from its child too, also a typing error, or a new hospital number that is sent before the merge: the pair waits in the queue, the trail says `correct-number`, and the right number brings the record back at once. A patient whom a source or a steward merged keeps the record. A girl and a boy with the same order of birth are no longer joined through a record without a sex. Who reads `kind` in the operator API's trail finds a new one, `correct-number` (#1384).
- Under a number of an `authoritative` domain a late message, or one about the next patient, is no longer written over the patient who has a number that another patient had before (#1416) or that was removed once (#1418). A change is taken when the message states the first day held of the patient, a last day alone being no proof under such a number, and does not match an earlier version of a former one. Any other is refused with a text that says what to send: the patient unchanged with the first day, then the change, or for the next patient first the one who has it with the last day. Under a number that nobody else had, the last day of a card that is sent on after it stays with the patient, also with a marriage or a corrected birth date. A number listed with its old last day alone beside its new period begins a second patient when something else changed (#1414).
- The first and the last day of the number a record is fed under have an order of their own over ITI-8. An older message, by EVN-2, never changes them, and its Source is now told so in a warning. A newer one with the first day alone takes the last day away, also after a later message that stated no period. A message that says no time, as every ITI-104 request does, still takes a last day away with the first day alone, and the answer now has a warning. A number that was removed before the upgrade and sent again counts as removed once, as far as the store holds the record of the removal (#1415).
- Under a number of an `authoritative` domain a message with another given name and another birth date than the patient who has the number is refused, also when the two dates are in one year. Up to v0.0.77 the year alone was compared, so a next patient born in the same year was written over the one before. Dates are compared in what both state. Another family name together with another birth date is stored, and the source gets a warning at both fields (#1419). A name with the use `temp` or `anonymous`, such as "Baby girl", is no given name: the child gets its name and a corrected birth date in one message when the two dates are at most 7 days apart, also across New Year, with a warning at each. Up to v0.0.77 any birth date of the same year was stored and none of another year. A name with another sex is refused, also on the same birth date, so a twin brother is no longer written over his sister. An adult under the number of a nameless child is refused, and a named patient does not become a nameless one with another birth date (#1427).

## [0.0.77] - 2026-12-30

**This release concerns a hospital that sends patients under a number that can end or pass to
another patient, such as an insurance number.** A late message about the former patient is no
longer written over the next one. **Before 31 December ends, look at the numbers whose last day
it is: a last day that was sent once now stands.** Nothing changes for a hospital that never
gives a number twice and sends no first or last day with it, nor for the numbers of a `local`
domain, such as your own patient numbers.

Do you come from a release before v0.0.76? Then do what its section below asks as well. Such a
store holds no last day yet, so the query below runs only after the upgrade.

**Before the upgrade:**

1. List the patients whose number ends within a month or has ended: the first query of
   [Upgrading the server](https://ferropix.eu/docs/operate/upgrades.html), on the store of
   v0.0.76. From the day after its last day a number no longer finds the patient, and a message
   without a period that changes the name, the birth date or the sex begins a second patient.
   Up to v0.0.76 the next message without a period took the last day away.
2. Is a last day no real end, such as the expiry date of a card that was sent once at the
   admission? Have the source send that patient unchanged with the first day and no last day:
   `Patient.identifier.period` with `start` alone, or CX-7 filled and CX-8 empty. Then have it
   leave the expiry date out.

**We warned of four ways in which a patient could be written over (#1412). Now:**

1. **An old message about the former patient with a period of now** changes nothing of the next
   patient. It is refused with `422` or `AE`, and the answer says what to send.
2. **A number that was freed with a removal** passes on to the next patient, who gets a record
   of their own. A late message, a second removal and a late merge are refused.
3. **An ITI-8 message with an earlier event time** about the former patient is refused, and
   brings no death to the next one.
4. **A last day** is no longer lost to a message without a period. When FerroPIX never had it,
   as after a restore from an older backup, the next patient is refused only when both were
   sent with a first day, and not the same one, or when the given name and the birth year both
   differ. Send the former patient with the last day first.

A few orders of messages are still open: see the known faults.

**After the upgrade:**

1. **A number given to another patient before this release is not protected**, and neither is
   one that was removed and then sent for another patient. The store holds one record for the
   two, so a late message about the first patient can still be written over the second.
2. **Look for patients this has happened to.** The same page has the queries, and names the
   audit records to look at: those whose `outcomeDesc` names a given name or a birth year,
   written since v0.0.76. Compare each patient with the source, and have the source send the
   patient who has the number now again.
3. **Do you remove numbers (`remove_patient`, off by default)?** Once another patient, or the
   same one with a change, is sent under a removed number, a later change of the name, the
   birth date or the sex is refused until the source has sent that patient unchanged with the
   first day of the number.
4. **Does a source send first days?** A new first day together with a changed name, birth date
   or sex is refused. Send the patient unchanged with the new first day, and then the change.

**Known faults in this release:**

- **Without periods a next patient cannot be told from a correction,** and is written over the
  former one unless the given name and the birth year both differ. The source gets a warning
  when either changes, and none when both are the same (#1419). Have your sources send the
  first and the last day of each number.
- **Four orders of messages can still have one patient written over another:** an old message
  after a removal when both began on the same day (#1414), an old message with the first day
  alone after one with the last day (#1415), a changed message about the former patient
  between their last day and the next patient (#1416), and a late message between a removal
  and the next patient (#1418). They were found by reading the code.
- **A patient without a given name or a full birth date is refused after their number was
  removed,** until the source sends a period (#1417).
- **Twins without a name can still become one patient** when their records arrive more than
  180 days after the birth, or through a third record (#1384).
- **The next holder of a number whose record was merged away is refused.** Nobody is
  written over, but that patient cannot be fed under the number (#1381).
- **A change of a domain's time zone leaves the days the store already read.** Send those
  patients again (#1380).
- **An unchanged repeat of one hospital's record brings back what another removed,** such
  as an old address (#1382).
- **`RelatedPerson/1` of two hospitals reads as one person** in the answers, since a
  relative reference is given back as it was sent (#1348).
- **Messages that already waited when a subscription reached its `end` still go out,**
  without a limit in time when the subscriber was down. Nobody is told that the
  subscription ended: its `status` stays `active`. To stop it, end it yourself
  with `POST /operator/subscriptions/{id}/end`: from then on it hears of erased patients
  alone, for 7 days at most (#1396).
- **`$match` calls a patient `certain` on little.** A family name and a birth date are
  enough when nothing else is stated. Have a person look before a system acts on `certain`
  (#1239).

### Added

- A steward or an administrator has an erased number taken again with `POST /operator/erased-numbers/accept`, for another person or for the same patient, with a reason. The acceptance is in the audit trail and in the journal of erasures, so a restored backup does not refuse the number again (#1352).
- A PMIR subscription that an administrator ends, or whose criteria name an erased patient, still takes the deletions of an erasure, for 7 days at most (GDPR Art. 19), and hears of nobody who stays. An erasure ends such a subscription by itself and is refused no more. A subscriber that deletes its own is sent nothing from then on (PMIR 1.6.0 §2:3.94.4.5). Whoever is not told is named in the answer and in the audit trail (#1352).

### Changed

- `ferropix erasure replay` tells every subscriber and HL7 v2 consumer of the erasure again, and says whom you tell yourself: one that was away at the erasure lost its message with the restore (#1353).

### Fixed

- A subscriber is sent nothing after its PMIR subscription ended or was disabled, also when the sender had taken its message with others and not sent it yet (PMIR 1.6.0 §2:3.94.4.4 and §2:3.94.4.5). Before, such a message still went out, up to some minutes later. A subscriber that moves to another `endpoint` gets such a message there, where before it went to the old address with the headers of the new one. A message that is being sent at that moment cannot be called back (#1363).
- A late or repeated message about a patient whose number passed on is never written over
  the patient who has the number now, in ITI-104 and ITI-8. A period of now counts as the
  present patient's when it is the one sent before, or begins after the last day of the
  former one while no other first day is held. A number that was removed passes on to another
  patient, who gets a record of their own, and a removal or a merge that is sent again leaves
  that patient alone. An older ITI-8 message about somebody with another given name and birth
  year is refused. A number that was given to a second patient before this release is not
  protected: the store holds one record for the two (#1412).
- A last day that was sent stands until a message states another period. A message without a
  period took it away, and the next patient was then written over the one before. The Source
  gets a warning when it sends the number without a period after its last day. From the day
  after it the number no longer finds the patient, and a message without a period that changes
  the name, the birth date or the sex begins a second patient. The book's upgrade page has a
  query for the numbers that end soon, and says how to take an end away (#1412).
- A patient who differs from the one who has the number, both with a first day and not the
  same one, is refused with `422` or `AE`, and the answer says what to send. That holds for a
  third patient of the number as well, who was written over the second (#1412).

## [0.0.76] - 2026-12-30

**This release keeps two patients apart who could become one, and tells a source what
FerroPIX does not keep of its messages.**

v0.0.75 was tagged and never published. This release holds everything that was meant for it.

- **A patient number that ends stops finding the patient.** Another patient who is given
  the number after that gets a record of their own. Their name was written over that of
  the patient before (#1346, #1374).
- **Two newborns of whom nothing says that they are the same child wait for a steward.**
  A number typed for both could make them one patient (#1350, #1370).
- **After a merge the surviving patient is found by the numbers of both** (#1326).
- **A subscription is sent nothing new after its `end`** (#1396).
- **A source is told what is left out.** The answer stays `AA`, or a success over FHIR,
  with one warning for each number, link or field that is not kept, and one when a message
  changes the given name or the birth year of a patient, as when a newborn gets a name. An
  interface engine that takes any `ERR` for a refusal has to read MSA-1 or ERR-4 (#1321,
  #1325, #1331, #1374).
- **After a restore from an older backup you can give patients their pseudonyms back**
  (#1280).

**At the upgrade:**

1. Stop every server before you start the new release. The first start writes the matching
   fields of every record again, and a v0.0.74 server cannot read them. A large store
   takes longer to start this once.
2. Name the time zone of every authoritative domain whose numbers end or change:
   `time_zone` in `[[domain]]`, such as `Europe/Amsterdam`. Without it both numbers find
   the patient for the hours in which nobody can say which day it is.
3. Run `ferropix matching unconfirmed`. A steward looks at each patient it lists.
4. Have your sources send three groups of patients again: those whose number has an end,
   newborns of a multiple birth, and patients who are not of normal confidentiality. What
   was dropped before this release is not in the store.
5. Look at the patients whose number was given to somebody else before this release. Their
   record can hold the name of the next holder.

**Known faults in this release:**

- **Twins without a name can still become one patient** when their records arrive more than
  180 days after the birth, or through a third record (#1384).
- **The next holder of a number whose record was merged away is refused.** Nobody is
  written over, but that patient cannot be fed under the number (#1381).
- **A change of a domain's time zone leaves the days the store already read.** Send those
  patients again (#1380).
- **An unchanged repeat of one hospital's record brings back what another removed,** such
  as an old address (#1382).
- **`RelatedPerson/1` of two hospitals reads as one person** in the answers, since a
  relative reference is given back as it was sent (#1348).
- **After a subscription ended, messages that were already taken up for sending can still go
  out for some minutes** (#1363).
- **Messages that already waited when a subscription reached its `end` still go out,**
  without a limit in time when the subscriber was down. Nobody is told that the
  subscription ended: its `status` stays `active`. To have nothing more sent, end it
  yourself with `POST /operator/subscriptions/{id}/end` (#1396).
- **`$match` calls a patient `certain` on little.** A family name and a birth date are
  enough when nothing else is stated. Have a person look before a system acts on `certain`
  (#1239).

### Added

- After a restore from an older backup you can give patients the pseudonyms
  back that they had, so a consumer finds their records again (#1280).
  `ferropix pseudonym return --file list.jsonl --steward NAME --reason TEXT`
  says what it would do with each line of a list, and writes it with `--apply`.
  It refuses every line that contradicts another.
  `POST {base}/operator/pseudonyms/return` does one. ITI-83 answers a pseudonym
  given back as the current one while the patient has no other, and with `use`
  `old` beside a newer one. Undoing the merge it is given back by takes it away
  again. The list has to come from the system that kept the pseudonyms: FerroPIX
  cannot check whose a value was.
- `ihe-iti` 0.45.5: `pmir::server::feed::response_with_warnings` writes the ITI-93 response with a `Warning` for what the Registry did not keep of a change it applied. Nothing else changes (#1325).
- `ihe-iti` 0.45.7: `pmir::server::feed::response_with_link_warnings` writes the ITI-93 response with a `LinkWarning` for each `Patient.link` the Registry did not keep of a change it applied. Nothing else changes (#1331).
- The console's page of an identifier domain and `GET /operator/domains/{id}` (`unread`) count the records whose source sent a birth order or a sex FerroPIX cannot read (#1350).
- An identifier domain can name the body that answers for its records (`answered_by`). The erasure of one record of a source (GDPR Art. 17) is built on it and is off: it is mounted under `profile = "development"` alone and asks for `operator.erasure_scope`, which has no default. No release erases a record yet (#1352).
- An erased number is not taken again: once erasing is offered (it is not yet), a source that sends the number of an erased record is refused by ITI-104, ITI-93 and HL7 v2, for `erasure.keep_numbers` after it last sent it. `[erasure]` has a fourth key for it, `number_key_file` (#1352).
- The pseudonym of an erased patient is given to nobody else: `pseudonym return` and `POST /operator/pseudonyms/return` refuse it. An erased number is remembered with the day and not the instant, is forgotten after `erasure.keep_numbers` also while the journal cannot be used, and neither key of `[erasure]` may be the key of the database (#1352).
- A journal of erasures outside the database, for the erasure that is being built (nothing can be erased yet). With `[erasure]` set, a store restored from a backup made before an erasure is not served until `ferropix erasure replay` has done that erasure again. `ferropix erasure new-journal` begins a journal on a store that holds patients. An installation without `[erasure]` notices nothing (#1353).
- A store does not join a journal of erasures that another store began. A new server that is pointed at the directory of another by mistake refuses to start and says so (#1365).
- The review queue says **May be twins** above a pair that may be of two children of one birth, in the side panel and on the page, with the reason, what each record states of the birth, since when FerroPIX knows it, and the numbers of each patient. `GET /operator/candidates/{id}` gives `birth` and `began_at` of each record (#1370).
- `ferropix matching unconfirmed` prints a fourth column, `reasons`: why each person is listed. It also lists the newborns and young children the new rules would have held, and the patients whom a name alone keeps together beside a birth order or a sex that cannot be read (#1370).

### Changed

- The HL7 v2 face runs on `ferrobridge-hl7v2` 0.67.0. What a sender notices: (#1078)
  - A message whose MSH-12 names a version there are no tables of, such as 2.2, is
    answered `AR` at MSH-12. The face reads 2.3 to 2.8.2 and later. It read such a
    message by the tables of another version before.
  - Up to version 2.5.1, a time that says how precise it is (`199904011200^L`) is
    kept at that precision, here April 1999.
  - A name of the type `NOUSE` is kept as an old one.
  - Error 207 in `ERR-3` is called "Application internal error", its name in HL7 v2.5.1
    table 0357.
  - An answer stays in original mode (`AA`, `AE`, `AR`), whatever MSH-15 and MSH-16 say.
  - 0.67.0 changes over 0.66.0 only how results, reports and documents are mapped. The
    face reads none of them, so no answer changes with it.
- With FerroTERM 0.8.6 the HL7 v2 face needs two directories in place of three
  packages: `/usr/share/ferroterm/hl7v2`, which is in FerroTERM's image, and
  FerroBRIDGE's value package. The quickstart does not change (#1078).
- The console runs on laravel-rust 0.6.0 and `@ferrohealth/ui` 0.36.3 (#1315).
- The console believes `X-Forwarded-For` and `X-Forwarded-Proto` of a trusted
  proxy and no other forwarded header. A proxy that passes a client's
  `X-Forwarded-Host` along no longer lets the client choose the host of a
  redirect (#1315).
- The Helm chart runs `ferropix db migrate` in an init container before the server starts, unless `config.db.migrate` is `false`. A long rewrite of the scoring fields is no longer cut short by the startup probe after 150 seconds (#1350).
- An outbound message (ITI-93, ITI-10 or an XCPD answer) no longer keeps what it says of a patient after it was delivered or given up. That stayed in the database for 30 days, sealed. The row still says when it went, to whom and with what outcome for `outbox.retention`. The upgrade empties the messages settled before it. A backup made earlier still holds them (#1351).
- A search (ITI-78) and a match (ITI-119) take about as long as in v0.0.74: 1.03 to 1.05 times as long at the median, measured side by side. A page of several patients reads the periods of the numbers and what a master identity states only for a patient who has them (#1399).

### Fixed

- **`$match` compares the birth order with every record of a person.** A person can hold one record that states a birth order and one that says nothing, once a steward linked the two. An input without an order was still answered `certain` on the silent record, although it may be of the other child. It is `probable` at most now, and `possible` at most when it states another order. An input that states the order of one of the records is graded as before. This holds in ITI-119, in XCPD and in the operator's search. **To check:** a client that sends `onlyCertainMatches` finds such a twin only when it sends the order (`multipleBirthInteger`) (#1308).
- A patient number whose assigning authority (CX-4) gives the name of one domain and the OID of another, without the type `ISO`, is no longer filed under the name. The authority names no domain now. As the sender's own number in PID-3 or MRG-1 it is answered `AE` with code 204, where it was `AA`, and so is a query for it. Beside a good own number it is left out, as any number of an unknown authority. With the type `ISO` the OID decides, as before. When a sender gets this answer, compare the OID it sends with the one of its name in `[hl7v2.namespaces]` (#1320).
- An ITI-8 message is told which of its patient numbers do not find the patient. The `AA` now carries one `ERR` of severity `W` for each, with its place in PID-3 or MRG-1 and never the number: an assigning authority that names no domain in use here (code 204), a number past its last valid day (CX-8), a second number of the sender's own domain, and a further number in the MRG-1 of an A40. It was a plain `AA`. A message without a number in the sender's own domain is refused as before. An interface engine that takes any `ERR` for a refusal has to read MSA-1 or ERR-4 (#1321).
- A number that first comes in the PID-3 of an A40, such as a BSN, now goes to the patient who survives, and finds that patient. It went to the merged record, where nobody was found by it. A second number where a person has one is not added, nor is either of two such numbers in one PID-3, and the sender is told. An undo of the merge takes back the numbers that merge added, also after more merges into the same patient or a repeated A40. For an A40 of before this release, send an A08 of the surviving patient with all numbers (#1321).
- An A40 with more than one pair of patients is refused whole, `AE` with code 100. The first pair was merged and the others were skipped without a word (#1321).
- An ITI-8 message sent again with the same MSH-10 is told again that a number was left out. After you add the missing domain, send it with a new MSH-10 (#1321).
- The source page counts a message that was taken without a number of an unknown domain under "Unknown identifiers", beside the refused ones (#1321).
- An ITI-104 or ITI-93 feed is told which identifiers it did not store or cannot use. Beside the success stands one issue of severity `warning` for each, with its place in the message and never the value: a system that names no domain in use here, an identifier without a system or a value (ITI-93; ITI-104 refuses it), one of an authoritative domain that is `old` or whose period is over, and a second one of the Source's own domain. It was a plain success. For ITI-93 the issues are in the `OperationOutcome` that `MessageHeader.response.details` names, and the code stays `ok`. A feed is refused where it was before (#1325).
- An ITI-104 revision or ITI-93 update that leaves out a number a merge gave the patient, such as a BSN, is told that the record no longer holds the number. An ITI-93 merge is told when the surviving patient does not take a number, as an ITI-104 merge was (#1325).
- An ITI-8 message from a sender that feeds an authoritative domain is told of a second number of that domain that is past its last valid day (#1325).
- After a merge the surviving patient is found by each number the merged patient had, such as a BSN, for an A40 and for ITI-104. Nobody was found by it unless the A40 repeated it. When the survivor has another number where a person has one, the answer warns: `ERR` `MRG^1^1` of severity `W`, or an issue of severity `warning` for ITI-104. A later A08 that leaves such a number out is told that it no longer finds the patient. The undo of the merge gives each number back (#1326).
- `ihe-iti` 0.45.6: the ITI-104 client answers the warnings a Manager writes beside a success, where it dropped them. `Receipt::warnings` gives each as its issue type and the place of the identifier or the link in the `Patient` you sent, never a value or the Manager's text. It is `None` when the answer could not be read whole; the message is applied then too. **To do:** show or log them, since the patient may not be found by such an identifier (#1330).
- An ITI-104 or ITI-93 feed is told of a `Patient.link` of type `replaces`, `refer` or `seealso` that names no record of the same patient here: it is not stored and merges nothing. It was a plain success, and you could take two patients for merged by `replaces`, or the link of a mother to her newborn for kept. Beside the success stands one issue of severity `warning` and code `not-supported` for each such link, with its place and never the reference. A link to a record of the same patient, such as `replaces` after the merge, is told nothing. **To do:** to merge, send the patient that is replaced, with a link of type `replaced-by` (#1331).
- An ITI-93 message that a subscriber answers with `200` and the `MessageHeader.response.code` `transient-error` or `fatal-error` no longer counts as delivered, so you hear of a merge the subscriber missed. After `transient-error` it is tried again like any failed post. After `fatal-error` it is not sent again by itself: the subscription's `status` is `error` at once, the later messages wait behind it, `feed_recipients` is `degraded`, and `GET /operator/deliveries` lists it with the code and the issue types, and without `next_attempt_at`. **To do:** repair the subscriber and `POST /operator/deliveries/{id}/retry`, or pass over the message with `/skip` (#1333).
- The PMIR Registry keeps the `seealso` link of a mother's `Patient` to the `RelatedPerson` that stands for her at her newborn (PMIR 1.6.0 §2:3.93.4.1.2.5). It dropped it. ITI-78, ITI-119 and the ITI-93 messages to subscribers give it back, and an update without it removes it. Only the reference is stored: an identifier or a name beside it is not kept, and a `warning` says so. The link joins nobody, and FerroPIX still serves no `RelatedPerson`. **To do:** send the link on the mother's `Patient`, never on the child's, where FHIR reads it as mother and child being one person. A link sent before this version was not stored, so send those patients again (#1335).
- An ITI-8 message whose PID-30 or PID-24 does not read as yes or no, such as `J`, or whose PID-25 is no number, no longer loses the death or the birth order without a word. It took away what the source had said before, so a deceased patient read as alive again. What was known stays now, and the `AA` names the field by an ERR of severity `W`. PID-24 `Y` is read beside a PID-25 that is no number, so two unnamed twins sent that way stay two patients. **To do:** a death lost before stays lost. If a source of yours sends another code than `Y` or `N` in PID-30, ask it for its list of deceased patients. If one sends a birth order that is no number, look at its twins: they may have become one patient (#1339).
- A patient whose every record its source calls inactive (`Patient.active` `false`) is served as inactive, and `active=true` and `active=false` in ITI-78 find what the answer shows. Such a patient was served as active. While another record of the patient is in use, the patient stays active, and the source is told by a `warning` at `Patient.active` in ITI-104 and at the `Patient` in ITI-93 (#1340).
- The confidentiality a source states of a patient (`Patient.meta.security`, a code of HL7 v3 Confidentiality such as `R` for restricted) is kept and given back in ITI-78, ITI-119 and the ITI-93 messages. It was dropped, and the source was not told. When several sources know the patient you get the strictest code alone, and it survives when a source merges two of its patients. A label of another kind, such as a sensitivity, is still not kept, since everybody who reads the patient would read it; its sender now gets a warning. **A label does not limit who may read the patient in FerroPIX**: the system that shows the patient has to act on it. **To do:** have your sources send patients that are not of normal confidentiality again (#1341).
- The `AA` to an ITI-8 message names a number in PID-2, PID-4, PID-19 or PID-20 that PID-3 does not hold, and a mother's identifier in PID-21, by an ERR of severity `W`: none of them is stored. They were dropped without a word. **To do:** a source that sends a patient number in one of these fields alone has to send it in PID-3 with its assigning authority, or the patient is not found by it (#1342).
- The link to a related person and the general practitioner that only the master identity of a patient states stay in ITI-78, ITI-119 and the ITI-93 messages when another source sends the patient. They were gone from that moment on. What the later record states still leads, and no other element comes from the master identity, so a deleted address, contact or death does not come back. A master identity that is sent again without a change, or with only another link or general practitioner, no longer replaces what a later record states. The upgrade itself sends no message: a subscriber sees it at the next change of the patient (#1343).
- A patient number of an authoritative domain that is sent with an end, `Identifier.period.end` or CX-8, no longer finds the patient of that record from that moment on. It went on finding the first patient, whom the next holder could be joined to. Another source that states the same number without an end keeps it alive. Subscribers and ITI-10 consumers are told of the change. ITI-78 and the ITI-93 messages now carry the `period` a Source stated. The end was not kept before this release: send the patients again whose numbers have one (#1346).
- A number of an authoritative domain whose period has not begun, `Identifier.period.start` or CX-7, is kept and finds the patient from its first moment on. It found the patient at once. When it begins it joins no two patients (#1346).
- A last or a first valid day is a day in the time zone of its domain, a new setting: `time_zone` in `[[domain]]` and in the operator API, an IANA name such as `Europe/Amsterdam`. Without it, it is a day at the offset MSH-7 names, with an hour more on both sides, since the clocks may change before that day. Without either, and that is every date over FHIR, a number finds its patient as long as its day can last anywhere: the old number until 12:00 UTC on the day after its last one, the new one from 10:00 UTC on the day before its first one. It was read in UTC. Name the time zone of every authoritative domain whose numbers end or change. `PATCH /operator/domains/{id}` takes it away with `"time_zone": null`, and tells in `moments_kept` how many numbers keep the moment they had (#1346).
- A CX-7 or CX-8 that is no date is named in the `AA` with code 102. The number was stored as one without that limit, without a word (#1346).
- A sex FerroPIX cannot read no longer replaces the one it knew. The sex keeps two people of one name and birth date apart, such as a boy and a girl of one birth. The `AA` to an ITI-8 message names a PID-8 the terminology server does not translate by an ERR of severity `W`, and the rest is applied. **To do:** ITI-104 answers `422` to a `Patient.gender` other than `male`, `female`, `other` or `unknown`, and ITI-93 refuses that one patient. Let a source that sends another code send one of these (#1347).
- A birth order or a sex FerroPIX cannot read no longer counts as none. Two unnamed twins who share a number and a birth date could become one patient when a source sent such a value for one of them. Such a pair now waits in the review queue, with the `birth_order_unsaid` conflict, or with the new `gender_unread` conflict when the other record states a sex. A PID-25 that is not read ends the order sent before it. ITI-104 and ITI-93 answer a `multipleBirthInteger` below 1, and a birth or sex element without a value, with a `warning`. ITI-78 shows such an element with the `data-absent-reason` `error`. A second given name is no longer compared as the first when the first cannot be read. A birth order or a sex that cannot be read does not keep the records of an older patient apart: it holds only records that began in the first 180 days after the birth, or whose name the source calls temporary. A child known to be one of several still joins only a record of the same order. **To do:** stop every server of an older release before you start this one, because it cannot read the rewritten scoring fields. The server rewrites them once when it starts. Then run `ferropix matching unconfirmed`: it also lists the newborns joined with a record that states such a value, and a steward looks at each. A value an HL7 v2 source sent before this version was not kept, so ask that source to send its newborns again (#1350).
- An HL7 v2 consumer (ITI-10) that you rename or take out of `[[hl7v2.consumers]]` no longer loses the notifications already written for it. They were given up at the next try, with a line in the log alone. They now wait, as ITI-93 messages do, and `GET /operator/deliveries` lists them. Give the name back to have them delivered. **To do:** pass over them if the consumer is gone for good; until then `feed_recipients` is `degraded` (#1351).
- Two newborn twins whose records say nothing of the birth, or that both send "no multiple birth", could become one patient by a number typed for both. Two records of one birth date now wait in the review queue, with the new `unnamed` conflict, when neither has a name of the child's own. The same birth order on both still joins them, and so does the one record's own number in the other. A child under five whose hospital gave it two numbers waits too, with the new `two_numbers` conflict, and a third record that fits both joins neither. ITI-119 grades such matches at most `probable`. A number both patients of one hospital carry, such as their mother's, does not make them one. **To do:** ask your laboratory systems to send the hospital's number of the child, so that a newborn does not wait. Send a birth order only for a multiple birth, never a fixed 1 for every child: two twins who both say 1 become one patient. In HL7 v2 a PID-25 `1` beside a PID-24 `N` is now read as no multiple birth. When a hospital registers a child again, let it send the merge (`A40`) or the old number beside the new one. Run `ferropix matching unconfirmed` after the upgrade (#1370).
- The number of an authoritative domain that a patient is fed under stops finding them when its period ends, `Identifier.period.end`, CX-8 or `use` `old`. It went on finding them for as long as the record stood, also when another patient had the number by then. The record stays, and ITI-78 shows the number as `old` with its `period` (#1374).
- Another patient fed under an ended number gets a record of their own, the two wait for a steward with the `number_passed_on` conflict, and the Source gets a warning. Their name and birth date were written over those of the former holder, so two patients became one. Check the patients whose number was given out again before this release. A patient whose name, sex or birth date changes while the number is renewed becomes two in the same way: list the number twice, with its old and its new period, to keep one (#1374).
- A message under a number that two patients had is refused, `422` or `AE`, when it does not say whose it is: a correction or a removal after the number passed on, the next holder sent before the first day, and a merge of two who do not agree. It was written over the patient who had the number (#1374).
- A message under a number of an authoritative domain is refused, `422` or `AE`, when no given name is the same and the birth year differs from those of the patient who has or had the number, also when that patient was sent without a last day. It was written over them. A patient registered under the wrong person is removed and sent again in ITI-104; in HL7 v2 the book says how (#1374).
- A message that changes the first given name or the birth year of a record is stored with a warning, in ITI-104, ITI-93 and ITI-8, and its audit record names the field in `outcomeDesc`. A mistyped number of a twin, or of a parent and a child of one name, was written over the patient who had it without a word. An interface sees more warnings beside a success: they are no refusal (#1374).
- A pair in the review queue stayed there after its source merged the two records (HL7 v2 `A40`, or ITI-104 with `replaced-by`), and a steward could only answer **Not a match** or put it off. The source's merge now closes the pair, and the page of the merge names it. A pair of the replaced record with a record of another patient stays, and closes once that patient is linked with the record that took its place. **To do:** a pair that such a merge left in the queue before the upgrade stays until the patient is part of another merge. Answer it with **Not a match**: that keeps nothing apart, since the two are one patient already (#1385).
- A PMIR subscriber that states an `end` for its subscription is told of no change after it. FerroPIX kept the `end` and went on sending patients' data. Messages that wait when the end comes still go out, and the `status` still reads `active`: delete a subscription that is to be sent nothing at all (#1396).

## [0.0.74] - 2026-12-26

**First upgrade FerroEHR to 6.0.0-rc17 and FerroBRIDGE to v0.0.44, and only then
FerroPIX.** An answer to ITI-83 can hold two pseudonyms of one patient from this release
on. FerroEHR up to 6.0.0-rc16 and FerroBRIDGE up to v0.0.43 refuse such an answer, and
then do not find a patient who was merged.

- **You run FerroBRIDGE:** wait. On 26 December 2026 its v0.0.44 is not out yet. Stay on
  FerroPIX v0.0.73 until it is.
- **Another system reads your pseudonyms:** ask its maker whether it takes two identifiers
  of one domain in an answer, before you upgrade.
- **You run FerroFED:** it asks for the EHR ids of its members, and those answers do not
  change.

**What this release repairs and adds:**

- **Twins are no longer joined when their birth order differs.** Two newborns who are both
  called "Baby girl" became one patient on a shared number, or on a score with `auto_link`
  on. FerroPIX compares the birth order now. The pair waits for a steward when the order
  differs, and when one record tells of a multiple birth and the two do not both say which
  child it is. **When no record tells of a multiple birth, FerroPIX cannot see it, and a
  shared number still joins the two.**
- **`$match` (ITI-119) no longer calls a twin `certain`** when only one side states the
  birth order.
- **After a merge, a system finds the records of both patients.** ITI-83 answers the
  current pseudonym and, marked `old`, those of the merged persons. A system that holds
  only a pseudonym can ask for the others of the same person in the same domain.
- **FerroPIX starts while its authorization server is not up yet.** Until it has read it,
  FerroPIX is not ready and refuses the tokens of that server. With
  `mode = "introspection"` the authorization server still has to be up first.

**At the upgrade:**

1. Stop every server before you start the new release. The first start writes the matching
   fields of every record again, and a v0.0.73 server cannot read them. A large store
   takes longer to start this once.
2. Run `ferropix matching unconfirmed`. It now also lists the persons that hold the
   records of two children of one birth. FerroPIX does not separate them by itself: a
   steward looks at each one ([A shared
   number](https://ferropix.eu/docs/operate/matching.html#a-shared-number)).
3. Have every source send the birth order of a twin: `Patient.multipleBirthInteger`, or
   PID-24 and PID-25 in HL7 v2. FerroBRIDGE up to v0.0.43 does not pass it on.

**Known faults in this release:**

- **A new patient can lose their pseudonym when you restore an older backup.** A patient
  who was registered after the backup gets another pseudonym, and the record under the
  first one is not found. No command gives the first one back yet (#1280).
- **`$match` can still call the wrong twin `certain`.** This happens when a steward linked
  a record with a birth order to one without, and the question states no birth order
  (#1308).
- **`$match` calls a patient `certain` on little.** With the default weights a family name
  and a birth date are enough when nothing else is stated. No feed joins two patients on
  that alone. Have a person look before a system acts on `certain` (#1239).

### Added

- **A system that holds only a pseudonym finds the others of the same person.** ITI-83
  takes a pseudonym as `sourceIdentifier` when `targetSystem` names its own domain and
  no other, and the client is one the domain names. It answers the current pseudonym and,
  with `use` `old`, those of merged persons, so a reader finds the records made before a
  merge. It never answers a patient number, another domain or a `targetId`, and never
  makes a pseudonym. Every other question with a pseudonym is refused as before (#1300).

### Changed

- **An ITI-83 answer carries the pseudonyms of merged patients too.** Beside the
  survivor's pseudonym it states that of each patient merged into it, with
  `Identifier.use` `old`, so a system finds the record made before the merge. A
  survivor without a pseudonym still gets one on the first ask. **Before you
  upgrade,** upgrade the systems that read pseudonyms: FerroBRIDGE before v0.0.44 and
  FerroEHR before 6.0.0-rc17 take one pseudonym for a patient, and find no merged
  patient any more. Make sure any other reader takes two identifiers of one domain in
  an answer (#1261).
- **`$match` no longer answers `certain` for a twin when only one side states the birth order.** The other record may be of the other child, so such a pair is graded `probable` at most and scores just below `link_at`. This holds in ITI-119, in the operator's search and in the review queue, for a twin of any age, and also when a record says only that there was a multiple birth. **To check:** a client that sends `onlyCertainMatches` finds a twin whose record states the order only when it sends that order (`multipleBirthInteger`). Records that say nothing of a multiple birth on either side are graded as before (#1305).

### Fixed

- **Two decisions of an administrator left no `AuditEvent`.** Trying a waiting
  message at once and passing over it (`POST /operator/deliveries/{id}/retry` and
  `/skip`, since v0.0.71) were in the steward trail alone. Each now writes its
  record in the same transaction. For the time before, read
  `GET /operator/actions`: the two kinds, `retry-delivery` and `skip-delivery`,
  have their word in the console now (#1292)
- **Correct your own security papers if you copied one of these sentences.** The
  book said that a database dump shows no identifier: that holds for a domain with
  `sensitive = true`, the default, and any other identifier is plain in a dump, as
  names, birth dates and addresses are. It said that the PMIR feed reader of
  `ihe-iti` drops every demographic: since 0.45.3 it hands over the name, the
  birth date and the gender. It said that one consumer reads the pseudonyms of a
  domain: since v0.0.71 a domain names several clients (#1292)
- The deployment page named a session store of the console, `store = "sealed"`,
  that the console refuses: its sessions are in its own memory, so a restart signs
  everyone out (#1292)
- **After an upgrade to v0.0.73, look for a subscription that belongs to nobody.** The
  notes of v0.0.73 did not say what follows when its subscriber makes a new one instead,
  as FerroBRIDGE and FerroEHR do: both go on, and every change arrives twice. End the old
  one with `POST /operator/subscriptions/{id}/end`, and first wait until
  `GET /operator/deliveries` no longer lists it, since ending it drops the messages that
  still wait. The book has the steps (#1292)
- **Two children of one birth who are not named yet stay two patients.** Until a child is named, a hospital writes a placeholder such as "Baby girl". Two girls of one birth then agree on the name, the birth date, the gender and the address, and a shared number joined them, or a score where `auto_link` is on. FerroPIX compares their birth order now (`Patient.multipleBirth[x]`, `PID-24` and `PID-25`): two orders that differ are never linked without a steward and never graded `certain`. When one record is of a twin and the other does not say which child it is about, the pair waits for a steward too, and the review queue says why. **To check:** run `ferropix matching unconfirmed` once after the upgrade. It also lists the persons that hold the records of two children of one birth (#1297).
- **A twin of any age waits for a steward until both sources state the birth order.** A source that sends none, or only that there was a multiple birth, no longer links such a patient by itself. Patients that are linked already stay linked (#1297).
- The first start after this upgrade writes the scoring features of every record once, as `ferropix db migrate` does when you run it first (#1297).
- **FerroPIX starts when its authorization server is not up yet.** It ended when an issuer did not answer, so two services that came up together, after a power cut or a restore, could leave FerroPIX down. It now starts, answers `503` on readiness with the new indicator `authorization_server`, and asks the issuer again until it is read. Tokens of that issuer are refused with `503` meanwhile. An issuer that answers and breaks a rule still stops the start, and so does one with `mode = "introspection"` that does not answer (#1299).

## [0.0.73] - 2026-12-25

**This release repairs one security fault and changes no other behaviour. Upgrade every
FerroPIX on which more than one system holds the scope `system/Subscription.cruds`, or on which a
subscription states a `channel.header`.** Advisory: GHSA-rpxp-vxmg-xgjw.

**You have nothing to do beside the upgrade** when no system subscribes to your changes
(ITI-94), or when each subscription was made or enabled under v0.0.72 and none states a
`channel.header`.

**At the upgrade:**

1. Stop every server before you start the new release. A v0.0.72 server beside a new one
   finds no headers and sends without them. Its messages then wait and are tried again.
2. Read `GET /operator/subscriptions` as an administrator. One without a `client_id` was
   made before v0.0.72 and not enabled since. Its messages go on, but nobody can change it.
   - `claimable` is `true`: its subscriber enables it with the endpoint and the headers
     exactly as they were, and it is theirs.
   - `claimable` is `false`: nothing in it shows whose it is, so you give it to its client
     with `POST /operator/subscriptions/{id}/client`.
3. Then change each credential that stood in a `channel.header`, in this order: an old
   subscription is claimed with the old value, and a new one before that is answered `404`.
   A dump made before this release holds the old value in plain text, and another
   subscriber could read it. The subscriber states the new one in an update, or you name
   its endpoint in `[[pmir.feed.consumers]]`, so that no credential stands in a
   subscription.
4. Look in your audit repository for ITI-94 records of one subscription by more than one
   client. Where another client changed one, its subscriber may have missed a merge.

### Security

- **A PMIR subscriber could read, change and delete another subscriber's subscription**
  (GHSA-rpxp-vxmg-xgjw, medium, from v0.0.6 to v0.0.72). ITI-94 asked for the scope
  `system/Subscription.cruds` and not whose the subscription was. A client with that scope
  that knew the id of another one could switch it off, send its messages elsewhere, or read
  the credential in its `channel.header`. No patient data and no pseudonym was open beyond
  what the scope gives. A subscription now belongs to the client that made it, and for any
  other client it is not there (`404`). A token that names no client cannot make one (`403`)
- **The header values of a subscription stood in the database in plain text**
  (GHSA-rpxp-vxmg-xgjw). They are sealed under the store's key now, those on record at the
  first start, and `ferropix db reseal` rewrites them. An answer names the headers and never
  shows a value. An update that states a name alone keeps its value while the endpoint stays
  the same, so a subscriber can write back what it read
- **An administrator says whose a subscription is** (GHSA-rpxp-vxmg-xgjw):
  `GET /operator/subscriptions` lists them, `POST /operator/subscriptions/{id}/client` gives
  one to a client and `POST /operator/subscriptions/{id}/end` ends one. Each decision, and
  each claim by a subscriber, leaves its audit record

## [0.0.72] - 2026-12-25

**Upgrade every FerroPIX that takes HL7 v2 messages, or on which a steward has undone a
merge.** This release ends three faults:

- **A stated death disappeared again.** An ordinary A08 without PID-29 and PID-30 removed
  a death the same source had sent, and one without PID-7 or PID-8 the birth date or the
  sex.
- **A death at a time without a time zone was never kept,** from v0.0.22 to v0.0.71.
- **Two patients a steward had taken apart became one again** with the next message that
  had the same number, name and birth date.

**At the upgrade:**

1. Make a new backup with the command in [Back up and
   restore](https://ferropix.eu/docs/operate/backup.html). A dump made with
   `pg_dump --schema=pix`, as the book said up to v0.0.71, does not restore by itself.
   Nothing is lost in it: create schema `pix` and the extensions `btree_gist` and
   `unaccent` in the new database first, then restore the dump. The page has the
   commands.
2. Ask each HL7 v2 source for its deceased patients, and let it send an A08 for those
   whose death is missing. FerroPIX kept no trace of a death without a time zone. For
   values a later message took away, the page of the [HL7 v2
   face](https://ferropix.eu/docs/integrate/hl7v2-face.html) has a query that lists the
   patients. The upgrade gives no value back by itself.
3. Look in **Merges** for a pair with an undone merge and a later one by FerroPIX, and
   undo the later one. From this release on the two then stay apart. Check the records
   your other systems filed in between: FerroPIX does not move them.
4. Look at each person the overview counts as holding two different numbers. They are
   probably two patients.
5. Let each HL7 v2 source write EVN-2 always with a time zone or never. It orders the
   messages now, and a mix makes one look hours older than it is.
6. Name a client in `subscriber_client_ids` only when its software takes a pseudonym in
   the feed. A subscription made before this release carries none until its subscriber
   enables it again.
7. If you come from v0.0.70 or earlier, do what v0.0.71 asks at the upgrade as well. Its
   renamed `consumer_client_id` is an ordinary unknown key now, so the server no longer
   names the replacement, `consumer_client_ids`.

### Added

- An operator finds the persons who hold two different numbers in a domain that
  gives a person one, such as a national or a social security number: the
  overview counts them, the persons list filters on them, and a person's page
  names the numbers first, with the sources that state each one and the two ways
  to repair it. A store from before v0.0.69 can hold such persons, and a source
  can still make one by its own merge or by changing the number of a linked
  record. **For a client of the operator API:**
  `GET /operator/persons/two-numbers`, `two_numbers` on the persons list and its
  posted filter, and `conflicts` on a person (#1244)
- A steward takes one record out of a person when no merge put it there: **Take
  out** on the person's records, or `POST /operator/persons/{id}/separate`. The
  record gets a person of its own, the subscribers are told, and no message joins
  the two again (#1255)
- **The PMIR feed can carry a patient's pseudonyms to the record store that uses
  them.** Name the store's client in the new list `subscriber_client_ids` of a
  `[[pseudonym_domain]]`, in the operator API or in the console. Its
  subscriptions then get the pseudonym with every change of the patient, when one
  is made, and once those that exist already. Nothing is sent until you name a
  client, and every other subscriber gets the messages it always got. Name a
  client only when its software takes a pseudonym in the feed. **A subscription
  made before this release** carries none until its subscriber enables it again or
  makes a new one, because FerroPIX now keeps which client made it (#1262).
- A number more than five patients hold, such as one typed when the patient's own
  is not known, says nothing about any of them any more: it links nobody, puts
  no pair in the review queue and does not contradict a patient's real number.
  The overview shows it once, with its holders. It counts again within an hour
  after its sources corrected it. `GET /operator/persons/shared-numbers` lists
  these numbers, and the persons list filters on one with `shared_number` (#1273)
- `ihe-iti` 0.45.4: `Feed::from_resource` reads an ITI-104 message from a
  `Patient` in the JSON object model, for a face of another standard that maps
  its message to one. It is held to what `Feed::from_update` holds a body to (#1275)

### Changed

- FerroPIX takes any number a source sends. A BSN that is not nine digits or
  fails its check digit was refused with `422` and is now stored as stated.
  Spaces, dots, dashes and a dropped leading zero still make no difference (#1254)

### Removed

- `consumer_client_id` of a `[[pseudonym_domain]]`, which v0.0.71 replaced by
  `consumer_client_ids` and refused by name, is an unknown key now (#1259)

### Fixed

- **A merge a source sent can always be undone.** When a source merged a number
  FerroPIX never had, or two numbers that were one person already, there was no
  merge to undo, and the number stayed with the other person for good. Such a
  merge is now listed like any other. Its undo lets a number FerroPIX already
  had stand on its own again, and removes a number it knows from the merge
  alone, so the source's next message adds it as a new patient. In the operator
  API `merged` is absent for such a merge, a revert answers how many
  identifiers it removed in `removed`, and its preview names them in
  `removes`. Merges of this kind made before this release are found when the
  store is migrated (#1268).
- **A source that feeds a merged number is told who can help.** The feed is
  refused as before, and the ITI-104 and ITI-8 refusals now name the merge,
  which a data steward can undo (#1268).
- **An HL7 v2 feed message no longer takes away what it leaves out.** Since
  v0.0.4 an A08 without PID-29 and PID-30 removed a death the same source had
  sent, and one without PID-7 or PID-8 the birth date or the sex. A field left
  empty now keeps its value and `""` deletes it, as HL7 v2 has it. PID-30 `N` ends
  a death. An upgrade gives no lost value back: the page of the HL7 v2 face has a
  query that lists these patients, for whom the source sends an A08 (#1275)
- **A death whose PID-29 has a time and no time zone was lost,** and PID-30 with
  it, from v0.0.22 to v0.0.71. It is now kept, by its day. Before v0.0.22 no death
  was read from an HL7 v2 message. FerroPIX kept no trace of these, so ask each HL7
  v2 source for its deceased patients and let it send an A08 for them (#1275)
- An older HL7 v2 message that arrives after a newer one, by EVN-2, takes nothing
  newer away and still gives what only it states (#1275)
- A PID-29 that is no date is refused with `AE` (#1275)
- The audit trail names an undo FerroPIX completed at its start as the system's and
  no longer as a person's decision (#1277)
- **FerroPIX no longer joins two patients again that a steward took apart.** After a
  steward undid a merge or called a pair two patients, the next message with the
  same number, name and birth date joined them once more, and results of one
  patient went into the other's record again. Such a pair now waits in the review
  queue with the `kept_apart` conflict, and only a steward's link or a source's own
  merge joins it. To find the merges made again, look in **Merges** for a pair that
  has an undone merge and a later one by FerroPIX (#1278)
- **The backup command of the book made a dump that does not restore by
  itself.** Up to 0.0.71 the book told you to back up with
  `pg_dump --schema=pix`, which leaves out the two PostgreSQL extensions the
  store needs, `btree_gist` and `unaccent`. Every dump made that way, under any
  release, is affected. Nothing else is missing from it: create schema `pix`
  and the two extensions first, then restore the dump, as
  [Back up and restore](https://ferropix.eu/docs/operate/backup.html) shows.
  Make a new backup with the command of that page (#1281).

## [0.0.71] - 2026-12-24

**Upgrade every FerroPIX that serves more than a test.** Earlier versions could leave
data with the wrong patient in three ways, and this release ends them:

- **Two patients became one on a shared number.** A number two records had in common
  joined them even when the names differed, short of another birth year or gender.
- **An undone merge of a hospital left the number with the other person.** FerroPIX
  answered the undo with `200`, and results sent under the merged number went on into
  the other person's record.
- **A system that follows FerroPIX and was away for about nine minutes never heard of a
  merge, or of its undoing.** It could keep a separated patient under the other one.

**At the upgrade:**

1. Rename `consumer_client_id` of each pseudonymisation domain to
   `consumer_client_ids`, a list. The server does not start with the old key.
2. The server completes the merges of a source undone earlier when it starts, and tells
   the subscribers. Check the records your other systems filed under such a number
   between the merge and this release: FerroPIX does not move them.
3. Run `ferropix matching unconfirmed`. It lists the patients a shared number joined
   whose records do not agree. A steward looks at each one, since a patient who took
   another name is listed too ([A shared
   number](https://ferropix.eu/docs/operate/matching.html#a-shared-number)).
4. A subscriber whose subscription is in `error` reads its patients again (ITI-78): the
   changes made in that time were never written for it.

### Added

- `ihe-iti` 0.45.3: a `targetIdentifier` of ITI-83 carries what it is for
  (`Identifier.use`), on the client and on the Manager side.
  `CrossReferences::current_in` returns the identifier of a domain that is not
  `old`, and refuses when it cannot tell, so a client can read a patient under
  every identifier and write under the current one. An answer with a use FHIR R4
  does not define is refused. FerroPIX itself states no use yet (#1260)
- `ihe-iti` 0.45.3: `PmirSubscriber::switch` turns a subscription on or off
  (PMIR 1.6.0 §2:3.94.4.4), so a subscriber starts its feed again itself. `current` reads the status
  with the text of the latest error and what the Registry states in an
  extension. The feed reader hands over each identifier's type, and the names, the birth date
  and the administrative gender of a patient. A message with a gender or a name
  use FHIR R4 does not define is refused (#1260)
- `ihe-iti` 0.45.3: `PdqmClient::retrieve` reads one patient by its resource id as
  it stands now (ITI-78, PDQm 3.2.0 §2:3.78.4.3), a merged one with what replaced
  it, and `PatientIdentity::read` reads from it what a feed message gives (#1260)
- `GET /operator/deliveries` names the subscribers and consumers that do not take
  their messages, since when, how many wait and why. An administrator has one
  tried at once, or passes over a message a recipient refuses for good, with a
  reason the action trail keeps. The `feed_recipients` readiness indicator is
  `degraded` meanwhile (#1264)

### Changed

- **Breaking:** a pseudonymisation domain names every client that reads its
  pseudonyms, `consumer_client_ids`, in place of the one `consumer_client_id`.
  The clinical record and the interface engine in front of it can each ask with
  a client of their own, the first ask of either mints the pseudonym, and the
  audit record names the one that asked. A client named in `reader_client_ids`
  reads a pseudonym that exists and never causes one, so a query over many
  patients leaves nothing behind. A client that is not named still gets none.
  **Before you upgrade:** write `consumer_client_ids = ["ferroehr"]` where your configuration has `consumer_client_id = "ferroehr"`; the old key is
  refused by name. A domain already in the store keeps its client. **For a
  client of the operator API:** the domain, the create and the change hold
  `consumer_client_ids` and `reader_client_ids`, and a change gives both (#1259)

### Fixed

- **A shared number alone no longer joins two patients.** Two records that share
  a number in an `authoritative` domain, such as a BSN, are joined only when they
  also state the same family name, first given name and full birth date, and no
  different gender. Every other pair waits for a steward, who is asked once.
  Until now another name was no obstacle, so a number typed for want of a real
  one, such as `000000000`, joined the patients it was typed for. `ferropix
  matching unconfirmed` lists the patients a number may have joined wrongly: run
  it after the upgrade, which changes none of them (#1253)
- `ihe-iti` 0.45.3: a PDQm search that found a merged patient was refused, because
  the survivor the Supplier includes was counted as a match. It is now in
  `SearchResult::included` (#1260)
- A PMIR subscriber or an HL7 v2 consumer that was away for more than about nine
  minutes missed merges, undone merges and other changes for good. FerroPIX gave
  the message up, wrote no new ones while the subscription was in `error`, and
  went on with a later one when it was enabled. Now every message waits until its
  recipient takes it, in order, and changes made meanwhile wait behind it.
  Each `Subscription` states so with the extension
  `https://ferropix.eu/fhir/StructureDefinition/subscription-resumes`.
  `pmir.feed.max_attempts` says when a subscription is in `error`, which the first
  message taken ends. A subscription in `error` at the upgrade gets the message it
  was given up on; the changes made while it was in `error` were never written,
  so read its patients again (ITI-78) (#1264)
- **Undoing a merge a source sent gives the number back.** After the undo of a
  merge from an ADT^A40, an ITI-104 Resolve Duplicate or an ITI-93 message, the
  merged number answers its own person again, with the name, the identifiers
  and the pseudonym from before the merge, and its source can revise it. Until
  now the undo answered `200` while the number stayed with the other person, so
  results sent under it went on into that person's record. The preview of an
  undo names in `stays` the numbers that arrived during the merge and stay with
  the survivor, and an earlier merge can be undone once a later one is.
  **Merges undone before this release are completed when the server starts,**
  and subscribers are told. Check the records your other systems filed under
  such a number between the merge and this release: FerroPIX does not move
  them (#1267).

## [0.0.70] - 2026-12-24

**Upgrade if another system asks FerroPIX for a match (`Patient/$match`, ITI-119).**
In v0.0.3 to v0.0.69 FerroPIX did not compare the national number in the question
with the numbers it holds. A person with another national number could therefore be
answered as `certain` when the family name and the birth date agreed. This release grades
such a person `possible` at most, and `onlyCertainMatches` leaves it out.

A system that acts on `certain` without a person looking may have taken two patients
for one, and stored or shown data under the wrong one. The cross-community gateway
(XCPD, ITI-55) could answer such a person too, from v0.0.5 on.

**To find these answers, use your audit repository.** FerroPIX's own log does not name
them, and no record holds the grade.

1. Select the audit records of `ITI-119`. Each person in an answer has a record of its
   own, with the question base64-encoded in `entity.query`.
2. Keep the questions that hold a national number, and the ones with
   `onlyCertainMatches` first: every person answered to those was called `certain`.
3. Open that person in the console and compare its national number with the one in the
   question. When they differ, tell whoever runs the system that asked.

This follows from the code. We know of no case where it happened.

**You run the Caddy overlay with an OpenID Provider of your own?** Set the audience of
your sources' tokens to `https://<host>/fhir` before you start this release. A token
with the earlier audience is refused with `401`.

### Changed

- A feed takes one round trip less to the store: a revision opens its transaction and takes its identity locks in one (#1078).
- A JSON request that holds a resource is no longer written to XML and read back to check that it has an XML form, unless it holds a narrative or an unusual value. What is refused stays the same (`ihe-iti` 0.45.2) (#1078).

### Fixed

- ITI-119 `$match` no longer grades a person `certain` that holds another
  national number than the one sent: such a person scores and grades at most
  `possible`, over every record of the person, and `onlyCertainMatches` leaves
  it out. The operator's search and XCPD ITI-55 follow. Until now the number in
  the input was not compared at all (#1241)
- Behind the Caddy overlay a source's access token names the address the source
  calls, `https://<host>/fhir`, as its audience. It had to name
  `http://localhost:8080/fhir`, also on a public name. **If you run the
  overlay:** set that audience at your OpenID Provider before you start this
  release, or a source's token is refused with `401` (#1223)
- A search nobody can be found by is refused and says what it needs, where it
  answered that no person matches: a family name with a birth date, or a
  postal code with a full birth date. The console says so in place, and says
  when a search stated few fields. **ITI-119:** a `Patient` that states none of
  the two and no identifier of a `local` domain is answered `400` with a
  `required` issue, where it was `200` with an empty set (#1235)
- A person's history and the audit trail say whether a steward linked or merged
  or FerroPIX did on a source's feed; both read "by a steward". Every kind of
  action has its words in both languages. **For a client of the operator API:**
  an action and a history entry hold `by` (`person` or `system`), which the CSV
  export adds after `request_id` (#1236)
- The persons and the merges lists say that nothing matches the filter when a
  filter finds nothing, where they said that none had been made yet (#1237)
- A person's page leaves out less: a "not a match" and a deferral are in the
  history and the audit trail of both persons (those made from now on), the
  merge before an undone one can be undone, also when it is older than the 200
  history entries shown, and a record of a retired domain stays visible and
  counted, marked as retired. The Records tab shows whether a source removed or
  replaced a record, compares every name, postcode and telephone number, and
  marks no difference where the leading record states nothing. A merge's page
  says how many identifiers the survivor holds now. **For a client of the
  operator API:** a person holds `undo`, an identifier and a record `retired`,
  and an action `second_person`, which the CSV export adds as its last column (#1238)

## [0.0.69] - 2026-12-24

**Do you run with `[matching] auto_link = true`? Check your automatic links after
this upgrade.** It is off by default. With it on, v0.0.68 and earlier could merge
two patients on their demographics alone: with two different national numbers,
with two different genders, or with nothing more in common than a family name and
a birth date. Twins at one address were merged.

To look through them, open **Merges** in the console and set **Kind** to
Probabilistic, or call `GET /operator/merges?kind=probabilistic`. Open each merge
and undo the ones that joined two patients. When a patient was merged more than
once, undo the newest merge first. The upgrade undoes none of them by itself.

**Without `auto_link` there is less to check.** An identifier two records share,
of a domain you marked `authoritative`, could still join two patients whose
national numbers differ. Those merges stand under **Kind** Deterministic.

From this release on, a pair links alone only when the family name, the first
given name and the full birth date are equal, no different gender is stated and
the two patients hold no two different national numbers. Every other pair goes to
the review queue, so with `auto_link = true` expect more pairs there.

### Changed

- A write to the store allocates about 350 kB less: the compressor of the audit records is built once for each thread and no longer for each record. An ITI-104 update of a patient allocates 143 kB where it took 506 kB (#1078).
- The console is on `@ferrohealth/ui` 0.35.5: a page loads only the components
  it draws, so the first visit to the sign-in page takes 243 kB of script
  instead of 393 kB (zstd). A birth date is that day in every time zone, where
  it was written one day early west of Greenwich, and a dialog or a side sheet
  stays inside a small screen, its title and its buttons in sight (#1242)

### Fixed

- **Check your automatic links**, as the opening of these notes describes. The scorer
  no longer merges two patients that hold two different national numbers, that
  state two different genders, or that agree on too little: the family name, the
  first given name and the full birth date have to be equal. Every other pair goes
  to a steward (#1229)
- The review queue names two different national numbers first, on the pair's
  page, in its side panel and in the link dialog, and the server refuses to
  link such a pair (`409` `identifier-conflict`). The page said that nothing
  blocked it when a number was carried by another source's record, and showed
  two numbers that end alike as one (#1228)
- Two patients that hold different identifiers in an `authoritative` domain
  whose type gives a person one (`NI`, `SS`, `JHN`, `HI`) are never joined by
  a feed, also not through another identifier they share, whichever of their
  records holds the number; only a Source's own merge still joins them (#1229)
- An identifier of an `authoritative` domain that its Source marks as retired
  (`Identifier.use` `old`, an ended `Identifier.period`, or the expiration
  date CX-8 in HL7 v2) no longer links two records and is no longer answered.
  Until now a corrected BSN went on linking its record to the patient the
  wrong number belongs to. A record already stored follows with its next feed (#1229)
- The preview of a merge shows both persons' name, birth date, sex and
  identifiers, from the record the person's page shows, and names two
  different national numbers first; the merge over them is refused (`409`
  `identifier-conflict`). **Breaking for a client of the operator API:** a
  party of `GET /operator/merges/preview` holds `summary` and `identifiers`
  in place of `name`, and the preview and a candidate's `link` hold
  `conflicts` (#1230)
- A deferred pair can be decided in the console again: its page and the panel
  beside the queue show the decision bar, and the overview counts a deferred
  pair whose day has come among those that wait (#1231)
- A pair whose record changed after it was queued or deferred can be decided.
  Every decision on it was refused with `409`, also after a reload. The queue
  and the pair's page show what the records state now, scored again, and say
  that the pair changed. A pair one of whose records was removed can be taken
  out of the queue and no longer linked, and its page shows no effect of a
  link (#1232, #1233)
- The review queue no longer says "Nothing to review" while pairs wait: a page
  past the last one answers the true total, and the console shows the last
  page that holds pairs (#1234)

## [0.0.68] - 2026-12-23

**You run the plain quickstart and want HTTPS?** This release attaches
`compose.caddy.yaml` and a `Caddyfile`. Nothing changes until you use them.
**Take a backup first: the change-over has not been tested with data in the
store.** By its files the overlay uses the same secrets and the same volumes, so
your data should stay. Then put both files beside the `compose.yaml` of this
release and start all of it with
`docker compose -f compose.yaml -f compose.caddy.yaml --profile console up --wait`.

What changes with the overlay: the console is at `https://localhost/`, the FHIR
face at `https://localhost/fhir` and the development provider at
`https://localhost/ferropix`, and the ports 3000, 8080 and 8180 are closed. Give
each source the new addresses. The HL7 v2 port is closed too, so stay with the
plain quickstart while a system sends HL7 v2 messages to this machine. A public
name needs an OpenID Provider of your own. The
[proxy page](https://ferropix.eu/docs/operate/proxy.html) has the steps, and the
way back.

### Added

- A steward searches an identifier in every domain at once again, without knowing which one it belongs to. A person is listed once, with the domains that gave the identifier. `POST /operator/search/identifier` takes no `system` for it, and each person found carries `found_in` (#1208).
- A Caddy overlay of the quickstart, `compose.caddy.yaml` with its `Caddyfile`, serves the operator console and the FHIR face over HTTPS on one host name. Caddy is then the only service with a published port, it runs as an ordinary user, and it writes no request's address to its log. The development provider answers on localhost alone (#1209).

### Fixed

- Behind a proxy that ends TLS, a refused form in the console goes back to its own page over `https`. Name the proxy in the console's new `[server] trusted_proxies`. It is empty by default, and a forwarded header from any other address is ignored (#1209).
- The domain field of the identifier search fills its column, and "Every domain" reads as the chosen value (#1220).

## [0.0.67] - 2026-12-23

**Look at your sources after this upgrade.** In v0.0.63 to v0.0.66 a source that
stopped sending, or never sent a message, was shown as "Healthy" and "On time".
The overview and the Sources page now name them. A source that shows "Quiet" has
been silent for longer than it usually is, so ask whoever runs that system
whether it still feeds FerroPIX.

**Keep the console's earlier logs as you keep the audit trail.** In v0.0.63
to v0.0.66 each line of the console's log held the path of the request, and the
path of a person's page holds the id FerroPIX gave that person. It holds no name,
no birth date and no patient identifier. This was read in the code.

### Changed

- **Breaking:** `health` of a source in the operator API takes three more values: `quiet`, `too_little_history` and `no_messages`. A client that knows `healthy` and `slow` alone has to read them. A source that never sent a message, or stopped sending, was `healthy` (#1197).
- The console is on `@ferrohealth/ui` 0.34.9: a card's title is a heading for a screen reader, the open group of the sidebar stays open on every visit, and a long title of a side sheet no longer runs under its close button (#1206).
- **Breaking:** the console logs through the same log as the FerroPIX server. A line names the template of a route and no longer the path, and the log goes to standard output, as JSON in the image. `LOG_CHANNEL` and the framework's other channels are no longer read, and the `OTEL_*` variables no longer export traces, whose spans named the path. `LOG_LEVEL`, `RUST_LOG` and `LOG_FORMAT` keep their meaning (#1210).
- The console runs on laravel-rust 0.5.0 (#1210).

### Fixed

- A source that never sent a message shows "No messages", one that sent on one day alone shows "Too little history", and one that is silent for longer than it usually is shows "Quiet". All were "Healthy" and "On time". Usual is the longest run of whole days without a message between two days it sent on, in the 28 days up to its last message. The overview names the quiet and the unheard sources (`sources_quiet`) (#1197).
- The page of an HL7 v2 sender calls the delay of its last message "Lag", as the list does. It had called it "Acknowledgements" (#1197).
- An administrator changes and retires a pseudonym domain in the console again, with a reason: a new name, another recipient, or a retirement that cannot be undone (#1198).
- The form of a new identifier domain offers each identifier type the operator API takes, such as `MR`, `PPN`, `HC` and `SS`, and a new identifier or pseudonym domain can carry a reason. The form had sent `PI` or `NI` alone and no reason (#1198).
- A new pseudonym domain can be made without a recipient. The form refused an empty one (#1198).
- A day of the audit trail's filter is a day in the time zone the times are shown in, for the list and the export. The filter counted days in UTC (#1199).
- A revealed identifier or pseudonym stays for the 10, 15 or 30 seconds the steward chose, and the dialog names them. It always stayed for 15 (#1200).
- The button that reveals an identifier says "Reveal the Hospital EHR identifier" to a screen reader and in its hint, and a pseudonym is called a pseudonym. It had said "Reveal" twice (#1200).
- The review queue, the persons and the merges show the page size the steward chooses. The pager offered 50 and 100 rows and changed nothing. `GET /operator/candidates` takes a `limit` of up to 100 (#1201).
- A refused identifier or pseudonym domain goes back to its form with what was filled in, and the reason stands at its field: a system or namespace another domain holds, a source no issuer lists, a domain retired in the meantime. The form had given way to "FerroPIX is not available" (#1206).
- An undo that a later merge stands in the way of says so. It had asked for a new preview, which was refused again (#1206).
- The console says "not available" only when the FerroPIX server failed or could not be reached. Any other refused request has its own page (#1206).

## [0.0.66] - 2026-12-23

**Check the merges your stewards made before this release.** Two faults could
make a merge on something other than what the steward had read. Both were
found by reading the code. Neither was reproduced on an earlier release; the
tests of this one hold the corrected behaviour.

- **Another person than the preview showed: the console of v0.0.63 to
  v0.0.65.** A steward who previewed a merge, changed the person id and
  confirmed without a new preview merged the person now typed. The server
  took it when both persons had their latest change at the same time, as two
  persons fed by one message have. Decisions on a pair in the review queue
  were not open to this.
- **A person who changed since the preview: v0.0.5 to v0.0.65.** A source's
  feed could change a person while a merge or a link of a pair was being
  confirmed, and the merge was made without the steward seeing that change.
  The two had to fall in the same moment.

To check, open **Audit trail** and filter by the action **Merged**, then by
**Linked**. Open each merge and look at two things:

1. The steward opened both persons. Since v0.0.63 a preview writes a
   **Viewed** action for each of its two persons. Filter the trail by the id
   of each person of the merge: when the same steward has no **Viewed** action
   on one of them shortly before the merge, they did not see that person.
2. Nothing arrived in between. The trail does not name the person of a
   feed, so read the **History** of the surviving person, which lists each
   version with its time. A version that arrived between the steward's
   view and the merge is one they did not see.

A merge that is wrong can be undone on its page (**Undo merge**), the latest
one of a person first.

### Changed

- Breaking: the `x-ferropix-next` header of `POST /operator/actions/export` names the id of the last action given. It was an `offset`. Post it as the new `before` for the rest (#1193).
- Breaking: the `version` of a person in `GET /operator/merges/preview`, which `POST /operator/merges` and its revert take back, is an opaque digest of the person and its records. It was the time of the person's latest change. A client that sends it back unread needs no change; one that reads it as a time does (#1194).
- The release's vulnerability scan says which database it read. It downloads the database from `ghcr.io/aquasecurity/trivy-db:2` first, prints when it was made and refuses one of more than 24 hours old, and the vulnerability record carries the date in `vulnerability_database`. The scan that gates the image tags and the weekly scan of the published images do the same (#1203).

### Fixed

- A form the console refuses goes back to its own page, also with a second tab open. The console answers `Referrer-Policy: no-referrer`, so its script names the page a visit leaves in the `Console-Page` header (`withConsolePage` of `@ferrohealth/ui` 0.34.6), and `ferrohealth-server` 0.17.2 reads it. The console went back to the last page its session saw in any tab (#1181).
- **Export CSV** on the audit trail downloads every action the filter admits. The file stopped at 10,000 actions and did not say so. An action made during an export moves no row of it (#1193).
- A merge can no longer be confirmed for another person than its preview showed. The console merges the two persons of the preview, any change of the form clears it, and a preview that answers late is dropped. A person's version now stands for that person and its records alone, so the server answers `409` when either person is another one or changed since the preview, also when a feed commits while the merge runs; the decision on a pair holds its two records the same way (#1194).
- The merge sheet and the undo dialog say when FerroPIX did not answer, when a person changed since the preview, and when a later merge has to be undone first (#1194).
- A search in the console pages through every person it found, 25 at a time. It showed 20 and no way to the rest (#1195).
- The console reads every identifier domain. Beyond 100 a domain was missing from the domains list, the filters of the queue and the persons, and the search by identifier (#1196).

## [0.0.65] - 2026-12-22

### Changed

- FerroPIX builds on rustls 0.23.49 (#1175). A rustls server from that
  release picks the key exchange group by its own rank, whatever order the
  client lists: a post-quantum group first, then P-384, then X25519 and
  P-256. The FerroPIX server listener agrees on X25519MLKEM768 with every
  client that offers it. FerroPIX's clients still offer X25519MLKEM768 first, then X25519,
  P-256 and P-384, and agree on X25519MLKEM768 with every peer that supports
  it. With a classical peer the group is the peer's choice, P-384 from a
  rustls peer that supports it. `docs/post-quantum.md` states both.

### Fixed

- The operator console is built on `@ferrohealth/ui` 0.34.5, so its tables hold real data: a long name wraps, a date, a count or a badge stays on one line, and the header row stays in view while the page scrolls. A table wider than its place scrolls with its first column in view (#1182).

## [0.0.64] - 2026-12-21

### Changed

- The server keeps an HL7 v2 message's receipt for 30 days and deletes the
  older receipts hourly, so the store no longer grows by one row per message
  for as long as it lives. A sender that resends a message within 30 days is
  still acknowledged again without the message being applied twice (#1147).
- The console is drawn with FerroUI's `@ferrohealth/ui` 0.27.0. English dates
  read day, month, year on a 24-hour clock, a chart's day axis reads "18 Dec"
  without the year, and the feeds-per-hour charts write each hour in the
  reader's time zone, where they wrote it in UTC (#1164). On a phone
  the review queue, persons, merges, sources, identifier domains and
  pseudonym domains lists fit the screen: each row writes its key facts
  under its first cell and leaves the rest to a wider screen. A chart's axis
  labels read in the theme's muted ink (#1168). On a phone a page's one primary
  action sits in a bar at the foot of the screen that ends after the last
  card, and a long word in a page title wraps (#1171).

### Fixed

- The console writes a person's id under the name as its first 13 characters
  and an ellipsis in the merges, a merge, the persons and a pair's other
  persons, so the merges list fits a desktop screen (#1167).

## [0.0.63] - 2026-12-20

### Added

- `[server] compression_level`, the level gzip and Brotli compress a
  response at, 1 (fastest) to 9 (smallest), 3 by default
  (`ferrohealth-server` 0.17.0). Responses were compressed at gzip 6 and
  Brotli 4 before; a level outside 1 to 9 is refused at startup (#1096).
- The console has the person pages: Find a person by demographics or by an
  identifier, Persons, and a person with its Identifiers, Records and
  History tabs, a Reveal that asks a reason, Merge with… and Undo latest
  merge with their previews. Everything typed is posted (#1128).
- The console has the review queue with a pair beside it, a pair's page
  with its Compare, Identifiers and Other candidates tabs and the
  decision bar, the merges list and a merge's page. The keys `j`, `k`,
  Enter, `x`, `l`, `n`, `d`, `[` and `]` work and the `?` dialog lists
  them, with `g` then a key to go to a page (#1129).
- The operator API's identifier domains say who created them and whether a
  shared identifier links without a steward; a domain's page carries its
  versions fed on each of the last 30 days and the person of each feed.
  The pseudonymisation domains carry their resolutions over 30 days and
  their creator, and `GET /operator/pseudonym-domains/{id}` answers one
  with the pseudonyms added and re-pointed by a merge this month and its
  latest resolutions, never a pseudonym or a person (#1130).
- The console's Identifier domains list, a domain's page and its form for
  an administrator, the Pseudonym domains list with its New pseudonym
  domain sheet, a pseudonym domain's page, and Resolve a pseudonym, which
  goes on to the person. A source's page opens the domain it feeds (#1130).
- The console's Audit trail, Matching, Settings, Preferences and Help
  pages. The trail filters by actor, action, person and day and exports
  CSV; Matching and Settings show each value with where it came from;
  Preferences keeps the density, date format, time zone, single-key
  shortcuts and reveal time in this browser; Help shows the server's
  build, its dependencies and its capability statement. The ⌘K menu finds
  persons by name or id, and `G A` opens the audit trail (#1131).
- The operator API lists every person, the latest change first
  (`GET /operator/persons`), and every merge, the newest first
  (`GET /operator/merges`), each filtered by values that identify no one in
  the query and by posted text (`POST /operator/persons/filter`,
  `POST /operator/merges/filter`), and reads one merge with its decision and
  what it changed (`GET /operator/merges/{id}`). Every person a read shows
  is recorded as viewed. The store keeps each person's change time and the
  transaction of each merge and outbox row, added by a new migration (#1132).
- `GET /operator/candidates/{id}` names what a link would do (the surviving
  person, the identifiers that move, the domains both persons hold a record
  in and the authoritative identifiers after it) and the other pairs in the
  queue that hold either record, with their score and the fields that
  differ (#1133).
- The operator API's sources carry their messages today, an HL7 v2
  sender's refusals today, its lag (the seconds from its last message's
  MSH-7 to its receipt) and its health; a source's page carries its day
  (the messages per hour, the trigger events, the usual lag, the last
  refusal and the refusals for an unknown identifier), the settings that
  admit it with their origin, and for each HL7 v2 message its control id,
  trigger event, first error code, lag and person. The overview names the
  senders more than 60 seconds behind (#1134).
- The console's Sources list and a source's page, and the senders behind
  in the overview's Needs attention (#1134).
- `GET /operator/matching` names each field's comparator and what agrees
  in part, where every threshold, key list and weight came from, and the
  pairs each blocking key found in the last 30 days.
  `GET /operator/dependencies` names the server: its version, the commit
  it was built from with that commit's time, and when it started (#1135).
- The operator overview (`GET /operator/overview`) carries the sources fed
  today against those admitted, the HL7 v2 messages refused today, the
  merges of the last 7 days with their stewards and those undone, the
  notifications waiting per destination (an endpoint by its host, a
  consumer by its name), and the listeners: the HTTP port with its
  requests in the last whole minute, and the MLLP port with its last
  message and the senders seen today (#1143).

### Changed

- `ferrohealth-telemetry` 0.6.5: under the `json` console with no OTLP export the
  server opens no span per request, so a request and every sqlx row stream
  polled under it enter and exit none. The request line and, with
  `[telemetry.otlp]` set, the exported request span are unchanged (#1016).
- A revision grades its blocked pairs without a heap allocation: the
  comparators borrow the compared values and build the masked values only
  for a pair's evidence, and the Jaro-Winkler similarity of two names is
  computed on the stack, exactly as before, and at once for two equal names.
  On the 1M-person store a revision costs about a third less server CPU (#1016).
- A revision grades every record it blocks with before it scores any, and builds the masked evidence only for the pairs graded above `certainly-not`, with the compared values borrowed from the stored features: a revision over a block of 309 records makes 10,967 heap allocations where it made 21,038, and allocates 1.76 MB where it allocated 2.20 MB (#1016).
- An ITI-119 match reads each record it blocks with from its block row alone, which now keeps the record's identifier domain (migration 0055), and rates each pair without building its evidence: the phonetic read of a large block on a store of a million persons no longer probes each record and its open link, and a match in the budget reads 39 shared buffers where it read 56 (#1017).
- An ITI-78 search binds each value of a prefix criterion as its own folded prefix, so the store estimates how many persons the criterion finds and enters the search by the smaller criterion: a search by family name and birth year reads 740 shared buffers on a store of 374,000 persons where it read 33,706, and a family name alone no longer turns into a scan of every person (#1017).
- An ITI-104 or ITI-8 revision reads the records it blocks with from their block rows alone, and reads the other record's version only for a pair it queues: the blocking read of a 268-record block on a store of a million persons touches 272 shared buffers where it touched 1,344, and a revision over a block of 309 records reads 288 buffers where it read 913. A pair whose other record a concurrent revision changed after the read is left to that revision, which scored it itself (#1021).
- The open candidate index carries each candidate's status, score, grade and a 32-bit hash of its evidence, which a new generated column `pix.candidate.evidence_hash` keeps, so a revision asks whether a pair's open candidate already holds its score from the index alone. On a store of a million persons the candidates statement reads about 7 blocks from outside shared buffers a call where it read 19. The migration rewrites `pix.candidate` (70 s for 13 million rows on the test host), and each row takes 4 to 7 bytes more (#1021).
- An ITI-104 or ITI-8 revision's blocking read probes the phonetic index once for each part of the narrowed key (the birth month, the given-name initial, and each part a record lacks), so it fetches only the block rows it returns, under a prepared statement's plans too. On a store whose blocks are spread over the heap, as a store filled over time is, a 240-record block narrowed to 37 records reads 47 shared buffers where it read 178. The read by a shared local identifier leaves the revision's own record out before its joins: on a store of 100,000 persons the whole read touches 33 buffers a revision where it touched 52, and the budget cases read 242, 130 and 84 buffers where they read 273, 143 and 96 (#1021).
- The phonetic blocking key `birth_year_family_phonetic` is narrowed by the birth month or the first letter of the first given name: two records share it when they share the birth year and the Soundex code of the family name and agree on the month or on that letter, and a record without a full birth date or a given name shares it with its whole block. A feed and an ITI-119 match read and score about a third of the records they did, and a true pair is missed only when the month and the letter both differ and no other key joins it. Migration 0059 adds the two columns and rebuilds the phonetic index on block, month and letter, and the server refills every record's keys after the migrations (features version 3) (#1021).
- `nl-generic-functions` 0.40.2 and the server's tests check their JSON
  against its schemas with `jsonschema` 0.64 (#1032).
- The build takes `serde` 1.0.230, off the yanked 1.0.229. No configuration or behaviour changes (#1036).
- The server and the console build with `http` 1.6.0 and `jiff` 1.1.0. No
  configuration or behaviour changes (#1039).
- The server and the console read their configuration with
  `ferrohealth-config` 0.5.3, and the tests of `ihe-iti` 0.40.1 and
  `nl-generic-functions` 0.40.1 build their endpoint tables with it (#1046).
- FerroPIX accepts PostgreSQL 18 as well as 19: every store job (`serve`,
  `db migrate`) refuses a server older than 18 instead of older than 19.
  PostgreSQL 19 stays the default of the quickstart, the chart's examples
  and the test suite; CI runs the container cases on both (#1048).
- The transaction budgets are measured and enforced on PostgreSQL 19. On
  PostgreSQL 18 the budget cases run and write their figures to the job
  summary without failing, and the rest of the suite gates as on 19 (#1048).
- The server and the console check tokens with `ferrohealth-smart` 0.41.4,
  which hands the listener's client certificate to the gate, and the tests
  of `ihe-iti` 0.40.2 and `nl-generic-functions` 0.40.3 build their
  outbound clients with it (#1053).
- Breaking: `ihe-iti` 0.41.0 requires `ferrohealth-smart` 0.42 and
  `ihe-atna` 0.46, and `nl-generic-functions` 0.41.0 requires
  `ferrohealth-smart` 0.42 and `ihe-iti` 0.41, so a product moves to those
  lines with them and carries one copy of each. The server and the console
  move to `ferrohealth-smart` 0.42.0, `ferrohealth-session` 0.40.0 and
  `ihe-atna` 0.46.0, with FerroBRIDGE's `ferrobridge-term` 0.35,
  `ferrobridge-hl7v2` 0.53 and `ferrobridge-validator` 0.36 (#1054).
- The quickstart's PostgreSQL moves to the current build of the official
  19.0 image, by digest from the GHCR mirror (#1058).
- The quickstart's audit sink moves to nginx 1.30.9 on Alpine, the newest
  release of nginx's stable line, by digest from the GHCR mirror (#1065).
- Breaking: `ihe-iti` 0.42.0 requires `ihe-atna` 0.48, and
  `nl-generic-functions` 0.42.0 requires `ihe-iti` 0.42, so a product moves
  to those lines with them and carries one copy of `ihe-atna`, the release
  FerroAUDIT builds on the `openehr-*` 0.14 line. The server moves to
  `ihe-atna` 0.48.0 (#1068).
- `ihe-iti` and `nl-generic-functions` are licensed under MIT OR Apache-2.0
  from 0.42.1 on, by the owner's decision of 2026-12-12: each crate ships
  `LICENSE-MIT` and `LICENSE-APACHE` in place of the BUSL-1.1 text, its
  manifest names the dual licence, and every file in it carries the new SPDX
  header. The code is that of 0.42.0. Versions before 0.42.1 stay under
  BUSL-1.1 as they were published; the server and the console stay
  BUSL-1.1 (#1075).
- An ITI-104, ITI-93 or ITI-8 revision reads the records its authoritative identifiers name and the records that share a blocking key with it in one statement, so a revision sends one statement fewer: 9 in the ITI-104 budget case where it sent 10, and 11 for an ITI-8 revision where it sent 12. A blocked record graded `certainly-not` is read into a subject the next record reuses, so its scoring features cost no allocation; an ITI-119 match reads each candidate the same way. The `local` domains a comparison reads are kept with the domains a server holds, and the identifier keys a statement binds are borrowed, not copied (#1078).
- An ITI-104, ITI-93 or ITI-8 revision reads the other records it is weighed against in the statement that writes its version, so it sends one statement fewer again: 8 in the ITI-104 budget case where it sent 9, and 10 for an ITI-8 revision where it sent 11. The read sees the store as that statement starts, as the separate read after it did for every record but the revision's own, which it leaves out (#1078).
- A record head keeps its scoring features in a packed binary layout in
  place of compact JSON (migration `0057_head_features_packed`, features
  version 2): the server refills every head after the migrations, and a
  revision reads the features of each record it blocks with in one pass
  and no parser. A blocked record's identifier keys are read already
  limited to the domains the comparison reads. A feed keeps the identifier
  domains between revisions and checks them in the statement that takes
  its identity locks, so a revision sends one statement fewer (#1078).
- The quickstart's terminology service under the `hl7v2` profile moves to
  FerroTERM 0.6.1, by digest (#1085).
- The quickstart's development OpenID Provider moves to NAV's
  mock-oauth2-server 8.0.1, by digest (#1086).
- FerroPIX builds with Rust 1.100.1 and declares Rust 1.99 as its minimum
  supported version; `ihe-iti` and `nl-generic-functions` 0.42.2 need Rust
  1.99 or newer. `ferropix config check` and `ferropix-console config check`
  exit with the code the shared configuration check returns (#1087).
- New outbox messages and subscriptions take version 7 UUIDs as their ids,
  so the store's indexes on them stay in insertion order; earlier rows keep
  their ids. `ihe-iti` and `nl-generic-functions` 0.42.3 carry the family
  lint set and change no behaviour (#1088).
- Breaking: `ihe-iti` 0.43.0 and `nl-generic-functions` 0.43.0 take
  `ferrohealth-smart` on any line from 0.42 to 0.44 (`>=0.42.0, <0.45`), and
  `nl-generic-functions` requires `ihe-iti` 0.43, so a product on
  `ferrohealth-smart` 0.44 and its `ferrohealth-server` 0.17 carries one copy
  of each. The server and the console move to `ferrohealth-smart` 0.44.0,
  `ferrohealth-session` 0.42.0, `ferrohealth-server` 0.17.0 and
  `ferrohealth-usage-report` 0.10.0, with FerroBRIDGE's `ferrobridge-term`
  0.36, `ferrobridge-hl7v2` 0.54 and `ferrobridge-validator` 0.37 (#1096).
- The server and the console read their secrets with `ferrohealth-secret`
  0.2.3 and write their audit trail with `ihe-atna` 0.48.4, and the tests of
  `ihe-iti` 0.43.1 and `nl-generic-functions` 0.43.2 build with them (#1098).
- `nl-generic-functions` 0.43.1 and the server's tests check their JSON
  against its schemas with `jsonschema` 0.65 (#1099).
- Breaking: `ihe-iti` 0.44.0 and `nl-generic-functions` 0.44.0 take
  `fhir-types` on the 0.9 or the 0.10 line (`>=0.9.0, <0.11`), and `ihe-iti`
  takes `ihe-atna` on the 0.48 or the 0.49 line (`>=0.48.0, <0.50`), so a
  product on `fhir-types` 0.10, whose `ConceptMap/$translate` response carries
  an `issues` output, and `ihe-atna` 0.49 carries one copy of each.
  `nl-generic-functions` requires `ihe-iti` 0.44. A product moves its pins to
  `=0.44.0`; nothing it calls changes. The server stays on `fhir-types` 0.9
  until FerroBRIDGE's crates it maps HL7 v2 through move to 0.10 (#1100).
- The server moves to `fhir-types` 0.10.0, `ferrobridge-hl7v2` 0.57.0,
  `ferrobridge-validator` 0.38.0, `ferrobridge-term` 0.37.0 and `ihe-atna`
  0.49.0, and the tests of `nl-generic-functions` 0.44.1 build with
  `fhir-types` 0.10 (#1102).
- Breaking: `ihe-iti` 0.45.0 and `nl-generic-functions` 0.45.0 take
  `ferrohealth-smart` on any line from 0.42 to 0.45 (`>=0.42.0, <0.46`), and
  `nl-generic-functions` requires `ihe-iti` 0.45, so a product on
  `ferrohealth-smart` 0.45 carries one copy of it. A product moves its pins
  to `=0.45.0`; nothing it calls changes. The server stays on
  `ferrohealth-smart` 0.44 until FerroBRIDGE's `ferrobridge-term`, which takes
  `<0.45`, moves (#1105).
- The server and the console move to `ferrohealth-smart` 0.45.0,
  `ferrohealth-session` 0.43.0, `ihe-atna` 0.50.0, FerroUI 0.6.12,
  `ferrobridge-hl7v2` 0.58.0, `ferrobridge-term` 0.38.0 and
  `ferrobridge-validator` 0.39.0, one copy of each. The console's `[oidc]`
  section takes `private_key` or `private_key_file` with `kid`, so it can
  authenticate at the token endpoint by `private_key_jwt` (SMART App Launch
  2.2.0) in place of a client secret. A code the token endpoint refuses
  with `invalid_grant` ends the sign-in with `401` and asks the steward to
  sign in again, where it answered `502` (RFC 6749 §5.2) (#1107).
- `ihe-iti` 0.45.1 takes `ihe-atna` on any line from 0.48 to 0.50
  (`>=0.48.0, <0.51`), so a product on `ihe-atna` 0.50 carries one copy of
  it. `nl-generic-functions` 0.45.1 is rebuilt against the same pins.
  Nothing a caller uses changes (#1107).
- FerroPIX publishes only its own images on GHCR. The Docker Hub images its
  test suite, CI, kind lane and quickstart pull come from the FerroHEALTH
  family mirror, `ghcr.io/ferrohealth/mirror`, which keeps each image's tag
  and digest (#1108).
- The console moves to FerroUI 0.6.14 and the server to `ferrobridge-hl7v2`
  0.59.0, one copy of each. Nothing a caller or an operator sees changes (#1113).
- An ITI-119 match and an ITI-104 or ITI-8 revision read a narrowed phonetic block with two array probes of the phonetic index, which now keeps an absent birth month as `0` and an absent given-name initial as `''` (migration `0061`). PostgreSQL joins the two probes as one bitmap and fetches each block row it returns once, under a prepared statement's plans too. On a store whose blocks are spread over the heap, a 240-record block narrowed to 37 records reads 40 shared buffers for ITI-119 where it read 179, and 39 for the feed where it read 47. A match reads the unretired identifier domains once for the whole read. The budget cases read 38 buffers for ITI-119, 241 and 126 for ITI-104 and 80 for ITI-8, where they read 39, 242, 130 and 84 (#1115).
- The operator console is rebuilt as a Laravel for Rust app with Inertia and
  React pages drawn with FerroUI's `@ferrohealth/ui`, in the approved
  layout: the sidebar of Work, Patients, Registry, Trail and Console, the
  product switcher, the ⌘K search and the `?` shortcuts. Sign-in runs
  through `ferrohealth-session` 0.45.0, every answer is `no-store`, no
  answer carries a token, page history is encrypted, and a nonce-based
  Content-Security-Policy admits only the console's bundle. This release
  serves the sign-in pages and the overview; the other pages follow under
  #1120 (#1127).
- Breaking: the console reads `APP_KEY` (required) and `APP_URL`, listens
  on `SERVER_HOST` and `SERVER_PORT` (3000 in the image), answers its
  health check at `GET /up`, and has no `serve` subcommand; `[server]`,
  `[server.tls]`, `[jose]` and `[telemetry]` are gone from its file, which
  gains `[site]`. TLS ends at the ingress. The Helm chart (0.6.0) takes
  `console.url` and `console.appKey.existingSecret`, and the compose
  quickstart reads `secrets/console.env` (#1127).
- The console pins `@ferrohealth/ui` 0.10.0: the product switcher shows each
  product's mark, the sign-in stopped page and Log out are the library's,
  and dates follow the browser's time zone until preferences name one
  (#1128).
- The console's overview follows the approved design: the open pairs, the
  auto-link rate, the records fed today and the merges of the week as
  figures, a Needs attention list, the queue depth over 30 or 7 days, the
  feeds per hour by channel, the listeners card and the oldest pairs, each
  opening its pair (#1129).
- The console pins `@ferrohealth/ui` 0.11.0 and passes the signed-in
  steward to the account menu as its viewer (#1129).
- The console pins `@ferrohealth/ui` 0.15.0: the Dashboard draws records fed
  per hour as stacked bars by channel, lags read through the library's
  duration format, a source's messages show their time of day and the side
  sheets take the library's sizes. The agent kit's pin guard is
  `console_pins_guard.sh`, which also reads a `laravel-rust` pin the console
  inherits from the workspace (#1130).
- `GET /operator/matching` gives each field the weight it adds to a score
  when it agrees (`agree`) and when it differs (`disagree`) (#1131).
- A queue row's sides and a pair's records carry the name, birth date and
  sex as one `summary`, and a pair's record lists its person's identifiers
  with their state and last feed and counts the person's live records
  (#1133).
- The dashboard's **Oldest in the queue** names each pair's person (name, birth
  date and sex) and the sources of its two records, as the review queue
  does. `GET /operator/overview` lists its oldest candidates as queue rows
  and records the persons they show as the queue does: a `view` steward
  action and a BALP Patient Query record per person (#1148).
- `GET /operator/configuration` answers the server's running settings as
  `ferropix config check` renders them, grouped by top-level table, each key
  with its TOML value and where it came from, every secret shown as `***`.
  Breaking: the document drops `mode`, its sections are named by `table`,
  the matching settings and the built-in rules leave it (the matching
  settings are `GET /operator/matching`), and `built_in` is no longer an
  origin (#1151).
- `GET /operator/actions` pages by `offset` and answers `total`, the actions
  its filter matches, and an export cut at its limit names the offset of
  the rest in `x-ferropix-next`. Breaking: the `after` cursor and `next`
  are gone (#1152).
- The console is on `@ferrohealth/ui` 0.16.0. The audit trail filters by a
  range of days in one calendar and opens a person from its row, and the
  command menu opens the keyboard shortcuts through the shell (#1156).
- The console's Overview is drawn by `@ferrohealth/ui` 0.18.0's overview
  layout, the shape every FerroHEALTH console's first page shares. It shows
  what it showed before; when nothing needs attention it now says so in one
  line (#1159).
- The console is drawn with FerroUI's `@ferrohealth/ui` 0.21.0 and shows an
  identifier as `•••• 123`, read aloud as "ending in 123". The operator API
  sends an identifier and a pseudonym as `last`, its last three characters
  and never more than half of it, in place of `masked`: a client that read
  `masked` reads `last` (#1161).

### Fixed

- A client FerroPIX builds over the rustls defaults, the console's client of
  the server included, falls back to X25519 again with a peer that lacks
  X25519MLKEM768, where rustls 0.23.48 made it agree on P-384. FerroPIX takes
  `ferrohealth-server` 0.16.5, whose `run::Run` installs the family provider
  as the rustls process default, with `ferrohealth-telemetry` 0.6.4 and
  `ferrohealth-usage-report` 0.9.1 (#1047).
- The quickstart (`compose.yaml`) pulls PostgreSQL and its nginx audit sink
  from `ghcr.io/ferrohealth/mirror`, the family GHCR mirror of the Docker
  Hub images with the same tags and digests, and pulls nothing from Docker
  Hub. The test suite, CI and the kind lane pull from the same mirror, so a
  broken Docker Hub download no longer fails a run (#1058).
- A read of the review queue, `GET /operator/candidates`, writes a `view`
  steward action for each person the page shows, so the audit trail says who
  saw the names and birth dates it lists, as the person page does. A page
  that shows no candidate writes none (#1121).
- The pair view (`GET /operator/candidates/{id}`), the merge preview
  (`GET /operator/merges/preview`) and both operator searches write a `view`
  steward action for each person they show, as the person page and the queue
  do, so the audit trail says who saw the names and birth dates they show. A
  search that finds no one writes none (#1123).

## [0.0.62] - 2026-12-08

### Changed

- An ITI-104 revision sends 11 statements to the store where it sent 18:
  the version, its identifiers, its head and its steward action are one
  statement, the records of every blocking key are one read, the record's
  person is read with its lock, and the persons are ranked in the statement
  that checks them. An ITI-8 revision sends 12 where it sent 18. A revision
  of unchanged demographics passes over each open candidate it scores the
  same before the insert, so it takes no row lock on it and writes no WAL
  for it: over a block of 27 graded pairs it writes 3,375 bytes of WAL where
  it wrote 4,845. On the 1M-person capacity store, feeds offered at 2,000 a
  second are answered at about 725 to 790 a second where 410 to 545 were,
  and at 500 a second the p99 falls from 470 ms to 64 ms (#1016).
- A PDQm search (ITI-78) and match (ITI-119) read the identifiers of every
  person they answer in one statement, where they read them one person at a
  time, begin their read-only snapshot with its isolation in the `BEGIN` that
  opens it, and read the identifier domains only when an identifier needs
  them: a search answering ten persons sends 6 statements where it sent 16. An
  XCPD query and an operator read begin their snapshot the same way (#1017).
- The feed asks whether a steward held a pair to be two patients only for a
  pair it is about to queue, and answers it through an index of the
  not-a-match decisions, where it asked for every pair it scored and read
  every not-a-match row to answer: on the 1M-person capacity store the
  candidates statement reads 120 shared buffers a call where it read 226,
  and over a block of 27 graded pairs a revision reads 913 where it read
  961. The migrations build the index (#1021).
- The feed's blocking read takes each record's person, active and removed
  flags and the identifiers its current version carries from the head's
  block row, where it read the record's open link and its identifiers
  beside it: a revision over a block of 309 records reads 961 shared
  buffers where it read 1,987, and on the 1M-person capacity store the read
  takes 4.8 ms where it took 13.2. Feeds offered at 2,000 a second are
  answered at about 895 to 925 a second where 610 to 695 were, and at 500 a
  second p99 is 27 ms. `ferropix db migrate` (and `serve`, unless
  `db.migrate = false`) fills the new columns a thousand records at a time (#1021).
- The server builds on `ihe-atna` 0.45.0, which widens its `openehr-*`
  requirement for FerroEHR's 0.9 crates, so a product that takes
  `ihe-atna` 0.45 and `ihe-iti` resolves one copy of it (#1033).
- `ihe-iti` 0.40.0 requires `ihe-atna` 0.45, a public dependency whose
  `user` model it exposes, and `nl-generic-functions` 0.40.0 builds on
  that `ihe-iti`. This breaks the 0.39 API by type only: a consumer moves
  its `ihe-atna` requirement to 0.45 and its `ihe-iti` and
  `nl-generic-functions` pins to `=0.40.0`, with no source change (#1033).

## [0.0.61] - 2026-12-08

### Changed

- The server builds on `ferrohealth-telemetry` 0.6.3, whose console writer
  joins the lines queued when it wakes into one write, and on `ihe-atna`
  0.44.1, whose audit spool wakes its writer only when the writer waits
  (#752).
- `ihe-iti` and `nl-generic-functions` 0.39.0 build on `ihe-atna` 0.44, the
  workspace pin this change moves. The perf gate runs `ferrohealth-perf`
  0.27.0 (#752).
- The refusal of a database transport under `profile = "production"` reads
  `profile = "production" refuses the database transport;
  db.unverified_transport = true accepts it with a warning at the start`,
  followed by the family's shared refusal from `ferrohealth-config` 0.5.2,
  which names the key, the `sslmode` and the `verify-full` rule. A URL that
  names no `sslmode` is reported as naming none, where it was reported as
  `prefer`. `Error::UnverifiedDatabase` carries that shared
  `TransportError` as its source in place of its own key and mode (#994).
- `ihe-iti` and `nl-generic-functions` 0.38.2 require `ferrohealth-config`
  `=0.5.2`, the workspace pin this change moves (#994).

### Security

Shipped with functional changes because: the fixes are dependency moves with no code change, and the pending changes beside them (#752, #994, #1019) are moves to family crates (`ferrohealth-telemetry` 0.6.3, `ihe-atna` 0.44.1, `ferrohealth-config` 0.5.2 and FerroBRIDGE's 0.52 libraries) already merged on `main`, which keeps no maintenance branch; whoever cuts the release rereads this and cuts a security-only patch of 0.0.60 instead if those changes are not ready to ship.

- FerroPIX takes `serde_json` 1.0.157, which fixes RUSTSEC-2026-0649 and
  RUSTSEC-2026-0650 (`security/vex/serde-json.openvex.json`). Through
  1.0.156, with the `raw_value` feature compiled in, a `RawValue` read from a
  `Map` was not validated as one JSON value, and an input that nests the
  `$serde_json::private::RawValue` key bypassed the nesting limit of 128, so
  reading it into a `Value` could overflow the stack and abort the server.
  `ferrohealth-smart` reads a bearer token into a `Value` before it checks
  the signature, so 0.0.60 and the earlier releases are judged affected (#1014).
- The server checks its bearer tokens with `ferrohealth-smart` 0.41.3, which
  reads no JWS segment into a `serde_json::Value` before the signature is
  checked and refuses each compact segment past 16 KiB before decoding it, so
  a caller with no credentials no longer reaches the parse path
  `security/vex/serde-json.openvex.json` judges. The server also builds on
  FerroBRIDGE's `ferrobridge-hl7v2` 0.52.1, `ferrobridge-validator` 0.35.1
  and `ferrobridge-term` 0.34.1. `ihe-iti` and `nl-generic-functions` move to
  0.39.1, because their packaged manifests name the new `ferrohealth-smart`
  dev-dependency; nothing they export changes (#1019).

## [0.0.60] - 2026-12-06

### Fixed

- The compose quickstart runs a development audit sink, `audit-sink`, over
  https under a development CA, and the server sends its audit records
  there. Before, the server kept them in its spool with no repository to
  take them, and after about 30 000 audited requests it refused every
  request with `503` (#986).
- The compose quickstart's PostgreSQL serves TLS 1.3 alone and refuses a
  connection over the network without TLS, and the server verifies its
  certificate and name under `sslmode=verify-full`. Before, the quickstart
  set `[db] unverified_transport = true` and the server reached the database
  in plain text. The one-shot `dev-tls` service (formerly `audit-sink-tls`)
  makes the development CA and the certificates of the audit sink and of
  PostgreSQL, and the server reads the CA at `/etc/dev-ca/ca.pem`. The URL
  in `secrets/ferropix-db-url` now ends in
  `?sslmode=verify-full&sslrootcert=/etc/dev-ca/ca.pem`: write it again
  before you start an existing quickstart, which the server otherwise
  refuses (#988).
- The chart takes `database.caConfigMap` and `database.caConfigMapKey`
  (default `ca.crt`), an existing ConfigMap holding the PEM CA certificate
  PostgreSQL's certificate chains to, and mounts it read-only at
  `/etc/ferropix-db-ca/ca.crt` for the URL's `sslrootcert`, so a pod can
  verify a database under a private CA; `extraVolumes` and
  `extraVolumeMounts` add volumes to the server's pod. The
  cluster check's PostgreSQL serves TLS 1.3 under a development CA and no
  longer needs `config.db.unverified_transport`, which no file FerroPIX
  ships sets; `scripts/checks/post-quantum.sh` refuses a committed
  configuration that sets it (#988).
- Under `profile = "production"` the server judges a database URL's
  `hostaddr` in place of its `host`: a URL naming `host=localhost` with a
  `hostaddr` on the network is refused unless it names
  `sslmode=verify-full`. Before, the loopback host let it connect over the
  network with any `sslmode`. The check is now the family's shared rule,
  `ferrohealth_config::libpq::judge_transport`, and its refusal cites
  PostgreSQL 19 documentation, section 32.19, Table 32.1 (#990).
- `ihe-iti` and `nl-generic-functions` 0.38.1 require `ferrohealth-config`
  `=0.5.1`, the workspace pin this change moves (#990).

## [0.0.59] - 2026-12-06

A transport security release that breaks a production `[db]` URL whose
`sslmode` does not verify the server. The operator console serves TLS from
the same `[server.tls]` table as the server, the post-quantum inventory
counts the ML-DSA certificate rows and the store's PostgreSQL connection,
and the FerroPULSE usage report speaks TLS 1.3 alone by default. `ihe-iti`
0.38 and `nl-generic-functions` 0.38 move to `ihe-atna` 0.43 and
`fhir-types` 0.9, and the server builds on them.

### Added

- The operator console serves TLS when its `[server.tls]` is set, the same
  table as the server's: the listener offers X25519MLKEM768 first in the TLS
  1.3 key exchange, takes ML-DSA certificates and client certificates, and
  `ferropix-console healthcheck` probes it over TLS. `session.secure_cookie
  = false` is refused on a console that serves TLS. Before, the console
  served plain HTTP only, while the post-quantum inventory claimed a TLS key
  exchange on its listener (#968).

### Changed

- Breaking for a crate user: `ihe-iti` 0.37 requires `ihe-atna` ^0.41.0,
  where 0.36 required ^0.40.0, so a product that audits through
  `ehds-logging` 0.41 hands `ihe-iti` the same `ihe_atna::user::OnBehalfOf`
  and `AuditRecorder` types. `nl-generic-functions` 0.37 requires
  `ihe-iti` ^0.37.0. Neither crate changes a call; the server builds on
  `ihe-atna` 0.41 and answers nothing differently (#963).
- The post-quantum inventory counts the three TLS certificate rows safe, so
  the badge reads 14/14. IANA has assigned the TLS 1.3 ML-DSA signature
  schemes (0x0904 to 0x0906, draft-ietf-tls-mldsa-06), and tests show the
  listener presenting an ML-DSA-65 certificate and verifying an ML-DSA-65
  client certificate, the XCPD delivery client verifying an ML-DSA-65 chain
  to its trust roots and presenting an ML-DSA-65 identity, and, on Linux,
  the only release target, the same client verifying an ML-DSA-65 chain to
  a platform root (#967).
- The post-quantum inventory lists how the store's PostgreSQL connection
  verifies the server: under `sslmode=verify-full` a test shows sqlx
  verifying an ML-DSA-65 chain to `sslrootcert`, and the row names that
  `prefer`, the driver's default, and `require` verify no certificate. The
  configuration page says the same, and the badge reads 15/15 (#969).
- Under `profile = "production"` the server refuses a `[db]` URL to a host
  on the network whose `sslmode` does not verify the server's certificate
  and host name: `disable`, `allow`, `prefer` (also when the URL names no
  `sslmode`), `require` and `verify-ca`. Name `sslmode=verify-full`, with
  `sslrootcert` for a private authority. A loopback host or a Unix socket is
  accepted with any mode. `[db] unverified_transport = true` accepts a
  weaker mode, and the start then warns naming it; the compose quickstart,
  whose PostgreSQL serves no TLS, sets it (#972).
- Breaking for a crate user: `ihe-iti` 0.38 requires `ihe-atna` ^0.43.0
  and `fhir-types` 0.9, where 0.37 required ^0.41.0 and 0.8, so a product
  hands `ihe-iti` the `fhir-types` 0.9 R4 resources and the `ihe-atna` 0.43
  audit types it builds. `nl-generic-functions` 0.38 requires `ihe-iti`
  ^0.38.0 and `fhir-types` 0.9. Neither crate changes a call. For one cycle
  the server builds on the published `ihe-iti` 0.37.0 with `ihe-atna` 0.41
  and `fhir-types` 0.8.2, the line `ferrobridge-hl7v2` still builds on, and
  answers nothing differently (#975, #976).
- The server and the testkit build on the path `ihe-iti` and
  `nl-generic-functions` 0.38 again, with `ihe-atna` 0.43.0, `fhir-types`
  0.9.0, `ferrobridge-hl7v2` 0.51.0, `ferrobridge-validator` 0.34.0 and
  `ferrobridge-term` 0.33.0, so the build holds one copy of each family
  crate. The server answers nothing differently (#976).
- The FerroPULSE usage report speaks TLS 1.3 alone by default, with
  X25519MLKEM768 first, where it accepted TLS 1.2 as well
  (`ferrohealth-usage-report` 0.8.0). `usage_report.min_version = "1.2"`
  lowers the minimum. The CRL and OCSP sources of the revocation check are
  asked over the same TLS, and `healthcheck` speaks the versions its
  listener speaks (`ferrohealth-server` 0.16.3). The post-quantum inventory
  now lists the report under TLS 1.3 by default (#979).

## [0.0.58] - 2026-12-04

### Changed

- The server and the operator console move to `ferrohealth-smart` 0.41.0,
  `ferrohealth-server` 0.16.1 and `ferrohealth-session` 0.39.0, with
  FerroBRIDGE's `ferrobridge-term` 0.32, `ferrobridge-validator` 0.33 and
  `ferrobridge-hl7v2` 0.49 on `fhir-types` 0.8.2. The server and the
  testkit take the workspace `ihe-iti` and `nl-generic-functions` again,
  so the lock holds one copy of each. Both binaries name their own refusal
  bodies, so the RFC 9457 default of `ferrohealth-server` 0.16 changes
  nothing they answer.
  `ihe-iti` 0.36.2 and `nl-generic-functions` 0.36.2 require `fhir-types`
  ^0.8.2, the workspace pin (#941).
- The server, the operator console and the testkit build on `fhir-types`
  0.8.1 and `ihe-atna` 0.40.0, with FerroBRIDGE's `ferrobridge-term` 0.31,
  `ferrobridge-validator` 0.32 and `ferrobridge-hl7v2` 0.48 and the
  published `ihe-iti` and `nl-generic-functions` 0.35.0, so the lock holds
  one copy of each.
  `ihe-iti` 0.36.1 and `nl-generic-functions` 0.36.1 require `fhir-types`
  ^0.8.1, the workspace pin, where they required ^0.8.0 (#957).

## [0.0.57] - 2026-12-04

### Changed

- An ITI-83 lookup builds the record of its caller for the audit trail once per request where it built it twice, which takes 4 heap allocations off every lookup (#752).
- Breaking for a crate user: `ihe-iti` 0.36 and `nl-generic-functions` 0.36
  require `ferrohealth-smart` ^0.41, where they required ^0.40, so a
  product hands them a `ferrohealth-smart` 0.41 `OutboundClient` and moves
  to 0.41 with them. `ferrohealth-smart` 0.41 changes no call; its
  `server-tls` feature builds on `ferrohealth-server` 0.16. The server and
  the operator console stay on `ferrohealth-smart` 0.40 and the published
  `ihe-iti` 0.34 until FerroBRIDGE releases `ferrobridge-term` on 0.41
  (#941); nothing they answer changes (#950).

## [0.0.56] - 2026-12-03

### Changed

- Breaking for a crate user: `ihe-iti` 0.35 and `nl-generic-functions` 0.35
  build on `fhir-types` 0.8 and `ihe-atna` 0.40, so the FHIR R4 values they
  take and hand back are `fhir-types` 0.8 values and a product moves to
  `fhir-types` 0.8 with them. In `fhir-types` 0.8 the
  `CodeSystem/$lookup` property contract makes the value of the second
  subproperty level optional and adds `designation`; neither crate reads
  it. The server keeps `ihe-iti` 0.34 and `nl-generic-functions` 0.34 from
  crates.io on `fhir-types` 0.7 until FerroBRIDGE releases its libraries on
  0.8 (#941); nothing it answers changes (#940).

## [0.0.55] - 2026-12-02

### Changed

- Breaking: the server and the operator console move to `ferrohealth-smart`
  0.40.0, `ferrohealth-server` 0.15.0 and `ferrohealth-session` 0.38.0, and
  the server to the workspace `ihe-iti` and `nl-generic-functions` and
  FerroBRIDGE's `ferrobridge-term` 0.30, `ferrobridge-hl7v2` 0.47 and
  `ferrobridge-validator` 0.31, one copy of each. A handler that runs past
  `[server] request_timeout` answers `503` (RFC 9110 §15.6.4), a `timeout`
  `OperationOutcome` on the FHIR face and the XCPD gateway and an
  `about:blank` problem elsewhere, where it answered `408`; `408` now answers
  only a request whose body had not arrived (RFC 9110 §15.5.9). An issuer
  with `mapping = "ehdsi"` reads a MyHealth@EU contact point's attributes from
  the IHE IUA claims under `extensions.ihe_iua` (IHE IUA §3.71.4.2.2.1.1), as
  `ferrohealth-smart` 0.40 writes them. `ihe-iti` 0.34.1 and
  `nl-generic-functions` 0.34.1 render the same requirement from the
  workspace (#933).

## [0.0.54] - 2026-12-02

### Changed

- The server builds on the workspace `ihe-iti` and `nl-generic-functions`,
  `fhir-types` 0.7, `ihe-atna` 0.38.1 and FerroBRIDGE's libraries on 0.7
  (`ferrobridge-hl7v2` 0.46, `ferrobridge-validator` 0.30 and
  `ferrobridge-term` 0.29), so one copy of each is built. The FHIR Feed to
  the audit repository now waits the `Retry-After` an answer names before it
  sends the batch again (RFC 9110 §10.2.3), and the BALP record of an ITI-104
  message the Manager failed to apply carries the outcome of its answer:
  `8` (serious failure) where the server answers a `5xx`, `4` (minor
  failure) for a refusal of the request, and `0` for a removal of an
  identifier the cross-reference does not hold, which answers `200` (#925).
- Breaking: `ihe-iti` 0.34.0 and `nl-generic-functions` 0.34.0 build on
  `ferrohealth-smart` 0.40, so the `OutboundClient` and the endpoint tables
  their clients are built from are `ferrohealth-smart` 0.40 values, and a
  product moves to `ferrohealth-smart` 0.40 and the `ferrohealth-server` 0.15
  its `server-tls` feature builds on with them. No source of either crate
  changes. The server keeps the published `ihe-iti` 0.33.0 and
  `nl-generic-functions` 0.33.0 until FerroBRIDGE's terminology client moves
  to `ferrohealth-smart` 0.40 (#932).

### Fixed

- The BALP record of an ITI-83 query takes its outcome from the status the
  PIXm Manager answers, the rule the ITI-104 feed record follows: a query
  answered `503` because its pseudonym record could not be kept is recorded
  as `8` (serious failure), where it was recorded as `4` (minor failure) (#930).

## [0.0.53] - 2026-12-02

### Changed

- The server and the console write their console lines on one writer thread
  over a bounded, lossless channel (`ferrohealth-telemetry` 0.6.1), so no
  request worker waits on the stdout lock; the drain writes every queued line
  before the process ends (#908).
- The server and the console run on `ferrohealth-smart` 0.39.1,
  `ferrohealth-session` 0.37.1 and `ferrobridge-hl7v2` 0.44, and the tests of
  `ihe-iti` 0.32.2 and `nl-generic-functions` 0.32.3 on `ferrohealth-smart`
  0.39.1 (#910).
- `nl-generic-functions` 0.32.2 and the server's tests check their JSON
  against its schemas with `jsonschema` 0.63 (#912).
- `ihe-iti` 0.33 documents the request-id entity of its server-side audit
  records as the BALP 1.1.4 `entity:transaction` slice, and the book and the
  architecture page cite IHE ITI TF-2 Appendix Z.9.1 for the map from an
  HL7 v2 assigning authority to a FHIR `Identifier.system`. Behaviour is
  unchanged (#913).
- The HL7 v2 face runs on `ferrobridge-hl7v2` 0.45, with
  `ferrobridge-term` 0.28 and `ferrobridge-validator` 0.29. A failed
  `accept` on the MLLP listener is logged and the listener goes on
  accepting, where it stopped the face. The new `[hl7v2] max_connections`
  (256 by default, above 0) bounds the MLLP connections open at once; a
  connection accepted past it is closed and logged before any byte is read (#917).
- Breaking for a crate user: `ihe-iti` 0.33 and `nl-generic-functions` 0.33
  build on `fhir-types` 0.7 and `ihe-atna` 0.38, so the FHIR R4 values they
  take and hand back are `fhir-types` 0.7 values and a product moves to
  `fhir-types` 0.7 with them. `fhir-types` 0.7 adds `useSupplement` to the
  `CodeSystem/$validate-code` contract and changes nothing else. The server
  keeps `ihe-iti` 0.32 and `nl-generic-functions` 0.32 from crates.io on
  `fhir-types` 0.6 until FerroBRIDGE releases its libraries on 0.7 (#925);
  nothing it answers changes (#926).

## [0.0.52] - 2026-11-30

### Changed

- `nl-generic-functions` 0.31.2 and the server's and console's tests verify
  and sign their synthetic tokens with `jsonwebtoken` 12, which refuses an
  empty HMAC key and an unknown critical header extension (#900).
- `ihe-iti` 0.32.0 builds on `jiff` 1.0, `fhir-search` 0.2, `ihe-atna` 0.34
  and `ferrohealth-smart` 0.39, so the times, audit records and outbound
  client it takes or hands a caller come from those lines, and
  `nl-generic-functions` 0.32.0 builds on `jiff` 1.0, `fhir-search` 0.2,
  `ferrohealth-smart` 0.39 and `ihe-iti` 0.32. The server takes
  `ferrohealth-server` 0.14.1, which `ferrohealth-smart` 0.39 requires (#902).
- The server and the console run on `jiff` 1.0, `fhir-search` 0.2,
  `ferrohealth-smart` 0.39, `ferrohealth-session` 0.37,
  `ferrohealth-usage-report` 0.7, `ihe-atna` 0.34, `ferrobridge-hl7v2` 0.43,
  `ferrobridge-term` 0.27 and `ferrobridge-validator` 0.28, on the path
  crates `ihe-iti` and `nl-generic-functions` 0.32.1 (#903).

## [0.0.51] - 2026-11-28

### Changed

- The server and console images build on the current
  `gcr.io/distroless/static-debian13:nonroot` digest, and the compose
  quickstart's development issuer is `mock-oauth2-server` 7.0.2 (#674).
- The server and the console run on `fhir-types` 0.6, `ihe-atna` 0.33,
  `ferrobridge-hl7v2` 0.42, `ferrobridge-term` 0.26 and
  `ferrobridge-validator` 0.27, on the path crates `ihe-iti` and
  `nl-generic-functions` 0.31.1 (#891).
- `ihe-iti` 0.31.0 builds on `fhir-types` 0.6 and `ihe-atna` 0.33, so the
  FHIR resources it hands a caller and its audit records come from those
  lines, and `nl-generic-functions` 0.31.0 builds on `fhir-types` 0.6 and
  `ihe-iti` 0.31 (#892).

## [0.0.50] - 2026-11-28

### Changed

- The server and the console run on `ferrohealth-server` 0.14,
  `ferrohealth-config` 0.5, `ferrohealth-telemetry` 0.6,
  `ferrohealth-usage-report` 0.6, `ferrohealth-smart` 0.38.2,
  `ferrohealth-session` 0.36, `ihe-atna` 0.32 and `fhir-types` 0.5, on the
  path crates `ihe-iti` 0.30.2 and `nl-generic-functions` 0.30.1, which
  require `ferrohealth-smart` 0.38.2, the release that keeps an outbound client's
  endpoint cleared for revocation. Every outbound `tls` table verifies a peer
  by its root: a chain to a root of `trust_roots_file` connects only once a
  revocation check cleared its endpoint, at the start and every 4 minutes,
  failing closed when no CRL or OCSP source answers, and the XCPD delivery
  keeps its reply endpoints cleared; a root of the new
  `trust_roots_without_revocation_file` is trusted with no revocation check
  and named at the start (#869).

## [0.0.49] - 2026-11-28

### Changed

- `ihe-iti` and `nl-generic-functions` 0.30.0 build on `fhir-types` 0.5, `ihe-atna` 0.32, `ferrohealth-smart` 0.38 and `ferrohealth-config` 0.5, with `ferrohealth-server` 0.14 beneath, whose outbound TLS verifies a chain to a root of `trust_roots_file` by webpki and opens a connection only once a revocation check cleared it, and trusts one to a root of `trust_roots_without_revocation_file` with no revocation check. The server and the console stay on the published 0.29.0 until FerroBRIDGE publishes its crates on that set (#869).

### Removed

- The refusal by name of `trust.post_quantum_only`, kept for 0.0.48, is removed. A configuration that still sets it is refused at start as an unknown key in `[trust]`; the switch is `[auth] post_quantum_only` (#853).

## [0.0.48] - 2026-11-28

### Added

- ihe-iti 0.29.0 matches a patient by demographics in ITI-119: `MatchInput` carries the input Patient's name, birth date, gender, birth place (the core `patient-birthPlace` extension) and nationalities (`patient-nationality`) beside or without an identifier (IHE PDQm §2:3.119.4.1.2), refuses a country that is no ISO 3166-1 code, a birth date that is no FHIR date and a name or place that names nothing, and shows none of them in `Debug`. A match without exactly one identifier records no patient entity in its audit record. nl-generic-functions 0.29.0 builds on it (#865).

### Changed

- The server and the console move to `ferrohealth-smart` 0.36, `ferrohealth-session` 0.33, `fhir-types` 0.4, `ihe-atna` 0.31 and FerroBRIDGE's `ferrobridge-term` 0.24, `ferrobridge-hl7v2` 0.40 and `ferrobridge-validator` 0.25, and build `ihe-iti` and `nl-generic-functions` from the workspace again; `ihe-iti` and `nl-generic-functions` 0.29.0 carry the manifest without the temporary pins (#853).
- `[trust] post_quantum_only` is replaced by `[auth] post_quantum_only`, which `ferrohealth-smart` reads and applies when it resolves `[auth]`. A configuration that still sets `trust.post_quantum_only` is refused at start with a message naming `auth.post_quantum_only`; move the switch into `[auth]` (#853).
- The HL7 v2 face writes the system of a PID-3 identifier whose assigning authority has no ISO or UUID universal id from the identifier `NamingSystem` the terminology server registers for that authority (`NamingSystem?kind=identifier&value=<authority>`). Register one per assigning authority your senders use; an unregistered authority leaves the identifier's system unwritten, and a refused search is answered `AR`. Each authority's answer is held for 10 minutes across messages, so a steady feed searches once per authority in that period (#853).
- The ITI-93 message of a merge names the deprecated Patient by the identifiers its records held before the merge, in each domain's system, beside its master identifier (PMIR 1.6.0 §2:3.93.4.1.2.4, the Merged Patient Profile leaves `Patient.identifier` at 0..*), and the delete entry of a deleted master identity carries the deleted Patient with the identifiers it held (the History Bundle Profile's `PMIREntryDelete.resource`, 0..1). A Patient Identity Consumer that keys its state by source identifier learns from the message which identifiers the change concerns. In ihe-iti 0.29.0, `pmir::server::notification::Notice::Deleted` carries that `Patient` in place of its id (#868).

### Fixed

- ihe-iti's `PmirSubscriber::find` reads a `405` answer to the `Subscription?url=` search as `Search::Unsupported`, as it reads `400` and `404`, so a subscriber adopting by search goes on to create its subscription against a Registry that serves only the ITI-94 create, read, update and delete PMIR §2:3.94 defines, FerroPIX's own among them (#870).

## [0.0.47] - 2026-11-27

### Changed

- `ihe-iti` 0.28.0 and `nl-generic-functions` 0.28.0 are built on `fhir-types` 0.4, `ihe-atna` 0.31 and `ferrohealth-smart` 0.36, the line the FerroHEALTH family moves to in this round of releases. Their public API carries those crates' types, so a caller moves with them. The server and the console stay on the published 0.27.0 crates and on `ferrohealth-smart` 0.35 until FerroBRIDGE's terminology client moves to 0.36 (#853).

## [0.0.46] - 2026-11-27

### Added

- The book explains how FerroPIX manages patient identity on one page: the identity sources, the cross-reference the PIXm, PDQm, PMIR, HL7 v2 and XCPD faces share, merge and unmerge, and pseudonyms with their forward-only translation, each rule cited to its IHE section or labelled as FerroPIX's own design (#830).
- The book has an upgrade page (the checks before, the migrations and images, rolling back, the checks after) and a table of what FerroPIX stores and how each store is kept (#833).
- The book has a tutorial, Your first integration, whose requests a test sends to the server and PostgreSQL in CI, a command-line reference for `ferropix` and `ferropix-console` generated from their `clap` definitions, and a problem type table generated from the server's problem types, each held to the code by a drift test (#834).
- Post-quantum JOSE signatures (RFC 9964). `[trust] post_quantum_only = true` verifies access tokens with ML-DSA-44, ML-DSA-65 or ML-DSA-87 alone: every issuer `algorithms` list left at the default becomes the three ML-DSA parameter sets, and a list naming another algorithm stops the start. The console's sign-in now accepts an ID Token signed with ML-DSA beside the classical algorithms, and its `[jose] post_quantum_only = true` accepts ML-DSA alone. A Nuts holder key may be an ML-DSA key, which signs the presentation with its parameter set where the Authorization Server lists it in `vp_formats` (the holder took only P-256 and P-384 keys before). The configuration page shows a `private_key_jwt` client with an ML-DSA-65 key. The post-quantum inventory states what `ferrohealth-smart` 0.35.0 accepts and signs on each JOSE row, counts those rows in the post-quantum configuration, and cites RFC 9881 and draft-ietf-tls-mldsa-06 for the TLS certificate row (#843).

### Changed

- The book is organised as tutorials, how-to guides, reference and explanation, opens on a page that sends each reader to their first page, and splits the Helm chart, running the console and the audit trail onto pages of their own; every published address stays (#831).
- `ihe-iti` 0.27.0 and `nl-generic-functions` 0.27.0 are built on `ihe-atna` 0.30, the FerroAUDIT release whose `user` and BALP types `ihe-iti` takes in its public API (`received::Received`, the mCSD audit), and the server pins `ihe-atna` `=0.30.0`. A product that depends on `ihe-iti` and on `ihe-atna` or `ehds-logging` 0.30 now builds with one `ihe-atna` crate. The move is breaking for a caller that names `ihe-atna` 0.29 types, hence the minor step of both crates (#850).

### Removed

- The book no longer narrates past incidents, dated measurements or one-time upgrade steps inside its pages, says the POST rule for identifier lookups once, and types no version that moves (#832).

### Fixed

- The book's configuration page counts the quickstart's three identifier domains and lists `ferropix matching estimate`, the deployment page's Helm example names an issuer without the `kind` the server refuses, and the console page's configuration table renders whole (#829).
- The `source-not-admitted` problem type's title names only issuers, since a Basic user is never a Source, and `ferropix --help` names every profile the server serves (#841).
- The server image's description label and its GHCR package description name every profile the server serves: PIXm, PDQm, PMIR, XCPD and the HL7 v2 PIX and PDQ transactions (#845).

## [0.0.45] - 2026-11-26

### Changed

- `ihe-iti` 0.26.0 and `nl-generic-functions` 0.26.0 ask `fhir-types` for R4's resources only (`r4-resources`) where their FHIR features asked for `resources`, which compiles the resources of every FHIR release a build enables. A product that enables STU3, R4B, R5 or R6 for itself no longer compiles those releases' resources through these crates. A product that took another release's resources from them turns on `fhir-types/<release>-resources` itself (#823).

## [0.0.44] - 2026-11-26

### Changed

- `ihe-iti` 0.25.0 and `nl-generic-functions` 0.25.0 build on `fhir-types` 0.3, so the FHIR resources they take and return are 0.3's, and a product on `fhir-types` 0.2 moves with them. `fhir-types` 0.3 puts `NamingSystem` in its `terminology` root set, a new `Resource` variant that breaks an exhaustive match. The server moves to `fhir-types` 0.3.0, with `ferrobridge-term` 0.22, `ferrobridge-hl7v2` 0.36, `ferrobridge-validator` 0.23 and `ihe-atna` on it (#820).

## [0.0.43] - 2026-11-25

### Changed

- `ihe-iti` 0.24.0 and `nl-generic-functions` 0.24.0 build on `ferrohealth-smart` 0.35, so the `OutboundClient` and endpoint types they take are 0.35's, and a product on 0.34 moves with them. The server and the console move to `ferrohealth-smart` 0.35.0 and `ferrohealth-session` 0.30.0, with `ferrobridge-term` 0.21, `ferrobridge-hl7v2` 0.35 and `ferrobridge-validator` 0.22 on it. The Nuts holder key of `nl-generic-functions` signs its presentations through `ferrohealth-smart`'s `jws` module and no longer depends on `jsonwebtoken`: `HolderKey::algorithm` returns `ferrohealth_smart::jws::algorithm::Algorithm`, `HolderKey::public` and `VerificationMethod::public_key_jwk` return `ferrohealth_smart::jws::jwk::Jwk`, `HolderError::Pem` and `HolderError::Curve` carry its `KeyError`, `NutsAuthError::Sign` its `JwsError`, and the holder key may also be given in SEC 1 PEM (#817).

## [0.0.42] - 2026-11-25

### Added

- The server and console listeners, every client FerroPIX builds and the
  PostgreSQL connection offer the hybrid key exchange X25519MLKEM768
  (RFC 10024) first, through `ferrohealth-server` 0.12.4, and agree on
  X25519, P-256 or P-384 with a peer that lacks it. `docs/post-quantum.md`
  and `conformance/post-quantum.tsv` list every cryptographic use, and the
  README badge counts the safe ones (#810).

### Changed

- `ihe-iti` 0.23.0 requires `ihe-atna` 0.28, whose `user::PurposeOfUse`
  gains `text`, the purpose as the user stated it, and
  `nl-generic-functions` 0.23.0 requires `ihe-iti` 0.23.0. Both are breaking
  for a consumer that names `ihe-atna` types: move `ihe-atna` to 0.28 with
  them and give every `PurposeOfUse` literal its `text` (#811).

## [0.0.41] - 2026-11-25

### Added

- `ihe-iti` adds the PIXm Patient Identity Source (ITI-104) behind
  the new `pixm-source` feature: `pixm::source::PixmSourceClient` sends Add
  or Revise Patient and Resolve Duplicate Patient as the conditional update
  `PUT [base]/Patient?identifier=system|value` and Remove Patient as the
  conditional delete, over the same outbound client and credentials as the
  ITI-83 Consumer. Each answer is a typed outcome: `Fed::Created` (`201`),
  `Fed::Updated` (`200`), `Removed::Deleted` (`200`, `204`),
  `Removed::Accepted` (`202`), `SourceError::NotSelective` (`412`) and
  `SourceError::Rejected` with the status and the `OperationOutcome` issue
  types for any other answer. With `balp`, each message is recorded as the
  PIXm Feed Update or Delete Source audit profile fixes it
  (§2:3.104.5.1.1), and the vendored PIXm package now carries those two
  profiles and their examples (#799).

### Changed

- `ihe-iti` 0.22.0 requires `ihe-atna` 0.27 and builds on `fhir-types` 0.2,
  and `nl-generic-functions` 0.22.0 requires `ihe-iti` 0.22.0. Both are
  breaking for a consumer that names types from those crates: move
  `ihe-atna` to 0.27 and `fhir-types` to 0.2 together with them. The server
  takes FerroBRIDGE's crates on `fhir-types` 0.2 (`ferrobridge-hl7v2` 0.28,
  `ferrobridge-validator` 0.20, `ferrobridge-term` 0.19) (#803).

## [0.0.40] - 2026-11-25

### Changed

- The performance gate installs ferrohealth-perf 0.15.0, and CI holds each hot transaction (ITI-104, ITI-83, ITI-78, ITI-119 and ITI-8) to a budget of statements, shared buffers, write-ahead log, audit bytes and answer bytes per request (#713).
- The connection pool pings a connection only when it sat idle for a second or more, so a request on a busy server no longer sends a ping round trip before its first statement (#714).
- An ITI-83 or ITI-9 query reads the cross-reference, the target domains it names and the person's pseudonyms in one statement under one snapshot, where it sent about seven, and the identifiers of a PDQm `Patient` are read in one statement, where they took two (#715).
- A feed takes the advisory locks of its identifiers and persons in one statement, in the same key order, in place of one round trip per lock (#716).
- A feed inserts the identifiers a version carries in one statement, where it sent one statement per identifier (#717).
- The store finds a record's open link through a partial B-tree index on `pix.link (record_id)` where the link is open, which every PIX query, PDQm read and feed looks up, beside the GiST index that keeps a record in one person at a time (#718).
- An ITI-78 or ITI-21 search reads each person's searchable values from an index FerroPIX keeps in step with every change, so its cost no longer grows with the number of persons; before, every search read every person's demographics (#722).
- The two text blocking keys live beside each record's head (`pix.record_block`), written by the statement that moves the head version, instead of on every version. A feed's blocking read and an ITI-119 match touch only the current records that carry the key, so their cost no longer grows with each record's history. The migration fills the keys of every head in batches of 1,000 and drops the version columns and their indexes (#724).
- Each feed writes less to the database log: the version and carried-identifier rows drop the primary keys nothing reads by, the identifier rotation (`db reseal`) walks the rows by their keys, and the steward history keeps only the indexes it reads. An ITI-104 revision writes 2,439 bytes of log in place of 2,898 (#730).
- An ITI-8 message's HL7 v2 table values are translated in one FHIR `batch` request to the terminology server, where each value took a `ConceptMap/$translate` call of its own, on `ferrobridge-hl7v2` 0.25.1 and `ferrobridge-term` 0.17.1. The terminology server must accept a `batch` Bundle at its base (#734).
- The audit spool writes the records that arrive together as one file with one flush to the disk, and sends them to the audit repository as one batch Bundle (ihe-atna 0.24.0), so an audited transaction no longer waits for a flush of its own. `ihe-iti` and `nl-generic-functions` move to 0.19.0 on it, and `ihe_atna::atna::feed::FeedClient::post` returns a `FeedAnswer`; a dependant moves ihe-atna to 0.24 with them. A spool directory an older FerroPIX wrote holds `.msg` files the server refuses at start: let the older server deliver them, or move them out, before you upgrade (#735).
- Each record head keeps its scoring features, the normalised fields the scorer compares, beside its blocking keys in `pix.record_block`, written by the statement that moves the head. A feed and an ITI-119 match score each candidate from them, so no candidate's demographics are read or parsed into a `Patient`; a match over a block of 282 records takes 2.9 ms where it took 9.9 ms. `db migrate`, and `serve` while it migrates, fill the features of every head written under another normalisation, a thousand at a time; `serve` with `[db] migrate = false` refuses to start until `db migrate` has run (#747).
- A feed writes the candidates of every pair it grades, with their steward actions and the steward's earlier not-a-match decisions checked, in one statement, and reads whether each graded pair's persons are master identities in one more, where it sent four statements for each pair; a revision over a block of 27 graded pairs sends 22 statements where it sent 101 (#752).
- The feed's and ITI-119's blocking reads carry the identifiers each found record's head holds in `local` domains, read by one index scan over all of them in the same statement, where a second statement read them and joined every record again: an ITI-104 revision and an ITI-119 match send one statement fewer, and a revision over a block of 309 records reads 2,041 shared buffers where it read 2,358 (#752).
- The audit spool comes from `ihe-atna` 0.24.3: one writer thread appends each batch of BALP records to one segment with one flush, where every record of a lookup cost a file, a task and two flushes, and a large backlog opens in seconds. At 5,000 records per second a segment holds about 3,600 records where it held one (FerroHEALTH/FerroAUDIT#264, #263, #267) (#752).
- The store keeps each candidate's and probabilistic link's evidence in a versioned binary layout of its own, each name a code and each masked value as the count of the bullets it opens with and the characters it shows, where it kept JSON: an open candidate's row takes about 325 bytes where it took about 1,920, so the candidates of the million-person capacity store need about 5 GB where they took 27 GB. `ferropix db migrate`, and `serve` while it migrates, pack every stored evidence between two migrations a thousand rows at a time, and the next migration drops the JSON. The steward console shows the same evidence as before (#752).
- `serve` with `[db] migrate = false` refuses to start while a migration of its set is not applied to the store, naming how many are missing (#752).
- A revision that states the demographics of the record's head before it no longer rewrites the open candidates it scores to the same score, grade and evidence, and records no steward action for them; a revision over a block of 27 graded pairs sends 101 statements where it sent 128 and writes 4,799 bytes of WAL where it wrote 34,696. A steward's decision now stands when a record's head states the same demographics as the version the steward read, so a decision after a feed that changed only identifiers or other fields the matcher does not compare is accepted where it was refused `409` (`docs/architecture.md` §5.3) (#752).
- The cross-reference statement behind ITI-83, ITI-78 and ITI-119 reads the person's open records once for their own and their carried identifiers, and checks for a record of an authoritative identifier from the chain it already read: an ITI-83 lookup reads 41 shared buffers where it read 76 (30 where it read 44 on a store of 1M persons), an ITI-78 search 45 where it read 76 and an ITI-119 match 57 where it read 88 (#762).
- A read's audit record is written once, and the record of its refusal only when a late spool write withdraws it, with each record's bytes written straight from the typed resource (ihe-atna 0.25.0): one ITI-83 read's records cost 5.3 µs and 112 allocations in place of 22.8 µs and 734. The JSON console no longer formats span fields that no line writes (ferrohealth-telemetry 0.5.1). `ihe-iti` and `nl-generic-functions` move to 0.20.0 on ihe-atna 0.25, and `ihe_atna::atna::spool::withdraw::Withdrawable` builds through `Exchange::withdrawable` or `Withdrawable::new`; a dependant moves ihe-atna to 0.25 with them. The written records are byte for byte those of 0.24 (#766).
- The quickstart's `hl7v2` profile runs FerroTERM 0.4.7, its latest release, in place of 0.4.2 (#768).
- Breaking: FerroPIX takes `ferrohealth-smart` 0.34 and `ferrohealth-session`
  0.29, and trusts a SMART authorization server, FerroSMART among them, with
  an `[auth.issuer.<name>]` table that names only its `issuer`. The caller is
  read from the token's standard claims: `typ` is `at+jwt`, `scope` is
  required, a token whose `sub` is its `client_id` is a machine's, and a user
  is named by their `fhirUser`. The authorization server's registry is the
  one list of clients, so a token whose `aud` names FerroPIX admits its
  client. The compose quickstart's development issuer signs `at+jwt` tokens (#779).
- Breaking: `ihe-iti` 0.21.0 and `nl-generic-functions` 0.21.0 take
  `ferrohealth-smart` 0.34, whose `OutboundClient`, `EndpointSection` and
  `ServerTls` their public API exposes: a product moves to
  `ferrohealth-smart` 0.34 with them (#779).
- Breaking: every identifier domain names the type of its identifiers,
  `identifier_type`, which `[[domain]]`, `POST /operator/domains` and the
  console's domain form require. The value set is the HL7 Identifier Type
  (`NI`, `SS`, `PI`, `MR`, `PPN`, `NH`, `JHN`, `HC`) extended with the EHDS
  codes of the draft EEHRxF Annexes, Table 26 (`HI`, `HIN`, `REGPID`,
  `REGION`). A migration gives every stored domain `PI`, or `NI` when it is
  authoritative. Every `Patient` FerroPIX serves (PDQm ITI-78 and ITI-119,
  the PMIR ITI-93 feed and XCPD) carries `identifier.type` on each
  identifier: a coding of `http://terminology.hl7.org/CodeSystem/v2-0203`,
  or, for the four EHDS codes, which no published code system holds yet, the
  code as `type.text` (#785).
- The README shows an EHDS row of self-tested conformance badges, each a
  count that CI measures: the PDQm answers that validate against the
  MyHealth@EU NCP API 9.1.1-ci Patient-minimal profile, the EHDS identifier
  types served, and the Xt-EHR D8.2 (2026-05-19) patient match assertions
  (TA-api-producer-patient-01 to -03). A badge label never says certified,
  compliant or conformant (#786).
- FerroPIX takes `ferrohealth-server` 0.12.2 and `ferrohealth-secret` 0.2.2,
  with `ihe-iti` 0.21.1 and `nl-generic-functions` 0.21.1 on the same
  secret line. A request past the overload bound is refused before the
  request id, the request log and the body limit run, so the refusal reads
  no body and leaves no request line. The refusals are logged at most once a
  second with their count, and an admitted request costs no more than it did
  before (#788).

### Removed

- Breaking: the issuer keys `kind` (other than `"federation"`), `preset`,
  `profile_file` and `scopeless_subjects`, the `[auth.idp]` table, and the
  profile keys `first_party_clients`, `delegates`, `audience_delegates`,
  `issuer_client_is_person`, `patient_context`, `fhir_user_patient`,
  `representation`, `act_represents_patient`, `guest`, `client_claims` and
  the other vendor profile keys are removed. A configuration that sets one is
  refused at start as an unknown key; remove the key, and register each
  client at the authorization server (#779).

### Fixed

- The book's About screenshot of the operator console draws the server's
  `CapabilityStatement` with the server and FHIR versions it declares. The
  journeys' stand-in for the server now answers `GET /fhir/metadata` with
  the statement the server serves, and a journey fails when About draws a
  refusal there (#679).
- A write's BALP record (ITI-104, ITI-93, ITI-94's writes, ITI-8, a
  pseudonym minted on an ITI-83 ask, the operator writes) is inserted into
  the new `pix.audit_outbox` table in the write's own transaction, so the
  change and its record commit together or not at all: a crash before the
  commit leaves neither, and a committed change is never answered `500`
  because its record was late. The record is compressed and sealed under
  the store's key, sent to the repository as a batch Bundle, deleted once
  delivered, and moved to `pix.audit_quarantine` when refused; the readiness
  indicator `audit_outbox` is down while the quarantine holds one. A write
  refused before it changed anything keeps the record of its refusal there,
  and writes no longer take a place in the audit spool (#742).
- A read whose audit record the spool does not store within
  `[audit] spool_write_timeout` is now recorded as refused (outcome `8`)
  and answers `503`; before, its record of success landed later while the
  client saw the refusal (#742).
- The changes of one ITI-93 message commit together with its record. A
  refused change is rolled back on its own; a store failure or contention
  rolls back the whole message and answers `5xx`, and contention tries the
  whole message again. A message of more than 100 changes is refused `413`
  `too-costly` before any change runs (#742).

### Security

Shipped with functional changes because: the `cookie` fix is a lockfile move on `main`, where the releases are cut and the unreleased changes above already sit, so a security-only patch has no tree of its own to come from.

- The operator console takes `cookie` 0.18.3 in place of 0.18.2
  (RUSTSEC-2026-0594, GHSA-8wcq-xq25-7fhm,
  `security/vex/console-cookie.openvex.json`): in 0.14.0 up to 0.18.2 a private
  cookie added in more than one process after a `fork()` could reuse an
  AES-GCM nonce. The console does not fork, so no shipped build met the
  conditions; the upgrade closes the advisory (#777).

## [0.0.39] - 2026-11-21

### Changed

- The console moves to FerroUI 0.6.11, and `ihe-iti` and `nl-generic-functions` 0.17.1 require `fhir-types` and `fhir-search` 0.1.131; the tests read `jsonschema` 0.62.0. No caller changes anything (#704).
- FerroPIX runs on PostgreSQL 19 and every store job (`serve`, `db
  migrate`) refuses an older server, naming the `server_version_num` it
  found and the 190000 it needs. The quickstart, the testkit and the
  chart's cluster check run `postgres:19.0`. PostgreSQL 18 is no longer
  supported and there is no upgrade path: a quickstart volume holding an 18
  cluster is removed and created again (#707).
- FerroPIX moves to `ferrohealth-smart` 0.33, `ferrohealth-session` 0.28 and `ferrohealth-server` 0.12, with `ferrobridge-term` 0.17 and `ferrobridge-hl7v2` 0.25. `ihe-iti` carries smart types in its public API, so it moves to 0.18.0 requiring `ferrohealth-smart` 0.33, and `nl-generic-functions` to 0.18.0 on it; a dependant moves smart to 0.33 with them. The server takes `[server] request_decompression`, off by default, which decodes a request body sent in gzip or Brotli under `body_limit` (#709).

## [0.0.38] - 2026-11-21

### Changed

- Breaking for operators and crate users: FerroPIX moves to `ferrohealth-smart` 0.32 and `ferrohealth-session` 0.27. Issuers are named tables, `[auth.issuer.<name>]` in place of `[[auth.issuer]]`; an issuer names its preset as `preset` (the `nl` preset is gone) and sets its profile keys (`first_party_clients`, `delegates`, `token_types`, `required_claims`, `client_claims` and the rest) under `[auth.issuer.<name>.profile]`; its `scopeless_subjects`, `federation` and `attributes` sit under it in place of the section-level `scopeless_subjects`, `[[auth.federation]]` and `[[auth.attributes]]`; and `[[trust.issuer]] issuer` and `[auth] described_issuer` name an issuer by its table's name. An issuer that sets no `audience` takes the FHIR base, `{public_base_url}/fhir`. Every `401` and `403` challenge carries the refusal's reason code as `error_description` (RFC 6750 §3), `scope-not-granted` for a token without the route's scope. The quickstart, compose file, Helm chart (`config.auth.issuer` is a map by name) and book show the new shape. `ihe-iti` 0.17.0 requires `ferrohealth-smart` 0.32, and `nl-generic-functions` 0.17.0 requires `ferrohealth-smart` 0.32 and `ihe-iti` 0.17: their public API carries smart's outbound client and endpoint table, so a consumer moves to the same lines. The server takes `ferrobridge-term` and `ferrobridge-hl7v2` on smart 0.32, so one smart links (#701).

## [0.0.37] - 2026-11-20

### Changed

- Breaking for crate users: `ihe-iti` 0.16.0 requires `ferrohealth-smart` 0.31, and `nl-generic-functions` 0.16.0 requires `ferrohealth-smart` 0.31 and `ihe-iti` 0.16. Their public API carries smart's outbound client and endpoint table, so a consumer moves to the same lines. The server and the console move to `ferrohealth-smart` 0.31, `ferrohealth-session` 0.26, `ferrobridge-term` 0.15 and `ferrobridge-hl7v2` 0.23, so one smart links; under the `ferrosmart` issuer preset a patient's own token now reads as the patient (FerroHEALTH/FerroSMART#681) (#695).

## [0.0.36] - 2026-11-17

### Changed

- A request past `server.max_concurrent_requests` now waits for a slot before it is refused: at most `server.admission_wait` (100 milliseconds by default) in a first-come queue of at most `server.max_waiting_requests` (256 by default; `0` keeps no queue). A full queue or an expired wait is still answered `503` with `Retry-After`, and the health routes are never refused or queued (FerroHEALTH/FerroSYS#403) (#689).
- Breaking for crate users: `ihe-iti` 0.15.0 requires `ferrohealth-smart` 0.30, and `nl-generic-functions` 0.15.0 requires `ferrohealth-smart` 0.30 and `ihe-iti` 0.15. Their public API carries smart's outbound client and endpoint table, so a consumer moves to the same lines. The server and the console move to `ferrohealth-smart` 0.30, `ferrohealth-server` 0.11, `ferrohealth-session` 0.25, `ferrobridge-term` 0.14 and `ferrobridge-hl7v2` 0.22, so one smart and one server link (#689).

## [0.0.35] - 2026-11-17

### Added

- FerroPIX runs behind FerroSMART, the family's SMART App Launch 2.x authorization server: an `[[auth.issuer]]` table with `profile = "ferrosmart"` reads FerroSMART's RFC 9068 tokens (`typ` `at+jwt` alone, `scope` required), a person through a SMART app listed in `delegates` as delegated, and a Backend Services client as the system. The book's new page "Behind FerroSMART" gives FerroSMART's resource table, FerroPIX's issuer table and its discovery document. Breaking for crate users: `ihe-iti` and `nl-generic-functions` 0.14.0 require `ferrohealth-smart` 0.29. The server and the console move to `ferrohealth-smart` 0.29.1, `ferrohealth-session` 0.24, `ferrobridge-term` 0.13 and `ferrobridge-hl7v2` 0.19, so one smart links (#681).

### Changed

- The FHIR Feed to the audit repository goes out through the server's own outbound client of `[audit.repository.endpoint]`, with its TLS, timeouts, credential and retries, behind `ihe-atna` 0.23's `atna::feed::FeedClient`. `ihe-atna` and `ehds-logging` move to 0.23, which depend on no `ferrohealth-smart`, so a smart release no longer waits on an audit release. Breaking for crate users: `ihe-iti` 0.14.0 requires `ihe-atna` 0.23, whose `user` model its public API carries (#680).

## [0.0.34] - 2026-11-16

### Changed

- Breaking for crate users: `ihe-iti` 0.13.0 and `nl-generic-functions` 0.13.0 require `ferrohealth-smart` 0.28 and `ihe-atna` 0.22, whose types their public API carries, so a consumer moves to the same lines. The server and the console move to `ferrohealth-smart` 0.28, `ferrohealth-session` 0.23, `ihe-atna` 0.22, `ferrobridge-term` 0.12 and `ferrobridge-hl7v2` 0.17, so one smart links, and the console to `ferrohealth-ui` 0.6.10 and the configuration loader to `ferrohealth-config` 0.4.5 (#646).
- Breaking: the `assertion_audience` key of an OAuth client table (`[[auth.issuer]]` introspection `client`, and every outbound `credentials.oauth` table) is removed, and a configuration that still sets it refuses to load as an unknown key. A `private_key_jwt` client assertion now takes its `aud` and `typ` from the grant's security profile: the token endpoint under `typ` `JWT` by default (SMART App Launch 2.2.0, Client Authentication: Asymmetric), or, with `security_profile = "fapi2"`, the issuer identifier under `client-authentication+jwt` (FAPI 2.0 Security Profile §5.3.3.1). Upgrade: delete `assertion_audience`; a grant that set it to `issuer` sets `security_profile = "fapi2"` instead (#646).

### Fixed

- The SMART discovery document and the capability statement name the issuer `ferrohealth-smart`'s shared rule describes, never the first `[[auth.issuer]]` table whose metadata names a token endpoint, and `[auth] described_issuer` names it. Without the key FerroPIX describes the one issuer of kind `persons`, `patients` or `federation` whose metadata it holds, and a FerroPIX that trusts only `machines` issuers describes its one `machines` issuer for SMART Backend Services alone: the token endpoint, the client credentials grant, `private_key_jwt` and the `system/` scopes, with no authorization endpoint. Breaking: a FerroPIX that trusts several such issuers and sets no `described_issuer` refuses the start, naming them and the key, and so does a `described_issuer` that names an unknown issuer, an issuer without metadata, or a `machines` issuer beside one that serves a user launch, and a described issuer whose metadata names no token endpoint (#646).

## [0.0.33] - 2026-11-16

### Changed

- Breaking: the server keeps an overload bound always: `server.max_concurrent_requests` is 256 by default, where unset left the server unbounded, so past 256 requests in flight a request is answered `503` with `Retry-After` and the health routes are never refused. A deployment that relied on no bound sets the ceiling it wants (FerroHEALTH/FerroEHR#5743) (#669).
- Breaking for crate users: `ihe-iti` 0.12.0 requires `ferrohealth-smart` 0.26 and `ihe-atna` 0.21, and `nl-generic-functions` 0.12.0 requires `ferrohealth-smart` 0.26 and `ihe-iti` 0.12. Their public API carries the types of those crates (the outbound client, the endpoint table and the audit user), so a consumer moves to the same lines. The server and the console move to `ferrohealth-smart` 0.26, `ferrohealth-server` 0.10, `ferrohealth-session` 0.21, `ihe-atna` 0.21, `ferrobridge-term` 0.11 and `ferrobridge-hl7v2` 0.16, so one smart, one server and one telemetry link (#669).

## [0.0.32] - 2026-11-15

### Changed

- Breaking for crate users: `ihe-iti` 0.11.0 requires `ihe-atna` 0.19,
  and `nl-generic-functions` 0.11.0 requires `ihe-iti` 0.11. Their public
  API carries `ihe-atna` types (the audit user an exchange is made for), so
  a consumer moves `ihe-atna`, and `ehds-logging` with it, to 0.19 in the
  same change and links one copy. The server pins `ihe-atna` 0.19.0, which
  changes nothing FerroPIX records (#663).

### Fixed

- The server and the operator console move to ferrohealth-telemetry 0.5, ferrohealth-server 0.9 and ferrohealth-usage-report 0.5, whose subscriber installs its own bridge from the `log` crate in place of `tracing-log`'s `LogTracer`. Under a console filter that lets a target through above its default level, such as `info,ferrohealth_smart=debug`, a dependency's `log::log_enabled!` check no longer drops the next event on its thread, which lost the request line of a request that ran such a check (FerroHEALTH/FerroSYS#388) (#662).

## [0.0.31] - 2026-11-15

### Added

- The ITI-93 sender authenticates to each Patient Identity Consumer named
  in `[[pmir.feed.consumers]]`, the family's endpoint table: a message to a
  subscription whose channel endpoint lies under the entry's `url` carries
  its IUA client credentials token (`credentials.oauth`), renewed once when
  the Consumer answers `401`, and presents its client certificate for ATNA
  mutual TLS (`tls.client_identity_file`), as PMIR 1.6.0 §2:3.93.5 asks.
  The token replaces any `Authorization` header the subscription names,
  and an endpoint under no entry gets no credential. A `401` or `403` after
  the renewal is retried within `[pmir.feed]` and then sets the
  subscription to `error` naming the refusal (#655).
- `ihe-iti` 0.10.1 makes `pmir::subscription::Subscribed::at` public: a
  PMIR subscriber that keeps no state between requests rebuilds the
  subscription handle from the `Location` it stored, to read its status or
  delete it. A `Location` off the Registry's `[base]/Subscription` is
  refused as before, so the subscriber's credential never goes elsewhere (#658).

### Changed

- FerroPIX moves to `ferrohealth-smart` 0.21, `ferrohealth-session` 0.16,
  `ihe-atna` 0.15, `ferrobridge-term` 0.8 and `ferrobridge-hl7v2` 0.12, the
  releases on the smart line that chooses the described SMART issuer by one
  shared rule and adds the optional `described_issuer` key to `AuthSection` (#647).
- Breaking for crate users: `ihe-iti` 0.7.0 requires `ferrohealth-smart`
  0.21 and `ihe-atna` 0.15, and `nl-generic-functions` 0.7.0 requires
  `ferrohealth-smart` 0.21 and `ihe-iti` 0.7. Their public API carries the
  types of those crates (the outbound client, the endpoint table and the
  audit user), so a consumer moves to the same lines (#647).
- FerroPIX moves to `ferrohealth-smart` 0.22, `ferrohealth-session` 0.17,
  `ihe-atna` 0.16, `ferrobridge-term` 0.9 and `ferrobridge-hl7v2` 0.13, the
  releases on the smart line where `DpopSection` no longer carries
  `external_url`. FerroPIX sets no `[auth.dpop]`, so no configuration key
  changes (#649).
- Breaking for crate users: `ihe-iti` 0.8.0 requires `ferrohealth-smart`
  0.22 and `ihe-atna` 0.16, and `nl-generic-functions` 0.8.0 requires
  `ferrohealth-smart` 0.22 and `ihe-iti` 0.8. Their public API carries the
  types of those crates (the outbound client, the endpoint table and the
  audit user), so a consumer moves to the same lines (#649).
- Breaking: a Basic user's scopes move out of `[[auth.basic.users]]`,
  which holds the credential alone (`user`, `password_hash`,
  `password_hash_file`), into FerroPIX's own `[basic_grants.<user-id>]`
  table with `scopes` and `roles`. A `scopes` or `roles` key in
  `[[auth.basic.users]]` now refuses the start as an unknown key, and so
  does a `[basic_grants]` table naming a user `[[auth.basic.users]]` does
  not list. A granted `system/` scope or role is refused as before, now
  naming `basic_grants.<user-id>`. Upgrade: move each user's `scopes` line
  into a `[basic_grants.<user>]` table named by its `user` (#651).
- FerroPIX moves to `ferrohealth-smart` 0.24, `ferrohealth-session` 0.19,
  `ihe-atna` 0.18, `ferrobridge-term` 0.10 and `ferrobridge-hl7v2` 0.14,
  the releases on the smart line where the caller classification asks each
  issuer's standing source. FerroPIX keeps its client lists in `[auth]`,
  the default source, so no further configuration key changes (#651).
- Breaking for crate users: `ihe-iti` 0.9.0 requires `ferrohealth-smart`
  0.24 and `ihe-atna` 0.18, and `nl-generic-functions` 0.9.0 requires
  `ferrohealth-smart` 0.24 and `ihe-iti` 0.9. Their public API carries the
  types of those crates (the outbound client, the endpoint table and the
  audit user), so a consumer moves to the same lines (#651).
- Breaking for crate users: `ihe-iti` 0.10.0 reads the state of every
  Patient an ITI-93 message carries. `pmir::feed::PatientIdentity` now has
  `active` and every `Patient.link`, read as `pmir::feed::Link` with its
  `LinkType` (FHIR R4 `link-type`) and the other reference, and
  `Feed::read` refuses a created, updated or merged Patient that omits
  `active` (`FeedError::NoActive`) or a link with an unknown type or no
  reference (`FeedError::Link`). A subscriber reads an unmerge, an update
  with `active` true and no `replaced-by` link, from the message alone.
  `nl-generic-functions` 0.10.0 requires `ihe-iti` 0.10 (#656).
- The ITI-93 feed FerroPIX sends states `active` and the current links of
  every `Patient`, and a steward's revert of a merge is one message with
  both patients as they now stand, each `active` true with no
  `replaced-by` link (PMIR 1.6.0 §2:3.93.4.1.3) (#656).

## [0.0.30] - 2026-11-12

### Changed

- FerroPIX moves to `ferrohealth-smart` 0.20, `ferrohealth-session` 0.15,
  `ihe-atna` 0.14, `ferrobridge-term` 0.7 and `ferrobridge-hl7v2` 0.10. A
  refusal of a role issuer (`ConfigError::RoleIssuer`) renders the issuer
  with its userinfo masked (#643).
- Breaking for crate users: `ihe-iti` 0.6.0 requires `ferrohealth-smart`
  0.20 and `ihe-atna` 0.14, and `nl-generic-functions` 0.6.0 requires
  `ferrohealth-smart` 0.20 and `ihe-iti` 0.6. Their public API carries the
  types of those crates (the outbound client, the endpoint table and the
  audit user), so a consumer moves to the same lines (#643).

## [0.0.29] - 2026-11-12

### Changed

- FerroPIX moves to `ferrohealth-smart` 0.19, `ferrohealth-session` 0.14,
  `ihe-atna` 0.13, `ferrobridge-term` 0.6 and `ferrobridge-hl7v2` 0.9. The
  issuer `[[auth.attributes]]`, `[[auth.federation]]`, `[[auth.party]]` and
  `auth.scopeless_subjects` name is a `SecretUrl` now, so a password in its
  userinfo appears in no `config check` output, no written-back
  configuration and no `Debug` rendering (#636).
- Breaking for crate users: `ihe-iti` 0.5.0 requires `ferrohealth-smart`
  0.19 and `ihe-atna` 0.13, and `nl-generic-functions` 0.5.0 requires
  `ferrohealth-smart` 0.19 and `ihe-iti` 0.5. Their public API carries the
  types of those crates (the outbound client, the endpoint table and the
  audit user), so a consumer moves to the same lines (#636).

### Fixed

- The Helm chart moves to 0.3.21 for FerroPIX 0.0.28. The v0.0.28 release
  raised the chart's `appVersion` without raising the chart version, so its
  chart leg refused to publish over 0.3.20. A pull request that changes the
  packaged chart now has to raise its version (#632).
- A `private_key_jwt` client assertion the server signs, for an OAuth 2.0
  client of an outbound lane or of `[auth.issuer.introspection]`, is valid
  for 60 seconds, down from 300, so an authorization server that caps the
  assertion lifetime below SMART App Launch 2.2.0's five-minute ceiling
  accepts it. FerroPIX moves to `ferrohealth-smart` 0.19.1,
  `ferrohealth-secret` 0.2.1, `ferrohealth-config` 0.4.4,
  `ferrohealth-telemetry` 0.4.1, `ferrohealth-server` 0.8.4 and
  `ferrohealth-usage-report` 0.4.1; `ihe-iti` and `nl-generic-functions`
  move to 0.5.1 and take the same lines (#640).

## [0.0.28] - 2026-11-11

### Fixed

- `ferropix-console config check` and every other rendering of the console's configuration
  show an `[oidc]` issuer, `redirect_uri` or `post_logout_redirect_uri`
  written with userinfo as `https://***@…`, never its password. The console
  moves to `ferrohealth-session` 0.13, which holds the three URLs as
  `SecretUrl` (#627).

## [0.0.27] - 2026-11-11

### Added

- Each release attaches the quickstart as one self-contained `compose.yaml`,
  with its `.sha256sum`. The server's configuration and the database role
  are inlined as Compose configs, so the file needs Docker Compose 2.23.1 or
  newer and no checkout, and the README and book quick start download it
  from the latest release. `scripts/quickstart/compose-configs.sh` holds
  each inlined copy to its source in the repository, and CI runs the
  quickstart tour over that same file (#619).

### Changed

- FerroPIX moves to `ferrohealth-smart` 0.18, `ferrohealth-session` 0.12,
  `ihe-atna` 0.12 and `ferrobridge-term` 0.5. A configured issuer is a
  `SecretUrl` now, so a password in an issuer's userinfo appears in no
  `config check` output, no written-back configuration and no `Debug`
  rendering. The start still refuses such an issuer, naming it masked (#624).
- Breaking for crate users: `ihe-iti` 0.4.0 requires `ferrohealth-smart`
  0.18 and `ihe-atna` 0.12, and `nl-generic-functions` 0.4.0 requires
  `ferrohealth-smart` 0.18 and `ihe-iti` 0.4. Their public API carries the
  types of those crates (the outbound client, the endpoint table and the
  audit user), so a consumer moves to the same lines. Where an
  issuer is read, use `.expose()`, and build one with `SecretUrl::new` (#624).

### Removed

- The Helm chart's values schema, which refused `config.auth.audience` by
  name in the charts of v0.0.26. The value now reaches the server's
  configuration as an unknown key under `[auth]`, and the `config check`
  each image runs over the rendered configuration refuses it. Write each
  issuer's `audience` under `config.auth.issuer`, as v0.0.26 asked (#605).

### Fixed

- `[auth]` refuses the start on a table FerroPIX would read and never
  apply, naming the key: `[auth.dpop]` (FerroPIX checks no DPoP proof),
  `[[auth.party]]` and `[auth.idp]` (FerroPIX binds no login to a party),
  and a Basic user's `roles` (the permission table reads scopes). A
  configuration that sets one of them must drop it.
  `[[auth.federation]]` and `[[auth.attributes]]` are applied, and the book
  documents both. The IHE IUA attributes that an `[[auth.attributes]]` table
  reads from a token (the user's name, role, purpose of use, provider id and
  organisation) now appear on the BALP record's user agent, as BALP 1.1.4
  §3:5.7.5.4 maps them (#595).
- With `[pmir]` on, `GET {base}/fhir/metadata` declares the ITI-93 message
  as `sender` and as `receiver`, as the PMIR 1.6.0 Patient Identity Registry
  statement does: the Registry sends the feed to each subscriber. With
  `[pixm]` and `[pdqm]` on as well, the statement instantiates
  `https://profiles.ihe.net/ITI/PMIR/CapabilityStatement/IHE.PMIR.PatientIdentityRegistry`.
  `implementation.description` now names the IHE actors the instance
  serves (#597).
- docs.rs documents every module of `ihe-iti` and `nl-generic-functions`.
  Both crates turn no feature on by default, and docs.rs built them with
  their default features, so the published API reference listed no item.
  Each manifest now carries `[package.metadata.docs.rs] all-features = true`,
  published with `ihe-iti` 0.4.0 and `nl-generic-functions` 0.4.0, and CI builds each
  crate's docs the way docs.rs does (#598).
- An `[[auth.issuer]]` that sets `role_claims` refuses the start, naming
  `auth.issuer[N].role_claims`: FerroPIX's permission table reads scopes,
  so a role read from the token would never apply. Drop the key from the
  issuer's table (#616).
- The `CapabilityStatement` declares the Subscription Profile for PMIR,
  `https://profiles.ihe.net/ITI/PMIR/StructureDefinition/IHE.PMIR.Subscription.Request`,
  as the `supportedProfile` of `Subscription`. That is the profile PMIR
  1.6.0 §2:3.94.4.1.2.1 constrains an ITI-94 create with, and the profile
  the PMIR Patient Identity Registry statement declares. The statement
  declared the base `IHE.PMIR.Subscription` before (#617).

## [0.0.26] - 2026-11-10

### Changed

- Breaking for a crate user: `ihe-iti` 0.3.0 and `nl-generic-functions` 0.3.0 require `ferrohealth-smart` 0.17, whose `OutboundClient` and endpoint tables their clients are built from, and `ihe-iti` requires `ihe-atna` 0.11. In smart 0.17 every token and introspection endpoint a configuration table names is a `SecretUrl`, so a password in its userinfo reaches no rendering of the running configuration. Upgrade: take `ferrohealth-smart` 0.17 and `ihe-atna` 0.11, and build `OauthSection::token_endpoint` with `SecretUrl::new` and read it with `.expose()`. The server and the console move to `ferrohealth-smart` 0.17.0, `ferrohealth-session` 0.11.0, `ferrohealth-config` 0.4.3, `ferrohealth-server` 0.8.2, `ihe-atna` 0.11.0, `ferrobridge-term` 0.4.0 and `ferrobridge-hl7v2` 0.6.0, with no configuration key changed (#591).

### Fixed

- The Helm chart 0.3.18, published ahead of this release, and this release's chart 0.3.19 fix the defaults. Chart 0.3.17 could not start FerroPIX 0.0.25 at its defaults: its values set `config.auth.audience`, which the server stopped reading when the audience moved into each `[[auth.issuer]]` entry, so every install, standalone or as a dependency, stopped at start with "unknown field `audience`". The values carry no audience now, the values schema refuses `config.auth.audience` by name and points at `config.auth.issuer[].audience` (in the charts of this release, 0.3.18 and 0.3.19, only; the chart of the next release refuses it as any other value the server does not read), and the chart refuses to render without a `config.auth.issuer` entry, each with its `issuer`, `kind` and `audience`. Upgrade: move the audience into each issuer entry and give each its `kind`. CI and the release's chart leg now render the chart over every value set under `deploy/helm/ci`, the defaults among them, and run the server's and the console's `config check` over the configuration it renders, so a chart whose values its images refuse is never published (#585).

## [0.0.25] - 2026-11-10

### Changed

- Breaking for a crate user: every client of `ihe-iti` 0.2.0 (`PixmClient`, `PdqmClient`, `McsdClient`, `PmirSubscriber`, `XcpdClient`) and the `NviClient` and `MitzClient` of `nl-generic-functions` 0.2.0 is built from `ferrohealth-smart` 0.16's `OutboundClient`, as `ihe-atna`'s `FeedRepository::new` is, so a product configures each service with its shared endpoint table: the base URL, the TLS, the timeouts, no redirect, the `retry` table and the credential, HTTP Basic or a client credentials token with its `DPoP` proof and its one renewal on a `401` (IUA ITI-72 §3.72.4.3). Upgrade: build `OutboundClient::build(&endpoint, key, tls)` and pass it, `PixmClient::new(client)` for `PixmClient::new(base, http)`, and the same for the others; `MitzClient::new` and `unencrypted_for_development` return `InvalidInput`. The call's `timeout` bounds every try the `retry` table allows. A credential that cannot be had is each client's `Unauthenticated` error over the outbound client's `SendError`, which `XcpdError` and `MitzError` gain, and `XcpdClient::discover` refuses a gateway off the origin of the table's `url` with `XcpdError::ForeignGateway` before anything is sent (#580).

### Removed

- Breaking for a crate user: `ihe-iti` 0.2.0 drops the `authorizer` and `smart` features with the `ihe_iti::authorizer` module (`Authorizer`, `Authorizable` and `with_authorizer`, `AuthorizerError`, `Retry`, `send`, and `smart::TokenAuthorizer`), and `nl-generic-functions` 0.2.0 drops `NviClient::with_authorizer` and `mitz::error::ClientError`. The credential an authorizer made comes from the endpoint table of the client's `OutboundClient`; the send every client goes through is the new `outbound` feature's `ihe_iti::outbound::send` (#580).
- The server and the console no longer refuse by name the configuration keys
  v0.0.24 renamed or moved, under the one-release rule for removal aids: the
  millisecond, second, day and byte keys of FerroPIX's own sections
  (`timeout_ms`, `retention_days`, `spool_max_bytes` and the rest), the
  earlier `[terminology]` keys (`base_url`, `timeout_ms`, `retry`,
  `credentials`, `tls`) and `audit.url`, `audit.timeout_ms` and
  `audit.retry_max_ms` that moved under `endpoint`, the renamed keys of the
  shared `[server]`, `[auth]`, `[telemetry]`, `[session]` and `[oidc]`
  sections, and the console's `pix.timeout_ms`. Each now fails at start as
  an unknown key, named in the refusal; write the key that replaced it, as
  the v0.0.24 entries say (#582).

## [0.0.24] - 2026-11-10

### Changed

- The ITI-21 RSP^K22 is checked against RSP_K21 as IHE ITI TF-2 constrains it before it leaves: QRI optional (Table 3.21-6) and QPD-3 repeating, one parameter a repetition (§3.21.4.1.2.3), through `ferrobridge-hl7v2` 0.4.0's `IHE_ITI_21`. An answer that does not conform, such as a PID with no name, is answered `AE`, as the RSP^K23 is (#538).
- The compose quickstart and the Helm chart's CI values run the development OpenID Provider `mock-oauth2-server` 6.1.5, and the release and image scans run Trivy 0.76.2 (#557).
- `ihe-iti` 0.0.84 requires `ferrohealth-smart` 0.15 (caret `0.15.0`) and `ihe-atna` 0.9 (caret `0.9.0`), and `nl-generic-functions` 0.0.51 requires `ferrohealth-smart` 0.15 and `ihe-iti` 0.0.84. Both name `ferrohealth-smart` and `ihe-atna` types in their public API, so a product on those lines needs this release; no signature of either crate moves. Upgrade: move `ferrohealth-smart` to 0.15.0 and `ihe-atna` to 0.9.0 beside them (#561).
- Breaking for an operator: the server and the console move to `ferrohealth-smart` 0.15.1, `ferrohealth-session` 0.9.0, `ihe-atna` 0.9.1, `ferrohealth-config` 0.4.0, `ferrohealth-server` 0.8.0, `ferrohealth-telemetry` 0.4.0 and `ferrohealth-usage-report` 0.4.0, so the lock holds one copy of each family crate. Every span of time and size in the sections those crates own is now a string with its unit, under a key that names none, and a bare number is refused. Upgrade: in `[server]` write `body_limit = "1MiB"`, `request_timeout`, `header_read_timeout`, `idle_timeout`, `drain_delay`, `shutdown_timeout`, `retry_after` and `compression_min_size` (each was `…_ms`, `…_s` or `…_bytes`) and `[server.tls] reload_interval`; in each `[[auth.issuer]]` write `clock_skew`, `jwks_max_age`, `jwks_refresh_interval` and `timeout`, with `introspection.cache_max_age`, `[auth.basic] cache_ttl` and the OAuth tables' `refresh_margin` and `timeout`; move `auth.ca_file` to `[auth.tls] trust_roots_file`, and the OTLP collector's `trust_roots_file` and `client_identity_file` under `[telemetry.otlp.tls]`. In the console write `[session] sign_in_timeout`, `idle_timeout` and `absolute_timeout` (`"30min"`, not `idle_timeout_s = 1800`) and `[oidc] timeout`, and move `oidc.ca_file` to `[oidc.tls] trust_roots_file`. Each old key fails the start as an unknown key, and the loader names the new one where it can. The `[auth]` keys of the shapes before `ferrohealth-smart` 0.9 now fail as unknown keys too, without naming their replacement (#561).
- Breaking for an operator: FerroPIX's own sections write every span of time and size the same way, under a key that names no unit. Upgrade: `[audit] spool_max_size = "64MiB"` and `spool_write_timeout`, with the delivery's `timeout` and `retry.max_backoff` under `[audit.endpoint]` (below); `[outbox] retention = "30d"`; `[pmir.feed] initial_backoff` and `max_backoff`; `[hl7v2] frame_limit`, `idle_timeout` and `frame_timeout`, each consumer's `connect_timeout` and `reply_timeout`, and `[hl7v2.notification] initial_backoff` and `max_backoff`; `[xcpd] delivery_initial_backoff`, `delivery_max_backoff` and `delivery_timeout`; the terminology server's `timeout` with its `retry.initial_backoff` and `retry.max_backoff` under `[terminology.endpoint]` (below); and the console's `[pix] timeout`. In this release each old key refuses the start and names the key that replaces it, all of them in one refusal; from the next release each fails as an unknown key (#561).
- Breaking for a crate user: `ihe-iti` 0.1.0 requires `ferrohealth-smart` 0.16 (caret `0.16.0`) and `ihe-atna` 0.10 (caret `0.10.0`), and `nl-generic-functions` 0.1.0 requires `ferrohealth-smart` 0.16 and `ihe-iti` 0.1.0. Both name `ferrohealth-smart` and `ihe-atna` types in their public API, so the move of those public dependencies takes each crate's minor step, and a product on those lines needs this release; no signature of either crate moves. Upgrade: move `ferrohealth-smart` to 0.16.0 and `ihe-atna` to 0.10.0 beside them (#571).
- Breaking for an operator: the server reaches the audit repository and the terminology server through `ferrohealth-smart`'s outbound client, each configured by its endpoint table, so the lock holds one copy of each family crate (`ferrohealth-smart` 0.16.2, `ferrohealth-session` 0.10.0, `ihe-atna` 0.10.0, `ferrohealth-config` 0.4.1, `ferrohealth-server` 0.8.1, `ferrobridge-term` 0.3.0, `ferrobridge-hl7v2` 0.5.0). Upgrade: write the audit repository as `[audit.endpoint]` with `url`, `timeout` and `[audit.endpoint.retry] max_backoff` (was `audit.url`, `audit.timeout_ms` and `audit.retry_max_ms`); its `max_backoff` is also the wait between two delivery rounds, and the table takes `connect_timeout`, `retry.max_attempts`, `tls` and `credentials` (HTTP Basic or the client credentials grant) as well. Write the terminology server as `[terminology.endpoint]` with `url`, `timeout`, `retry`, `credentials` and `tls` (was `terminology.base_url`, `timeout_ms`, `[terminology.retry]`, `[terminology.credentials]` and `[terminology.tls]`); compose and the Helm chart (0.3.16) name it `FERROPIX__TERMINOLOGY__ENDPOINT__URL` and `config.terminology.endpoint.url`. In this release each old key refuses the start and names its place under the endpoint table; from the next release each fails as an unknown key (#571).
- A configuration the server or the console does not start on is refused with a line that opens `cannot start` (exit 78), and `healthcheck` with one that opens `not up` (exit 1), through `ferrohealth-server`'s run path; the server's line opened `the configuration is refused` before (#571).
- `ihe-iti` 0.1.0 and `nl-generic-functions` 0.1.0 require the FerroBRIDGE crates by caret ranges, `fhir-search` `0.1.130` and `fhir-types` `0.1.130`, where `ihe-iti` 0.0.84 required `fhir-search` exactly, so a product whose other family crates take another compatible patch of them builds with one copy (#543) (#571).
- The keys of the family sections that v0.0.24 renamed are refused by name in this release, each with the key that replaces it, all of them in one refusal, read from the file, the environment and `--set` before the rest of the configuration. On the server: `[server]` `request_timeout_ms`, `header_read_timeout_ms`, `idle_timeout_ms`, `body_limit_bytes`, `drain_delay_ms`, `shutdown_timeout_ms`, `retry_after_s`, `compression_min_bytes` and `tls.reload_interval_s`; `auth.ca_file`, `auth.basic.cache_ttl_seconds`, `auth.dpop.max_age_seconds` and `clock_skew_seconds`; each `[[auth.issuer]]` entry's `clock_skew_seconds`, `jwks_max_age_seconds`, `jwks_refresh_interval_seconds`, `timeout_ms` and `introspection.cache_max_age_seconds`; the OAuth tables' `refresh_margin_ms`, `timeout_ms`, `ca_file`, `client_certificate_file`, `client_key_file` and `previous_key_overlap_ms`; and the OTLP collector's `trust_roots_file` and `client_identity_file`. On the console: `[session]` `sign_in_timeout_s`, `idle_timeout_s` and `absolute_timeout_s`, `[oidc]` `timeout_s` and `ca_file`, `[oidc.tls]` `client_certificate`, `client_key` and `client_key_file`, and the OTLP collector's files. From the next release each fails as an unknown key (#575).

### Removed

- The named refusal of `[xcpd] client_certificate_file`, `client_key_file` and `reply_trust_file`, which v0.0.22 retired in favour of `[xcpd.tls]`. Each key now fails the start as an unknown key of `[xcpd]` (#561).

### Fixed

- The server exports its spans and metrics over the TLS `[telemetry.otlp.tls]` names: it installs its telemetry through `ferrohealth-server`'s installer, which reads the collector's trust roots and client identity, where before it built the exporter without them (#571).

## [0.0.23] - 2026-11-09

The re-cut of v0.0.22, whose release run published nothing. Read the
v0.0.22 section below for what this release changes: the HL7 v2 face needs
the new `[terminology]` section before you upgrade. Nothing else in the
server, the console or the crates differs from v0.0.22.

### Fixed

- v0.0.22 was tagged, and its release run published nothing: the performance gate handed the v0.0.21 server it measures against a `[terminology]` setting that release does not know, so the run could not judge it. The gate now hands each server only the settings its own source defines. v0.0.23 is the first published release with the changes of v0.0.22, and changes nothing else in the server, the console or the crates (#568).

## [0.0.22] - 2026-11-09

A release that breaks the HL7 v2 face's configuration. The face maps PID
through `ferrobridge-hl7v2` 0.2.0 and translates every v2 table value on a
FHIR R4 terminology server, so a server with `[hl7v2]` on needs the new
`[terminology]` section, pointing at a server loaded with HL7 Terminology,
`hl7.fhir.uv.v2mappings` 1.0.0 and FerroBRIDGE's value package, before you
upgrade. The XCPD gateway reads its outbound TLS from `[xcpd.tls]`, and the
three keys it replaces are refused by name in this release only. `ihe-iti`
0.0.83 and `nl-generic-functions` 0.0.50 are on `ferrohealth-smart` 0.13
and `ihe-atna` 0.8, and the workspace holds one copy of each.

### Added

- `ihe-iti`: `PixmClient::capabilities` reads the PIX Manager's
  `CapabilityStatement` with `GET [base]/metadata` (FHIR R4 http.html
  §capabilities) through the client's own transport and authorizer, and
  answers every other outcome as a typed `CapabilitiesError`: refused with
  the status, not a FHIR server, timeout, transport or unauthenticated.
  `nl-generic-functions` follows `ihe-iti` 0.0.79 (#522).

### Changed

- `ihe-iti` 0.0.78 and `nl-generic-functions` 0.0.45 require
  `ferrohealth-smart` 0.10 (caret `0.10.0`), and `nl-generic-functions`
  0.0.45 requires `ihe-iti` 0.0.78. Both name `ferrohealth-smart` types in
  their public API (`ihe-iti`'s `authorizer::smart::TokenAuthorizer` over
  `client::cache::TokenSource`, the Nuts grant's issuer rule), so a product
  on `ferrohealth-smart` 0.10 needs this release. No signature of either
  crate moves: the one 0.10.0 break is the `cache` field of
  `config::onward::OnwardSection`, which neither builds. Upgrade: move
  `ferrohealth-smart` to 0.10.0 beside `ihe-iti` 0.0.78 and
  `nl-generic-functions` 0.0.45 (#518).
- The server and the operator console run on `ferrohealth-smart` 0.10.1,
  `ferrohealth-session` 0.4.0 and `ihe-atna` 0.5.2, the releases the
  published `ihe-iti` and `nl-generic-functions` already build on, so the
  lock holds one `ferrohealth-smart` (#521).
- `ihe-iti` reads and writes every FHIR search value through the family's
  FHIR R4 search grammar, `fhir-search` (exact `=0.1.129`, with no default
  feature), the one copy FerroBRIDGE's facade and `ihe-atna` read theirs
  with: the PIXm Manager, the PDQm Supplier and the PMIR Registry read their
  tokens, splits and escapes through it, and the PDQm `birthdate` its prefix
  and date. As FHIR R4 search.html §3.1.1.4.19 requires, a `\` before any
  character other than `\`, `,`, `$` and `|` is refused
  (`SearchError::Escape` and `pixm::server::query::QueryError::Escape`, both
  new), and a token with a second unescaped `|` is refused where it was read
  into the code. A `birthdate` must be a calendar day, so `1923-02-30` is
  refused. `pdqm::query::DatePrefix` gives way to
  `fhir_search::prefix::Prefix`; to upgrade, pass `Prefix` to
  `PatientQuery::birthdate` and read it from `DateValue::prefix`.
  `nl-generic-functions` escapes its NVI search values with the same
  grammar (#523).
- The HL7 v2 face writes every answer through `ferrobridge-hl7v2` 0.1.203:
  the acknowledgment by its `ack::render`, and the RSP^K23, the RSP^K22 and
  ITI-10's ADT^A31 by its `write::Writer`. The RSP^K23 and the ADT^A31 are
  checked against their structure before they leave: a RSP^K23 that does
  not conform is answered `AE`, and an ADT^A31 that does not conform fails
  the change that would queue it (#524).
- The HL7 v2 face maps PID to a `Patient`, and a `Patient` back into the PID of an ITI-21 answer, through the HL7 v2-to-FHIR structure maps of `ferrobridge-hl7v2` 0.2.0, in place of FerroPIX's own copy of them, and translates every table value (PID-8, the name type, the address type, the telecommunication use and equipment type) by `ConceptMap/$translate` on a FHIR R4 terminology server. Breaking for an operator of the HL7 v2 face: name the server in the new `[terminology]` section (`base_url`, `timeout_ms`, `[terminology.retry]`, `[terminology.credentials]` with HTTP Basic or the client credentials grant, and `[terminology.tls]`), loaded with HL7 Terminology, the guide's package `hl7.fhir.uv.v2mappings` 1.0.0 and FerroBRIDGE's value package; with `[hl7v2]` on and no `terminology.base_url` the server refuses to start. A feed or a query the terminology server does not translate is answered `AR`, so the sender sends it again. A cell phone (XTN-3 `CP`) is fed as a `phone` in `mobile` use, a number with no equipment type keeps a `system` carrying the data-absent-reason `unknown` where the face fed `phone` before, and an ITI-21 PID leaves XTN-2 empty on an email the `Patient` gives no `use`, where it wrote `NET` (#525).
- The XCPD Responding Gateway reads its delivery's outbound TLS from
  `[xcpd.tls]`, the family's `TlsClientSection` of `ferrohealth-server`
  0.6.3: `client_identity_file` (or `client_identity`) holds the client
  certificate chain and its private key in one PEM, `trust_roots_file` the
  roots trusted beside the platform's, and `min_version` the oldest TLS
  version, `1.3` unless lowered to `1.2`. Upgrade: join the files of
  `[xcpd] client_certificate_file` and `client_key_file` into one PEM and
  name it in `[xcpd.tls] client_identity_file`, and move
  `[xcpd] reply_trust_file` to `[xcpd.tls] trust_roots_file`; the old keys
  refuse to load and name their replacement. A reply endpoint that speaks
  only TLS 1.2 now needs `[xcpd.tls] min_version = "1.2"` (#526).
- `ihe-iti` requires `ihe-atna` 0.6 and the server pins `ihe-atna` 0.6.0.
  None of the APIs they use change: the syslog `Repository` now takes its
  TLS configuration from the caller and ITI-81 reads through `fhir-search`,
  and neither crate builds a syslog repository or reads ITI-81 (#528).
- `ihe-iti` 0.0.81 and `nl-generic-functions` 0.0.48 require
  `ferrohealth-smart` 0.12 (caret `0.12.0`), and `nl-generic-functions`
  0.0.48 requires `ihe-iti` 0.0.81. Both name `ferrohealth-smart` types in
  their public API, so a product on `ferrohealth-smart` 0.12 needs this
  release. No signature of either crate moves. Upgrade: move
  `ferrohealth-smart` to 0.12.0 beside `ihe-iti` 0.0.81 and
  `nl-generic-functions` 0.0.48 (#530).
- `ihe_iti::authorizer::smart::TokenAuthorizer` proves each request when
  its `TokenSource` binds tokens to a `DPoP` key
  (`ClientCredentials::with_dpop`): the token goes as `Authorization: DPoP`
  with a `DPoP` proof of the request's method and URL and the token's
  `ath` (RFC 9449 §4.2, §7.1). A `401` whose `DPoP` challenge demands a
  nonce keeps the token and sends the request once more with a proof
  carrying the nonce (§9); any other `401` still drops the token and
  resends once with a new one. A bearer source is sent as before (#530).
- `ihe-iti` requires `ihe-atna` 0.7.1, the release on `fhir-search`
  0.1.129, and the server and the operator console pin `ihe-atna` 0.7.1, `ferrohealth-smart` 0.12.0 and
  `ferrohealth-session` 0.6.0, so the workspace builds on a single
  `ferrohealth-smart`, the 0.12 line `ihe-iti` and `nl-generic-functions`
  take. None of the APIs they use change (#536).
- `ihe-iti` 0.0.83 requires `ferrohealth-smart` 0.13 and `ihe-atna` 0.8,
  and `nl-generic-functions` 0.0.50 requires `ferrohealth-smart` 0.13. The
  server and the operator console pin `ferrohealth-smart` 0.13.0,
  `ferrohealth-session` 0.7.0 and `ihe-atna` 0.8.0, so the lock holds one
  `ferrohealth-smart`. The 0.13 line refuses a malformed JSON document
  without quoting it (GHSA-mhv7-3975-6xq3) and bounds the token endpoint's
  answer; none of the APIs these crates use change (#540).
- `SECURITY.md` names `security@cadasto.com` as the email route for a
  vulnerability report, in place of `info@cadasto.com`, which stays the
  address for licensing and other business questions (#547).
- The named refusal of `[xcpd] client_certificate_file`, `client_key_file` and `reply_trust_file`, which names the `[xcpd.tls]` key that replaces each, holds for this release only: from v0.0.23 each key fails the start as an unknown key of `[xcpd]` (#558).

### Removed

- `ihe_iti::rest::escape`, replaced by `fhir_search::escape::escape`, which
  the `rest` feature now brings in (#523).

## [0.0.21] - 2026-11-08

A security release that breaks a configuration with a Basic machine user.
FerroPIX moves to `ferrohealth-smart` 0.9.2, which makes a Basic credential
a person's: a Basic user holding a `system/` scope is refused when the
configuration loads, so give each Basic user only `user/` scopes and move
each machine on Basic to a client credentials client before you upgrade.
`ihe-iti` 0.0.77 and `nl-generic-functions` 0.0.44 move to `ihe-atna` 0.5.1,
and the console moves to FerroUI 0.6.9.

### Changed

- `ihe-iti` 0.0.77 requires `ihe-atna` 0.5 (caret `0.5.1`), and
  `nl-generic-functions` 0.0.44 requires `ihe-iti` 0.0.77. `ihe-iti`'s
  public API names `ihe-atna` types (the PIXm consumer's `OnBehalfOf`, the
  `xcpd` audit message), so a product on `ihe-atna` 0.5 needs this release.
  `ihe-atna`'s API did not change between 0.4.0 and 0.5.1, so no `ihe-iti`
  signature moves. The server pins `ihe-atna` 0.5.1. Upgrade: move
  `ihe-atna` to 0.5.1 beside `ihe-iti` 0.0.77 (#512).

### Fixed

- The console moves to `ferrohealth-ui` 0.6.9, whose session watch no longer throws on a form with a control named `target` or `method` (#508).

### Security

Shipped with functional changes because: the fix is the dependency move itself, which carries the family's other patch releases with it.

- A Basic user holding a `system/` scope is refused when the configuration loads, naming the user and the scope: `ferrohealth-smart` 0.9.1 makes a Basic credential a person's, and FerroPIX on 0.9.0 gave such a user system-wide reach (GHSA-jhg2-jwjp-hq74, CWE-269, CWE-863). Upgrade step: give each Basic user only `user/` scopes, and move each machine on Basic to a client credentials client of a `machines` issuer (#508).

## [0.0.20] - 2026-11-06

A fix release with one change to who may feed a domain. A Patient Identity
Source is admitted only with a machine's client credentials token: a
person's token through the Source's client is refused, so move any Source
that fed that way to the client credentials grant before you upgrade. The
console moves to FerroUI 0.6.8, so a tab you sign out in shows the
signed-out page, and the compose quickstart's console signs a steward in.

### Changed

- A Patient Identity Source is admitted only with a machine's token, one the issuer's profile classifies as app-only from the client credentials grant. A person's token through the Source's client, a first-party client listed in `[[trust.issuer]] clients`, is answered `403` with a `forbidden` issue whose diagnostics say a Source sends a client credentials token, on ITI-104 and on the ITI-93 feed. A Source that fed with a person's token requests a client credentials token for its `source_client_id` (#496).

### Fixed

- The console moves to `ferrohealth-ui` 0.6.8, whose session watch no longer sends a tab that is signing out to the sign-in page that says the session expired: signing out right after bringing a tab forward lands on the signed-out page (FerroHEALTH/FerroUI#654). FerroUI 0.6.7 draws several live regions as `<output>` and named `<section>` elements with the same roles and looks (#493).
- The compose quickstart signs a steward in to the console. The development issuer signs a console login and its renewal with the console's client id as `aud` and `client_id` and the steward scope `__ferropix.steward`, `quickstart.toml` admits that audience beside `http://localhost:8080/fhir`, and it mounts the operator API. Before, the server refused every console login's token and the operator API was not mounted (#499).

## [0.0.19] - 2026-11-06

A family upkeep release that breaks the configuration. FerroPIX moves to
`ferrohealth-smart` 0.9.0, `ferrohealth-session` 0.3.0 and `ihe-atna`
0.4.0, and the published crates `ihe-iti` 0.0.76 and
`nl-generic-functions` 0.0.43 move with it. `[auth]` takes the 0.9.0
shape: every issuer is an `[[auth.issuer]]` table with its `kind` and its
profile, and a configuration in the old shape refuses the start, naming
what replaces it. A Basic user is a person and never a Source: a machine
signs in with a client credentials token. Rewrite `[auth]` by the upgrade
steps below before you upgrade.

### Changed

- Breaking for an operator: `[auth]` takes the `ferrohealth-smart` 0.9.0
  shape. Every issuer is an `[[auth.issuer]]` table with a required `kind`
  (`"persons"`, `"machines"`, `"patients"` or `"federation"`) and a profile
  (`profile = "rfc9068"` by default, or `"entra"`, `"keycloak"`, `"okta"`,
  `"nl"`), and holds every setting of its tokens itself. A configuration in
  the old shape refuses the start, naming what replaces it. Upgrade steps:
  write a flat `auth.issuer = "…"` as an `[[auth.issuer]]` table; move
  `audience`, `algorithms`, `clock_skew_seconds`, `jwks_max_age_seconds`,
  `jwks_refresh_interval_seconds`, `jwks_file`, `timeout_ms`, `mode`,
  `role_claims` and `[auth.introspection]` from `[auth]` onto each issuer
  table (`[auth.issuer.introspection]`); add `kind` to each issuer, with
  `kind = "machines"` for an issuer that signs only the client credentials
  tokens of Sources, consumers and subscribers, or `kind = "persons"` with
  the console's client in `first_party_clients` for one that also signs
  the stewards' logins; replace `token_profile = "jwt"` with
  `token_types = ["JWT"]` and the `required_claims` the issuer's tokens
  carry, and drop `token_profile = "rfc9068"`; and write each
  `scopeless_subjects` entry as `{ issuer = "…", sub = "…" }` (#487).
- Breaking for a development configuration: a Basic user is a person, a
  steward or an administrator, and never a Source or another machine. An
  `[[auth.basic.users]]` entry granting a `system/` scope refuses the start,
  naming the user, and a Basic user-id no longer counts as a domain's
  `source_client_id`. Upgrade: move each machine on Basic to a client
  credentials token (RFC 6749 §4.4) of an `[[auth.issuer]]`, list its
  client under that issuer's `[[trust.issuer]] clients`, and keep on Basic
  only the people who sign in by hand. `GET /operator/sources` no longer
  lists Basic users, and the operator API's `Admission` has no `basic_user`
  kind (#487).
- Breaking for a crate user: `ihe-iti` 0.0.76 requires `ferrohealth-smart`
  0.9 (caret `0.9.0`) and `ihe-atna` 0.4 (caret `0.4.0`), and
  `nl-generic-functions` 0.0.43 requires `ferrohealth-smart` 0.9 and
  `ihe-iti` 0.0.76. The `smart` feature's
  `authorizer::smart::TokenAuthorizer` takes a `TokenSource` of the 0.9
  line, and the `xcpd` ITI-55 audit message writes the `ihe-atna` 0.4
  message shape. Upgrade: move `ferrohealth-smart` to 0.9.0 and `ihe-atna`
  to 0.4.0 in the same change as these crates, or the build holds two
  copies of each (#487).
- The server and the console move to `ferrohealth-smart` 0.9.0,
  `ferrohealth-session` 0.3.0 and `ihe-atna` 0.4.0, which writes every
  string of a BALP `AuditEvent` with its control and bidirectional
  formatting characters escaped as code points (#487).

## [0.0.18] - 2026-11-06

A patch release with two fixes. The outbox sender no longer spins while
nothing waits in the outbox, which kept an idle server and its PostgreSQL
busy at over a CPU core. `[auth] scopeless_subjects` and `role_claims` now
hold per issuer (GHSA-pfgx-xq28-2629); a deployment that trusts several
issuers rewrites those entries before it upgrades. The published crates
`ihe-iti` and `nl-generic-functions` keep their versions.

### Fixed

- The outbox sender sleeps again while nothing waits in the outbox. Its look
  at the next due row answered "due now" for an empty outbox, or one holding
  only delivered or abandoned rows, so an idle server ran its claim back to
  back: about 8,000 PostgreSQL transactions a second and over a CPU core
  between the server and its database. A claim that takes no row is now
  always followed by a wait of at least a second (#490).

### Security

Shipped with functional changes because: the one other change is the fix of the outbox sender's idle busy loop, which keeps over a CPU core busy on every running FerroPIX, and holding either fix back for a release of its own would leave a running deployment with one of the two defects for longer.

- `[auth] scopeless_subjects` and `role_claims` hold per issuer, through
  `ferrohealth-smart` 0.8.9 (GHSA-pfgx-xq28-2629, CWE-863, CWE-639). Before
  it, beside several `[[auth.issuer]]` entries both lists applied to every
  trusted issuer's tokens: a token from any of them whose `sub` was listed
  was granted system-wide access without a scope, and any of them could
  assert roles. An entry is now written `<issuer>#<value>` and holds for
  that issuer alone; beside several issuers a bare entry, or one naming an
  issuer the section does not trust, refuses the start. Upgrade step for a
  deployment with several issuers: write each `scopeless_subjects` entry as
  `<issuer>#<sub>`, and set `role_claims = []` (the permission table reads
  scopes, not roles) or qualify each path, since the default `role_claims`
  is bare and refused. A deployment with one issuer changes nothing (#488).

## [0.0.17] - 2026-11-05

A family upkeep release. The server, the console and the testkit move to
the newest FerroHEALTH family crates, `ferrohealth-server` 0.5.0 among
them, with no change to what FerroPIX answers or reads from its
configuration. RUSTSEC-2026-0440 reaches only the test harness and does not
affect any shipped artefact; its OpenVEX statement records why. The
published crates `ihe-iti` and `nl-generic-functions` keep their versions.

### Changed

- The server, the console and the testkit run on the newest FerroHEALTH
  family releases: `ferrobridge-hl7v2` 0.1.182, `ferrohealth-config` 0.2.9,
  `ferrohealth-server` 0.5.0, `ferrohealth-session` 0.2.3,
  `ferrohealth-telemetry` 0.2.5 and `ferrohealth-usage-report` 0.2.1. None
  changes what FerroPIX answers or how it is configured (#484).

### Security

Shipped with functional changes because: no shipped artefact is affected (the VEX statement below records why), so there is no security update to separate from the other changes this release carries.

- RUSTSEC-2026-0440 (`astral-tokio-tar` is unmaintained, with no patched
  version) does not affect FerroPIX: `testcontainers` reaches the crate only
  in the test harness, and the published `ihe-iti` and `nl-generic-functions` crates do not contain it.
  `deny.toml` accepts the advisory until a `testcontainers` release drops
  the crate (`security/vex/rust-advisories.openvex.json`) (#481).

## [0.0.16] - 2026-11-05

### Changed

- The console journeys and the book's console screenshots run Chrome for
  Testing 157.0.8103.38 (#473).

## [0.0.15] - 2026-11-04

### Changed

- The server, the console and the testkit run on the newest FerroHEALTH
  family releases: `ferrobridge-hl7v2` 0.1.177, `ferrohealth-config`
  0.2.8, which masks a refused configuration value of any type in its
  message and names a key inside an array of tables by its index,
  `ferrohealth-session` 0.2.2, `ferrohealth-telemetry` 0.2.4, whose panic
  line carries the `request_id` of the request it broke, and `ihe-atna`
  0.3.3, whose BALP record names the data of an access by
  `what.identifier` when its id is no FHIR literal reference (#460).

## [0.0.14] - 2026-11-04

### Changed

- The server and console images build on the distroless static base the
  `nonroot` tag resolves to on 2026-11-03, the compose quickstart's
  development issuer and the testkit's stub OpenID Provider run
  `mock-oauth2-server` 6.1.4, the console journeys run Chrome for Testing
  156.0.8078.80, CI audits the workflows with zizmor 1.32.0 through
  `taiki-e/install-action` 2.90.0, and the release lanes write the build
  SBOMs with syft 1.56.0 (#400).
- The operator console draws with FerroUI 0.6.6 and signs in through
  `ferrohealth-session` 0.2.1, whose `[oidc]` section takes `resolve`, to
  reach a provider host at a fixed address, and `[oidc.tls]`, the client
  certificate the console presents to the provider and the lowest TLS
  version of that connection. The server takes `ferrohealth-smart` 0.8.8,
  which that release requires (#451).
- `ihe-iti` 0.0.74 and `nl-generic-functions` 0.0.41 ship a `Cargo.lock`
  that resolves `ferrohealth-smart` 0.8.8. Their code is unchanged (#451).

### Fixed

- The release vulnerability record, the scan before the image tags and the
  weekly published-image scan install Trivy from its GitHub release tarball,
  checked against a sha256 pinned per version. `aquasecurity/setup-trivy`
  downloaded it from `get.trivy.dev`, which stopped resolving on 2026-11-03,
  so every one of those lanes failed (#449).
- The console's Sign out goes to the provider's end-session endpoint only
  when the session it ends holds an ID Token, and otherwise to the
  signed-out page, through `ferrohealth-session` 0.2.1. A Basic sign-out on
  a console with a provider configured went to the provider, which held no
  session of the operator's to end (#456).

## [0.0.13] - 2026-11-03

### Added

- `[server] idle_timeout_ms` (120000 by default) closes a kept-alive HTTP/1.1
  connection that sends no next request within that time, with a clean end
  of stream. The default outlasts the 90 s a common HTTP client keeps an idle
  connection, so the client normally closes first (#384).
- The console's single-key shortcuts are back on FerroUI's `keys` module:
  on a pair `l` links (or asks first when the link merges), `n` decides
  Not a match, `d` defers, `r` puts the focus in the reason, and `[` and
  `]` lead to the neighbouring pairs; in the review queue `o` or `d` opens
  the focused row's side panel. Each control announces its key in
  `aria-keyshortcuts`, and the shortcut legend and the queue's hint list
  `o` and `d` again (#390).

### Changed

- The server takes `ferrohealth-telemetry` 0.2.3. Each exported request span
  is a server span named `{method} {route}`, such as
  `GET /fhir/Patient/$ihe-pix` (the method alone when no route matched),
  where it was named `request`, and its status is an error on a 5xx, under
  the OpenTelemetry HTTP semantic conventions. A method outside the
  standard set reads `_OTHER` in the request line and the span. `/metrics`
  gains `http_server_active_requests`, the requests in flight by method and
  scheme. `[telemetry.otlp]` refuses `trust_roots_file` or
  `client_identity_file` beside an endpoint that is not `https://`, and a
  file that is no PEM of its kind, where it exported in plain text with the
  files ignored. Migration: point the endpoint at `https://` when the
  collector speaks TLS, or drop the two keys when it does not (#382).
- FerroPIX runs on `ferrohealth-server` 0.4.1, which keeps a product's own
  fallback and the layers around it when the stack merges its routes
  (FerroHEALTH/FerroSYS#199). FerroPIX was not exposed to the regression
  0.4.1 fixes: every release ran on 0.3.8, which predates it, and the change
  that took 0.4.0 declared the fallback of the FHIR face and the operator API
  inside their guard, so an anonymous request to a path no route matches is
  refused with `401` before and after (#386).
- The operator console moves to FerroUI 0.6.0 and draws every page whole on
  its server: a link, a search, a filter or a decision loads one complete
  page, and FerroUI's small script modules add the keyboard, the side panels,
  the dialogs and the session warning on top, with every page working when
  they do not load. The console runs no WebAssembly and links no Leptos
  crate; its binary serves FerroUI's stylesheet, theme and script modules
  under `/ferrohealth-ui/0.6.0/`, cached for good, so the image carries the
  binary alone. The Content-Security-Policy now admits scripts and styles
  from the console's own origin alone, `script-src 'self'; style-src 'self'`,
  with no nonce and no `'wasm-unsafe-eval'`. The review queue's At a glance
  button now opens its side panel on a click, where the row's link took the
  press before (#388).
- The operator console moves to FerroUI 0.6.2 and `ferrohealth-server`
  0.4.2. A select in a dense options row and a long identifier or link in
  a stacked table no longer scroll the page sideways at 320 px. The
  console's Content-Security-Policy is unchanged (`script-src 'self';
  style-src 'self'`, no nonce) and now comes from the family's
  server-rendered console headers, FerroUI's script modules are served
  under `/ferrohealth-ui/0.6.2/`, and About names FerroUI 0.6.2 (#394).
- `ihe-iti` 0.0.67 and `nl-generic-functions` 0.0.34 drop the functions that only forwarded to another, so callers name the target: `PatientQuery::default()` and `Paging::default()` for the removed `new()`, `mcsd::replica::Scope::default()` for `Scope::everything()`, `Answer::ok` for `pdqm::server::retrieved` and `pmir::server::subscription::current`, and `Answer::created` for `pmir::server::subscription::created`. `server::format::FormatError`, with its `UnsupportedMediaType` and `NotAcceptable` variants, replaces `Unacceptable` as the error of `Format::negotiate` and `Format::unsupported_media_type()` as the `415` refusal. Every answer and message on the wire is unchanged (#404).
- `ihe-iti` 0.0.68 reads and writes the SOAP 1.2 envelope of ITI TF-2 Appendix V once, in the new `soap` feature: `soap::read` and `soap::answer` read an envelope through a `soap::Visitor`, `soap::write` writes one, and `soap::FaultCode`, `soap::Malformed` and the `ENVELOPE`, `ADDRESSING`, `ANONYMOUS` and `MEDIA_TYPE` constants are its own. `xcpd` reads and writes through it. `nl-generic-functions` 0.0.35's `mitz` feature now depends on `ihe-iti` with `soap` and reads the Mitz answer's envelope through it. A product changes `xcpd::error::FaultCode` and `mitz::error::FaultCode` to `ihe_iti::soap::FaultCode` (Mitz now names `VersionMismatch`, `MustUnderstand` and `DataEncodingUnknown`, which it reported as another code), and the `NotSoap`, `NotXml`, `DocumentType`, `TooDeep` and `NotAnEnvelope` variants of `xcpd::error::Malformation` and `mitz::error::Malformation` to `Malformation::Envelope(soap::Malformed::…)`. Every request, answer and fault on the wire is unchanged (#405).
- `ihe-iti` 0.0.69 holds the request authorizer once, in the new `authorizer` feature, which `pixm`, `pdqm`, `mcsd`, `pmir` and `smart` turn on and which compiles no FHIR model: `authorizer::send`, the send that resends once when the authorizer asks, and its `Unsent` are public. `nl-generic-functions` 0.0.36 drops its `authorizer` module and feature: the NVI client authenticates through `ihe_iti::authorizer`, so a product that implements an authorizer for it changes `nl_generic_functions::authorizer::{Authorizer, Authorized, AuthorizerError, Retry}` to `ihe_iti::authorizer::…` and depends on `ihe-iti` with `authorizer`. The token renewal stays with `ferrohealth-smart`'s `TokenSource`. Every request either crate sends is unchanged (#406).
- `ihe-iti` 0.0.70 and `nl-generic-functions` 0.0.37 write each shape the PDQm, PIXm, mCSD, PMIR, XCPD, NVI and Mitz clients share once. `authorizer::send` is generic over the client's error, which implements the new `exchange::Unanswered` and `authorizer::Unauthenticated`, and `authorizer::Unsent` is gone; `exchange::read` reads an answer to a bound, and `soap::post`, with the new `soap::Refusal`, sends a SOAP 1.2 message over HTTP, so the `soap` feature now compiles `reqwest`. The PDQm and PIXm `Malformation` hold `NotFhirJson`, `TooLarge`, `NotJson`, `NotAResource` and `Decode` in the new `outcome::Unreadable`, matched as `Malformation::Unreadable(Unreadable::NotFhirJson)`. `mcsd::directory::DirectoryEntry<Organization>` and `DirectoryEntry<Endpoint>`, over the sealed `DirectoryResource`, replace `DirectoryOrganization` and `DirectoryEndpoint`. `pixm::server::feed::Revision::into_patient` and `server::answer::Answer::into_resource`, which nothing called, are removed. Every request and answer on the wire is unchanged (#407).
- The operator console signs in and keeps its sessions through `ferrohealth-session` 0.1.0, the FerroHEALTH console sign-in crate, in place of its own copy. `[oidc]` now needs only `issuer`, `client_id` and `redirect_uri`: the provider's endpoints are discovered when the console starts, and `authorization_endpoint`, `token_endpoint`, `jwks_uri`, `end_session_endpoint` and the new `revocation_endpoint` each take the place of the discovered one; `ca_file` and `timeout_s` (default 10) are new. `[session]` gains `store` (`memory`, the default, or `sealed` with `key` or `key_file`), and refuses an `absolute_timeout_s` shorter than `idle_timeout_s`. `config check` calls no provider: a section that leaves the endpoints to discovery is read when the console starts. The routes `/login`, `/auth/callback`, `/logout` and `/session` keep their paths; a sign-out now revokes the session's token when the provider has a revocation endpoint, and a console with no provider ends the session and lands on the signed-out page in place of answering `503`. A page whose session lives on but whose access token the provider could not renew sends the steward to the new `/sign-in/unrenewed`, which says so and leads back to the page (#418).
- `ihe-iti` 0.0.71 and `nl-generic-functions` 0.0.38: a client's `with_authorizer` is now the one method of the `ihe_iti::authorizer::Authorizable` trait, which the PIXm, PDQm, mCSD and NVI clients and the PMIR subscriber implement, so a caller imports the trait to call it. The FHIR search value escaping and the FHIR JSON media type check move into the new `rest` feature as `ihe_iti::rest::escape` and `ihe_iti::rest::fhir_json`, which `pixm`, `pdqm`, `mcsd`, `pmir` and the `nvi` feature of `nl-generic-functions` turn on. Every message, answer and audit record is unchanged (#425).
- `ihe-iti` 0.0.72 and `nl-generic-functions` 0.0.39: the new `mcsd::directory::identifier_pairs` reads the `system` and `value` of a list of FHIR identifiers, which `DirectoryEntry<Organization>::identifiers` and `nl_generic_functions::lrza::ura` share, so the `lrza` feature now takes `ihe-iti` with `mcsd`. The mCSD client reads its search and history pages through one pager, and the mCSD, PDQm and PMIR readers share one owner of an entry's `fullUrl`, a request URL's logical id and the `next` link. Every message, answer and audit record is unchanged (#430).
- The operator console takes `ferrohealth-session` 0.1.1. Its `[oidc] post_logout_redirect_uri`, like `redirect_uri`, must be an `http` or `https` URL with a host and no userinfo. The session route now answers a gone session with an RFC 9457 problem whose detail is the catalog's `session-gone`. The provider, redirect and scope rules of `[oidc]`, and the refusal of a sign-in page as a return, are the crate's now; every configuration refusal names the same key as before (#432).

### Removed

- The console's `[server] site_root` key, its
  `FERROPIX_CONSOLE__SERVER__SITE_ROOT` variable and the `/site` directory of
  the console image: there is no site bundle to serve. A configuration that
  still sets the key is refused at start, naming it, so remove it; the Helm
  chart (0.3.5) no longer sets it. The console's own single-key shortcuts
  (`l`, `n`, `d`, `r`, `[` and `]` on a pair, `o` and `d` on the review
  queue) are gone until FerroUI binds a control's key (#390); every action
  keeps its button or link, and `/`, `?`, `j`, `k`, Enter and the digits
  stay (#388).

### Fixed

- The console dashboard's Listeners card shows the feed sender's real state.
  It read a readiness indicator the server never registers, so the row read
  Off on every deployment; the console and the server now take the
  indicator names from one definition in the operator API (#383).
- On a kept-alive HTTP/1.1 connection, `[server] header_read_timeout_ms`
  counts from the first byte of each request head. It used to count from the
  end of the previous answer, so it also closed an idle connection after
  30 s, sometimes as a client sent its next request into it, which a `POST`
  cannot safely retry (#384).

## [0.0.12] - 2026-10-29

### Changed

- The operator API, and the refusals the HTTP stack writes outside the FHIR
  face and the XCPD gateway, answer every error as RFC 9457 problem details,
  `application/problem+json`, where they answered a FHIR `OperationOutcome`.
  The status codes are unchanged. FerroPIX's problem types are defined once,
  each `type` a section of the book's Problem types page
  (<https://ferropix.eu/docs/operate/problems.html>), and a problem quotes
  nothing from the request. The FHIR face and the XCPD gateway keep their
  `OperationOutcome` and SOAP answers. Breaking for a client of the operator
  API that read the `issue` array: read `type`, `status` and `detail`
  instead. The console reads the new body (#379).
- `ferrohealth-server` 0.3.8: a `[server.tls]` table that sets
  `client_ca_file` while `client_auth` is `"none"`, the default included, is
  refused at load. Set `client_auth = "required"` (or `"optional"`) beside
  the CA, or remove it (#379).

## [0.0.11] - 2026-10-28

### Fixed

- A response to a request whose body FerroPIX left unread, such as a `404`
  to a `POST` of a path it does not serve or a declared-length `413`, now
  carries `Connection: close`, so a client opens a new connection for its
  next request where it used to meet a closed socket (RFC 9112 §9.6) (#371).
- Every request leaves one request line, a timeout `408`, a declared-length
  `413` and the `500` of a panicked handler included, and a `413` for a body
  with no declared length that passes `[server] body_limit_bytes` is
  answered with an `OperationOutcome`, as the declared-length `413` is (#371).
- Every accepted connection sets `TCP_NODELAY`, so a small response no
  longer waits on the client's delayed acknowledgment, and an HTTP/2 request
  still running when the drain bound passes is cancelled before the server
  exits, as an HTTP/1.1 request already was (#371).
- `[auth] ca_file` is trusted under `mode = "introspection"` too: with
  `ferrohealth-smart` 0.8.6 the server reads the issuer's metadata, calls
  the introspection endpoint and requests its own token trusting it, so an
  issuer behind a private certificate authority is reached with the setting
  that reaches it under `mode = "jwt"` (#373).
- The console takes `ferrohealth-ui` 0.5.5: the skip link moves the focus
  to the main area once the page has hydrated, so the next Tab reaches the
  page's first control (WCAG 2.2 SC 2.4.1); a search answered with `401`
  sends every other tab of the console to sign-in; and the search panel no
  longer panics when a navigation leaves the page while it opens (#373).

### Security

Shipped with functional changes because: the fix exists only in `ferrohealth-server` 0.3.7, which carries functional fixes in the same serving path beside it, so there is no security-only release of the crate for FerroPIX to take. The release also takes the newest shared crates (#373), so the fix ships on the family's current line.

- The server and the console take `ferrohealth-server`
  0.3.7 in place of 0.3.4 (GHSA-2mc2-h3jq-c5wg). Every earlier release held
  a plain-HTTP connection that never sent a byte for as long as the client
  kept it open, so silent connections from a client with no credentials
  could exhaust the process's file descriptors and stop it answering, health
  checks included; the listener then retried a failed `accept` at once and
  logged every failure. Such a connection now closes once
  `[server] header_read_timeout_ms` passes (30 s by default), counted from
  accept, and after an `EMFILE` or `ENFILE` the listener pauses up to 1 s
  before it accepts again and logs one warning every 10 seconds (#371).

## [0.0.10] - 2026-10-27

### Added

- The book's steward's guide walks the review queue, the three decisions,
  the merge and the unmerge in the console, with what each records and
  how a stale decision is answered (#106).
- The console's review queue draws the open pairs in FerroUI's work-list
  (#109): both leading names, their birth dates and domains, the score
  with its bar, the grade and the time queued. `j` and `k` move, Enter
  opens the pair, and `o` or `d` opens it at a glance in a side panel with
  Open to decide and Defer. The filters and the paging are posted, so the
  queue's state stays out of the address.
- The console's compare-and-decide page (#110): the two records side by
  side with the differing rows first, the score breakdown on the
  thresholds' scale, the blocking key, each record's patient with its
  identifiers masked, and the docked decision bar with Link (`l`), Not a
  match (`n`), Defer (`d`), the reason (`r`) and the neighbouring pairs
  (`[`, `]`). A link that merges two patients asks first in a danger
  dialog that names the effect, a decision posts the versions the page
  showed, a stale decision comes back in the bar with the ways on, and a
  decision without a reason is never sent.
- The console's merge and unmerge pages (#111): Merge into… previews the
  merge of the patient you name, the older surviving, with the
  identifiers that move, the pseudonyms that resolve to the survivor, the
  subscriptions told and the candidates closed; Unmerge… shows the latest
  merge into the patient with its reason and the preview of its revert,
  or names the merge to revert first. Both ask in a danger dialog with
  your reason, post the versions the preview read, and draw a stale answer
  in place.
- The console's pseudonymisation domains page draws every domain with its
  namespace, consumer, count of pseudonyms and state, and Resolve a
  pseudonym (#116): the domain, the pseudonym and a reason, posted and
  answered with the patient it belongs to, which the server records as a
  disclosure. The pseudonym never reaches an address and the answer never
  shows it. An administrator adds, renames, gives another consumer or
  retires a domain from the same page, and the patient's Pseudonyms tab
  links to it.
- `ihe-iti` 0.0.66 writes the audit records of the PIXm Manager and the
  PDQm Supplier behind `balp` (#350): `pixm::audit::manager_query` and
  `manager_feed` for ITI-83 and ITI-104, `pdqm::audit::supplier_records`
  for ITI-78 and ITI-119, from a `received::Received` request. The server
  writes its records through them, and the audit corpus checks all 13 IHE
  examples, both actors of each transaction.

### Changed

- Only a pseudonymisation domain's own consumer reads its pseudonyms
  through PIXm ITI-83 (#339). Another Consumer that names the domain as
  `targetSystem` now gets no pseudonym for it, where it read a minted one
  before, and a query naming no `targetSystem` carries the pseudonyms of
  the caller's own domains alone, by `GET` and by `POST`. A Consumer that
  read another domain's pseudonyms must ask as that domain's consumer.
- The Helm chart is 0.3.2: the server and the console containers carry an
  ephemeral-storage request and limit beside their memory limit
  (`resources`, `console.resources`; 256 MiB for the server, which holds the
  audit spool on its default `emptyDir`), and `deploy/helm/validate.sh`
  refuses a container without both limits (#360).

### Fixed

- The console refuses `session.secure_cookie = false` unless it is plain
  HTTP on loopback: its `oidc.redirect_uri`, or, when it signs in nowhere,
  its `server.listen` address (#358). Before, a console with no `[oidc]`
  section took it on any listen address, and sent its cookies without
  `Secure`.

## [0.0.9] - 2026-10-27

### Added

- The console hydrates the whole page on FerroUI 0.5, so a link, a search,
  a trail filter, a reveal or a domain's form keeps the page and loads no
  new document (#214). The top bar's search panel offers the pages, the
  identifier domains and the preferences whose names hold the words, never
  a person: a patient search runs on Enter or the panel's last row, posted
  and audited. `?` opens the shortcut legend on every screen, and `1` to `4`
  open the patient record's tabs (#204).
- The console leaves for sign-in the moment its session ends, on FerroUI's
  session watch (#322): two minutes before the idle timeout a signed-in
  page warns with Stay signed in and Sign out, signing out in one tab ends
  every tab, and the sign-in leads back to the page you were on. The new
  `/session` route answers what the session has left (`GET`, which never
  extends it) and extends it on the steward's own activity (`POST`), with
  `401` once the session is gone.

### Changed

- W3C DID Resolution 1.0 moves to the Candidate Recommendation Draft of
  2026-10-26, re-vendored by version and digest, as the freshness check
  reported (#275).
- The Helm chart is 0.3.1, the same templates and values as 0.3.0, with
  v0.0.9 as its appVersion.

## [0.0.8] - 2026-10-27

### Added

- Both binaries take `--set key=value`, any number of times, which sets a key over the file and the environment (#295). `RUST_LOG` sets the server's `telemetry.filter`. `config check` prints every key of the running configuration as `key = value  # source`, naming the file, the default, the variable or the `--set` argument that set it, with every secret shown as `***`.
- The server serves `GET {base}/metrics`, every metric in the Prometheus text format, with no token, and its request log records each request in `http_server_request_duration_seconds` (OpenTelemetry `http.server.request.duration`) by method, route template and status (#296). `[telemetry]` gains `logged_query_parameters`, `environment` and the `[telemetry.otlp]` table (`endpoint`, `traces`, `metrics`, `sample_ratio`, `trust_roots_file`, `client_identity_file`), which pushes the metrics beside the spans. The operator console reads the same `[telemetry]` section, with `RUST_LOG` as the alias of its `telemetry.filter`.
- The server takes the `[server]` keys every FerroHEALTH server shares (#299): `header_read_timeout_ms`, `max_concurrent_requests` with `retry_after_s` (past the bound a request is answered `503` with `Retry-After`, and the health routes never are), `trusted_proxies` with `forwarded_header`, `compression` with `compression_min_bytes`, and `[server.tls]`, which makes the listener speak TLS with an optional client certificate, reads its files again on `SIGHUP`, and has `healthcheck` probe over it.
- The server's `[auth]` takes every key of `ferrohealth-smart` (#303): `ca_file`, trust roots an issuer behind a private certificate authority is read with; `mode = "introspection"` with `[auth.introspection]`, which checks an opaque token at the issuer's RFC 7662 endpoint; a flat `issuer`; `scopes_supported` and `capabilities` for the discovery document; `role_claims` and `scopeless_subjects`.
- The server and the operator console serve `GET {base}/health/liveness`, which answers `200` while the process serves and checks nothing (#297).
- The Helm chart 0.3.0 sets `enableServiceLinks: false` on the server's and the console's pods, and takes `hostUsers` (default `false`, each pod in its own user namespace) and `supplementalGroupsPolicy` (default `Strict`) from its values (#291). A cluster whose nodes do not support user namespaces sets `hostUsers: true`, or the pods do not start.

### Changed

- **Breaking:** the server and the operator console read their configuration through `ferrohealth-config` 0.2.5 and hold their secrets in `ferrohealth-secret` 0.2.0, both pinned exactly, and FerroPIX's own loaders, provenance and secret types are deleted (#295). The file, `FERROPIX_CONFIG`, `FERROPIX_CONSOLE_CONFIG` and every `FERROPIX__…` and `FERROPIX_CONSOLE__…` key keep their names. What changes for an operator:
  - A secret file loses only its trailing line ending. Leading and other whitespace is now part of the secret, where it was trimmed, so a file holding only spaces is a secret of spaces and no longer refused as empty.
  - A refused configuration names every refusal (up to 16) on one line, each with its key, the variable or `--set` argument that set it, and the closest known key, where it named the first fault with its line and column.
  - A top-level key can be set from the environment, `FERROPIX__PROFILE=development`, where a variable needed a section and a key. A list key also takes comma-separated values.
  - The console reads a `FERROPIX_CONSOLE__` value as the type its key wants, where it read any value that parsed as TOML as that TOML value.
- **Breaking:** the server and the operator console run their console log, request log, span export and panic hook on `ferrohealth-telemetry` 0.2.2, pinned exactly, and the request id on `ferrohealth-server`, and FerroPIX's own `telemetry.rs`, `request_log.rs` and `request_id.rs` are deleted (#296). What changes for an operator:
  - `telemetry.otlp_endpoint` is removed: set `[telemetry.otlp] endpoint`. An `https` collector is trusted through the platform's roots and `trust_roots_file`, where it was the WebPKI roots compiled in.
  - `telemetry.filter` defaults to `info,hyper=warn,tower=warn,h2=warn`, where it was `info`.
  - The request log is written under the target `ferrohealth_telemetry::request`, where it was `ferropix_server::request`. Its `request_id` is the id the server minted, and the new `client_named` says whether the client sent one; the client's `X-Request-Id` is echoed on the response and no longer logged. The line gains `query`, empty unless `telemetry.logged_query_parameters` names a parameter.
  - The request line's `caller` and `domain` are left off a line they do not apply to, where they were `-`, and `domain` separates several domains with a comma, where it used a space.
  - The steward trail of `GET /operator/actions` records the server's request id. A BALP record keeps the `X-Request-Id` of the exchange, the client's when it sent a legal one.
  - The body of a `500` from a panicking handler names the server's request id, which the log line carries, where it named the client's.
  - The exported `request` span carries the server's request id.
  - The console's log takes `[telemetry]` (`format`, `filter`) where it read only `RUST_LOG`, and it renders as the server's does.
- **Breaking:** the server and the operator console serve the health routes of `ferrohealth-server` over the readiness registry and lifecycle of `ferrohealth-health` 0.1.1, pinned exactly, and FerroPIX's own registry and readiness documents are deleted (#297). What changes for an operator:
  - `GET {base}/health` answers the status of readiness with `{"state":"up"}` or `{"state":"down"}`, where it was liveness with no body (the console's answered `{"status":"up"}`). Point a liveness probe at `GET {base}/health/liveness`; the chart does.
  - The readiness document lists `indicators` as `[{"name", "state"}]` with a `phase`, where it was an object by name, and the open route no longer says why an indicator is down: `GET {base}/operator/dependencies` gives the detail behind the steward scope.
  - Readiness answers `503` while the server boots and from the moment `SIGTERM` or `SIGINT` arrives, so traffic stops before the drain.
  - The console probes the server's `GET {base}/health/liveness`.
- **Breaking:** the server sends its installation report through `ferrohealth-usage-report` 0.2.0, pinned exactly, and FerroPIX's own reporter, envelope types, state directory and window are deleted (#298). The `[usage_report]` keys, the state directory's files and the report's `status` keep their names. What changes for an operator:
  - The daily report leaves a counter out while it is zero, where it always sent `responses_4xx`.
  - The boot line ends "no clinical content, identifiers, URLs or request paths", the wording every FerroHEALTH product writes.
  - A refused `usage_report.endpoint` is named with the crate's rule, at load.
- **Breaking:** the server and the operator console run their HTTP stack, drain, health probe and shared subcommands on `ferrohealth-server` 0.3.4, pinned exactly, and FerroPIX's own middleware, panic catch, drain, signal handling, `healthcheck.rs` (both binaries) and the console's security headers and same-origin check are deleted (#299). `[server]` is the crate's `ServerSection`. What changes for an operator:
  - `server.public_base_url` is the top-level key `public_base_url` (`FERROPIX__PUBLIC_BASE_URL`); the Helm chart's `config.server.public_base_url` is `config.public_base_url`.
  - `server.drain_timeout_ms` is removed: set `server.shutdown_timeout_ms` (default `10000`), the time the requests in flight get once the listener closed, and `server.drain_delay_ms` (default `0`), the time the listener keeps accepting with readiness already `503`.
  - `[server.caller_rate]` is refused at load, since FerroPIX mounts no per-caller limit.
  - A `408`, a `413` and a load `503` written by the stack, and the `500` of a panicking handler, are FHIR `OperationOutcome`s (`timeout`, `too-long`, `throttled`, `exception`), where they were an empty body or `{"error":"internal","request_id":…}`.
  - Responses are compressed with gzip or Brotli when the client accepts one and the body is at least 1 KiB; `server.compression = false` turns it off.
  - `ferropix-console healthcheck` asks `GET /health/readiness`, where it asked `GET /health`, and both probes report `healthy` or `unhealthy: …` on one line. The console's drain on `SIGTERM` is bounded at ten seconds, where it waited for every connection.
  - The console's responses carry `Cross-Origin-Opener-Policy: same-origin`.
- **Breaking:** the server's `[auth]` is `ferrohealth-smart`'s `AuthSection`, and FerroPIX's own copy of the section is deleted (#303). What changes for an operator:
  - `[[auth.issuer]] clients` moves to the new `[[trust.issuer]]` table (`issuer`, `clients`), whose `issuer` must be one `[auth]` names.
  - `auth.steward_scope` is `auth.product_scope` (empty for `__ferropix.steward`), and `auth.admin_scope` is `operator.admin_scope`.
  - `auth.challenge_realm` is `auth.realm`, and an empty value names none.
  - `auth.enabled = false` is refused.
  - The server pins `ferrohealth-smart` 0.8.2 exactly, which refuses a misspelt key inside an `[[auth.issuer]]` entry by its name, and `ihe-iti` 0.0.65 and `nl-generic-functions` 0.0.33 require it as a caret, `0.8.2`. The Helm chart's README declares a Source's client under `config.trust.issuer`.
- **Breaking:** the server pins `ihe-atna` 0.3.0 exactly, and `ihe-iti` 0.0.64 requires it as a caret, `0.3.0` (#300). A product that takes `ihe-iti` moves its own `ihe-atna` pin to the 0.3 line with it. The BALP records FerroPIX writes do not change: 0.3.0 adds `User::with_policies`, which FerroPIX does not call. FerroPIX does not write the EHDS access record of `ehds-logging`: Regulation (EU) 2025/327 puts that log on an EHR system (Annex II 3.2), one that holds a priority category of Article 14(1), and the cross-reference holds none.
- The server pins `ferrohealth-smart` 0.8.1 exactly, and `ihe-iti` 0.0.63 and `nl-generic-functions` 0.0.32 require it as a caret, `0.8.1` (#294). A product that takes either crate moves its own `ferrohealth-smart` pin to the 0.8 line with it. Between 0.7.4 and 0.8.1 the crate renders every secret and masked URL through `ferrohealth-secret`.
- The operator console signs stewards in, refreshes their access tokens and signs them out through `ferrohealth_smart::oidc::RelyingParty`, the family's OpenID Connect relying-party client, and its own copy of the client is deleted (#294). The `[oidc]` keys, the routes, the cookies and the session store are unchanged. When a token answer names no scope, the scopes a session holds now include `offline_access` where `[oidc] offline_access` asked for it.

### Fixed

- The compose quickstart declares the healthchecks of the server and the console on their services, the same `healthcheck` subcommands the images' HEALTHCHECK runs, so `podman compose up --wait` starts the console and returns as `docker compose` does (#292). Podman runs the published images with no healthcheck, so a `service_healthy` dependent never started.

## [0.0.7] - 2026-10-26

### Added

- The server sends ITI-10, the PIX Update Notification, to the HL7 v2 consumers `[[hl7v2.consumers]]` names (#113). Every cross-reference change, whether a feed that creates or links a record, a merge, a revert or a removal, writes one ADT^A31 per consumer whose domains of interest the patient holds an identifier in to the outbox in the same transaction, listing the patient's identifiers in those domains (ITI TF-2 3.10.4.1.2). The sender delivers each consumer's notifications in order over MLLP through `ferrobridge-hl7v2` 0.1.158, checks the acknowledgment, retries within `[hl7v2.notification]`, and writes the Manager's audit record of ITI TF-2 3.10.5.1.1 for each notification the consumer answered. The dependency report names each consumer with its latest outcome (`consumer`, a new upstream kind), and the testkit has a stub MLLP consumer.
- The server sends ITI-93 to its PMIR subscribers (#104). Every committed change to a patient, whether from a feed, a Source's merge, an ITI-93 change, or a steward's link, merge or revert, writes one message per matching active subscription to the outbox in the same transaction, in the subscription's payload format. The sender delivers each subscription's messages in order with its channel headers, retries within `[pmir.feed]`, then sets the subscription to `error` with the reason, and an enable resumes from the next message. The dependency report names each subscriber with its latest outcome, and the new `outbox` readiness indicator reports a stuck sender. The unused `feed_outbox` table is dropped.

### Changed

- `ihe-iti` 0.0.62 and `nl-generic-functions` 0.0.31 take caret requirements on the family's shared crates, `ferrohealth-smart` 0.7.4 and, for `ihe-iti`, `ihe-atna` 0.2.13, so a FerroAUTH or FerroAUDIT patch reaches a product's lockfile without a release of these crates first (#281). The server pins both exactly, `ferrohealth-smart` 0.7.4 and `ihe-atna` 0.2.13.

### Fixed

- The release lane installs kubeconform beside helm, so the chart job validates and publishes the chart (#278). The v0.0.6 release published its images and binaries but no chart, and the chart for v0.0.6 is published through the chart fix lane.
- The chart job logs in to the registry before it attests the chart, so the provenance attestation is pushed beside the chart (#278). Chart 0.2.0 was pushed without its attestation; chart 0.2.1, the same templates and values for v0.0.6, is published with it. Chart 0.2.2 carries v0.0.7.

## [0.0.6] - 2026-10-26

### Added

- Pseudonyms (#114, #115):
  - An ITI-83 query that names a pseudonymisation domain as `targetSystem` answers the person's pseudonym in it. The domain's consumer mints it on the first ask, as one value however many first asks arrive at once. Any other caller reads only a minted pseudonym, a query that names no `targetSystem` mints nothing, and each mint writes its own BALP Create record.
  - The domains are seeded from `[[pseudonym_domain]]` with their `consumer_client_id`. The operator API lists, adds, changes and retires them, a steward mints through `POST /operator/pseudonyms`, and the reverse resolution `POST /operator/pseudonyms/resolve` is a steward action and a BALP disclosure.
  - A pseudonym resolves to the survivor while its person is merged, and to its own person again after the revert.
- The quickstart seeds the BSN and the pseudonymised BSN as `authoritative`, sealed identifier domains (#117). A pseudonymised BSN links two records deterministically, as a BSN does, and never reaches a log. A BSN that fails the eleven-proof is refused at the feed. The book's Dutch identifiers page states what is held, and that no BSNk service is called.
- `ihe-iti` 0.0.61 has the feature `smart` (#268):
  `authorizer::smart::TokenAuthorizer` is the IUA authorizer over
  `ferrohealth-smart`'s client-credentials `TokenSource`. Each PIXm, PDQm,
  mCSD or PMIR request carries the current token as a bearer token marked
  sensitive. A `401` drops the refused token and sends the request once
  more with a new one, and a token that cannot be obtained is an
  `AuthorizerError` whose source is the `TokenError`.
- Each release publishes the Helm chart to
  `oci://ghcr.io/ferrohealth/charts/ferropix` (#269): the reusable
  `build-chart.yml` packages it with the release as its app version and the
  server and console images pinned by the digests the release scanned,
  pushes it and attests its build provenance. `publish-chart.yml` publishes
  a chart fix between releases. The chart, now 0.2.0, documents the Service
  that serves PIXm and PDQm and the values that declare a domain and its
  Source, and adds the named template `ferropix.fhirBaseUrl` for a parent
  chart.
- The server receives ITI-93 as the PMIR Patient Identity Registry (#103):
  `POST {base}/fhir` from the master domain's Source, by its client id,
  applies each change of the feed message in JSON or XML. A create takes the
  Patient's UUID id as the patient's id, and a create of a held patient
  updates it; an update revises it; a merge (`replaced-by`) merges the
  patient into the survivor as the Source's own merge; a delete removes its
  master identifier. A non-UUID id is refused per entry with `invalid`, a
  patient the server does not hold with `404`, and an unmerge with `405`.
  Every message writes one BALP record. A served `Patient` no longer lists
  its master identifier twice.
- Matching never merges two master identities (#103): a master-domain
  record keeps its own patient, two master patients an identifier names are
  held apart as a candidate with the `master_identities` conflict, and a
  master identity survives any other patient. Between two patients of one
  kind the one created first survives, whatever the format of its id.
- The server answers ITI-94 as the PMIR Patient Identity Registry (#105):
  `POST {base}/fhir/Subscription` creates an active subscription held to
  the PMIR Subscription profile with one of the four criteria, and `GET`,
  the enable and disable `PUT` and `DELETE` of `Subscription/{id}` read,
  switch and delete it; the channel endpoint is `https`, every request is
  audited, the `CapabilityStatement` declares the `Subscription` resource,
  and a deleted subscription leaves the dashboard's count in error.
  `ihe-iti` 0.0.59 adds the `created` and `current` answers of a
  `Subscription`.
- The outbox keeps a delivered or abandoned message for `[outbox]
  retention_days` (30) and then prunes it, `prune_batch` at a time, once an
  hour (#251); a pending message is never pruned. The server's role prunes
  through the `pix.prune_outbox` function and holds no `DELETE` on the
  outbox.
- `ihe-iti` 0.0.58 carries the PMIR Patient Identity Registry side behind
  `pmir-server` (#102): `pmir::server::feed::FeedMessage` reads an ITI-93
  feed message in FHIR JSON or XML with its Patients, `feed::response`
  writes the response with a correlated refusal per entry,
  `pmir::server::subscription::RequestedSubscription` reads an ITI-94
  `Subscription` with one of the four criteria and `Criteria::matches` tests
  a Patient against them, and `pmir::server::notification::message` builds
  the ITI-93 message a subscriber receives.
- A durable outbox for outbound messages (#239): an XCPD asynchronous answer
  is written to `pix.outbox`, its payload sealed under the store's key,
  before the request is accepted with `202`, so a restart delivers it; the
  sender retries with a doubling wait, abandons a message whose attempts are
  spent, and finishes the message in flight on `SIGTERM` within the drain;
  `db reseal` rewrites the waiting payloads. ITI-10 will deliver through the
  same outbox.
- IHE's twelve ITI-55 example messages are vendored by
  `scripts/vendor/ihe-xcpd-examples.sh` (#228), and `ihe-iti`'s tests read
  them: the Responding Gateway reads IHE's request, every element its
  answers and its `NS250` refusal write is one IHE's examples carry, and the
  Initiating Gateway reads IHE's Case 2, 3 and 5 answers.
- The W3C Web Services Addressing 1.0 SOAP Binding Recommendation is vendored
  by `scripts/vendor/w3c-ws-addressing.sh` (#241), so the XCPD Responding
  Gateway's citation of its §5.2.2 is checked against the text in the
  repository.
- The XCPD asynchronous delivery presents a client certificate for mutual
  TLS (#240): `[xcpd] client_certificate_file` and `client_key_file` name the
  PEM chain and key, and `reply_trust_file` the authorities trusted for a
  reply endpoint beside the system roots.

### Changed

- The pins the freshness check reported behind upstream move (#252): W3C DID
  Resolution 1.0 to the Candidate Recommendation Draft of 2026-10-25,
  re-vendored, the console journeys' Chrome for Testing to 156.0.8078.47,
  and CI's yq to 4.54.1, each by version and digest.
- `ihe-iti` 0.0.57 names the receiver of a Responding Gateway answer by its
  device alone, as IHE's example answers do (#228); the answer no longer
  repeats the initiating community as the receiver's organization.

### Fixed

- The IHE citation guard reads a vendor cache that is a symbolic link, and
  in a git worktree with none of its own the main worktree's cache (#253),
  so a worktree checks the cache-only citations the main checkout can.
- The IHE citation guard reads the seventh-level headings profiles.ihe.net
  renders as `<h7>` (#237), so a citation of such a section, ITI TF-2
  §3.21.4.1.2.5.2 among them, is checked instead of refused when the HL7 v2
  cache is fetched.

### Security

Shipped with functional changes because: the advisory fix is a dependency move, and the unreleased functional changes already on `main` ship in the same release.

- The workspace takes `ferrohealth-smart` 0.7.1, which fixes GHSA-vphj-3f8c-5hpx, and `ihe-atna` 0.2.11. `ihe-iti` 0.0.60 and `nl-generic-functions` 0.0.30 are released against them.

## [0.0.5] - 2026-10-25

### Added

- The XCPD Responding Gateway answers the asynchronous exchange of ITI TF-2
  Appendix V.5 (#232): a request whose `ReplyTo` starts with one of
  `[xcpd] reply_endpoints` is accepted `202` and its answer posted to that
  endpoint with `RelatesTo` and `To`, retried with a doubling wait up to
  `[xcpd] delivery_attempts`; any other `ReplyTo` is a `Sender` fault. The
  Deferred Response Option is not offered. `ihe-iti` 0.0.55 writes the
  answer's `wsa:To` for an asynchronous request, and ITI TF-2 Appendix V is
  vendored beside ITI-38.
- The server answers ITI-55 as an XCPD Responding Gateway (#231) at
  `POST {base}/xcpd`, behind `[xcpd]`: a shared identifier is looked up in
  the cross-reference and demographics are scored by the matcher, settling
  the five cases of ITI TF-2 §3.55.4.2.3; the answer carries the patient's
  identifiers in the `[xcpd] domains`, a Deferred request is refused with
  `NS250`, a query from an initiating community not listed is Case 5, and
  every query writes the Responding Gateway audit record of §3.55.5.1.2.
- `ihe-iti` 0.0.54 carries the Responding Gateway side of ITI-55 in the
  `xcpd` feature (#230): `xcpd::responding::query::read` reads a Cross
  Gateway Patient Discovery request in each mode of ITI TF-2 §3.55.1,
  `xcpd::responding::answer` writes the answer of the five cases of
  §3.55.4.2.3, the `NS250` acknowledgement of a Deferred request and a SOAP
  fault, and `xcpd::responding::audit::RespondingAuditEvent` is the
  Responding Gateway audit message of §3.55.5.1.2.
- Automatic probabilistic linking keeps its ground (#112): with
  `[matching] auto_link = true`, each record a `certain` pair moves gets a
  link of kind `probabilistic` with the score and the evidence the pair was
  graded on, and the merge is an `auto-link` system action. The book's
  Matching page explains the switch and how to earn it.
- A steward's merge and its revert in the operator API (#108).
  `GET /operator/merges/preview` answers the whole effect of a merge or a
  revert and writes nothing; `POST /operator/merges` merges two persons with
  the versions the steward read, and `POST /operator/merges/{id}/revert`
  reverts the survivor's latest merge, replaying its moves backwards and
  making the merged person active again. A person that changed since the
  preview is `409`, and a revert out of order is `409` with the merge to
  revert first in its preview. Each is one steward action with its reason
  and one BALP record.
- The HL7 v2 face refuses ITI-22, the Patient Demographics and Visit
  Query, by name: a QBP^ZV1 is acknowledged `AR` with ERR code `200` and a
  text that points to ITI-21, since FerroPIX keeps no visit data and the
  transaction returns a PV1 per patient (ITI TF-2 §3.22.4.2.2.7) (#199).
- The review queue and the steward's decisions in the operator API (#107).
  `GET /operator/candidates` lists the open candidates and the deferred
  ones whose day has come, by grade, score and age, filtered by grade,
  domain, age and deferral; `GET /operator/candidates/{id}` answers one with
  its evidence, the two records at their versions and their persons'
  identifiers masked; `POST /operator/candidates/{id}/decide` links (a merge
  of the two persons, the older surviving), holds the pair apart, or defers
  it to a day, refused with `409` when the candidate was decided or a record
  moved since the versions it names. Each decision is one steward action
  with its reason and one BALP record, and a not-a-match pair stays out of
  the queue until a record's demographics change.

### Changed

- `ihe-iti` 0.0.53 takes `ihe-atna = "=0.2.10"` and `nl-generic-functions`
  0.0.29 takes `ferrohealth-smart = "=0.7.0"`, the family's newest pins, and
  the server runs on both; a product that takes `ihe-iti` moves to
  `ihe-atna = "=0.2.10"` with it, and one that takes `nl-generic-functions`
  with `nuts-auth` to `ferrohealth-smart = "=0.7.0"` (#225).
- The dashboard's auto-link rate counts only the records the scorer
  linked alone in the last 24 hours, where it counted every record whose
  patient held another record, a deterministic link included (#112).
- The operator console draws with FerroUI 0.4.0 (#215). The top bar's
  search still submits to the search page, which lists every match in the
  page; whether it answers under the field as you type waits on what a
  search typed that way records in the audit trail (#214).
- The HL7 v2 face takes `ferrobridge-hl7v2` 0.1.143 without its v2-to-FHIR
  mapper, so the server no longer links `fhirconnect`, `ferrobridge-term` or
  the openEHR crates. Its ITI-8, ITI-9 and ITI-21 audit records name the
  sending system's own network address, where they named the listener's;
  ITI-8's `ADT_A01` for A04, A05 and A08 is selected by the crate
  (`structure_declared`), and table 0357's `204` is the crate's
  `ErrorCode` (#213).
- `ihe-iti` 0.0.52 takes `ihe-atna = "=0.2.7"` and `fhir-types` 0.1.128 or
  later, and `nl-generic-functions` 0.0.28 takes `ferrohealth-smart =
  "=0.6.0"`, the family's newest pins, so a product on those lines (FerroEHR)
  resolves both crates beside its own pins. A product that takes `ihe-iti`
  moves to `ihe-atna = "=0.2.7"` with it, and one that takes
  `nl-generic-functions` with `nuts-auth` to `ferrohealth-smart = "=0.6.0"`
  (#211).
- The changelog structure guard refuses a blank line between two bullets of
  an `[Unreleased]` list, which would split the list in the release notes,
  and has a self-test that CI runs; released sections keep their form
  (#208).

## [0.0.4] - 2026-10-25

### Added

- The HL7 v2 face (#83): one MLLP Release 1 listener on `[hl7v2] listen`
  over FerroBRIDGE's `ferrobridge-hl7v2` and `hl7v2-types`, pinned exactly,
  with the frame ceiling, the idle and frame timeouts, the MSH-18 character
  sets, the senders of `[[hl7v2.senders]]` (a message from another is
  answered `AR`), a receipt per feed message so a message sent again is
  acknowledged with its first code and not applied twice, the
  `hl7v2_listener` readiness indicator and the drain on `SIGTERM` (#85).
  ITI-8 ADT^A01, A04, A05 and A08 add or revise a patient and ADT^A40 merges
  two, through the feed transaction ITI-104 goes through, so a v2 feed and a
  FHIR feed of the same patient write the same version and join one person
  (#86). ITI-9 QBP^Q23 answers RSP^K23 from the cross-reference ITI-83 reads,
  with the six cases of ITI TF-2 §3.9.4.2.2.6 (#87). ITI-21 QBP^Q22 answers
  RSP^K22 from the search ITI-78 runs, with the continuation protocol over a
  pointer that lives ten minutes and QCN^J01 (#88). Every message writes the
  Manager's or the Supplier's audit record before its answer leaves.
  `[hl7v2.namespaces]` names a domain's HL7 namespace id, and a sender with
  no `domain` may query and not feed. The usage report counts the face's
  messages in the `hl7v2` group with `hl7v2_ae` and `hl7v2_ar`.
- The Helm chart, `deploy/helm/ferropix` (#100): the server's Deployment
  with its startup, readiness and liveness probes on the health family, the
  HTTP Service and, with the HL7 v2 face on, the MLLP Service, the operator
  console's Deployment and Service, the PostgreSQL URL, the sealing key and
  the console's client secret as Secrets mounted as files, a NetworkPolicy,
  a PodDisruptionBudget and the usage report stating `helm`. Every
  container holds the Restricted Pod Security Standard with a read-only
  root. `deploy/helm/validate.sh` (CI's `helm-chart` job) lints, renders and
  holds it to the Kubernetes schemas with `kubeconform`, and
  `deploy/helm/kind-check.sh` installs it on a kind cluster.
- The operator API's sources and configuration (#120, #121).
  `GET /operator/sources` lists every system allowed to feed (each FHIR
  client an issuer lists, each Basic user of the development profile and
  each `[[hl7v2.senders]]` entry) with its channel, its admission, the
  domains that name it and its last activity, and
  `GET /operator/sources/{id}` one source with its last 20 messages, never
  a value. `GET /operator/configuration` shows the matching configuration in
  file mode, each setting with where its value came from: the file, the
  environment, the default, or built in. FerroPIX keeps no configuration
  store, so both are read-only and changed in the file.
- The operator console's pages drawn from the operator API (#89): the
  dashboard with its stat cards, the queue depth and feed charts, the
  listeners and the oldest pairs (#92); search by identifier and by
  demographics with graded results, the top bar's field read by the shape
  of what was typed (#93); the patient record with its identifiers, records
  side by side, history and pseudonyms, and the audited reveal (#94); the
  identifier domains with the administrator's editor, drawn only when the
  provider granted the token `[pix] admin_scope` (#95); the audit trail
  with posted filters and the CSV export (#96); the sources and the
  configuration in file mode (#120, #121). A refused call shows the
  server's issue in place.
- The console's browser journeys over the filled screens (#98): the WCAG 2.2
  AA battery runs over every screen drawn from synthetic operator API
  documents as well as over its refused state, in both themes and at
  320 px; `/` focuses the top bar's search, `j` and `k` walk the results
  and Enter opens the person; a dialog closed with Escape gives the focus
  back to its button. The book's console page shows every page in the light
  theme with its dark capture, taken behind `FERROPIX_SCREENSHOTS` at 1440
  and 390 px, and a guard fails when a route has no capture or the captures
  name another release.

### Changed

- `nl-generic-functions` 0.0.27 takes `ferrohealth-smart = "=0.5.0"` and
  drops its private copies of the RFC 8414 issuer checks the Nuts grant
  makes: the canonical issuer text, the issuer comparison, the endpoint on
  the issuer's origin and the refusal of JSON that repeats a name now come
  from the crate's `metadata` module. The grant keeps its own refusal of an
  endpoint with userinfo or a fragment. A product that takes
  `nl-generic-functions` moves to `ferrohealth-smart = "=0.5.0"` with it
  (#198).
- `[hl7v2]` refuses a `default_charset` the decoder does not read and two
  senders of one domain at load (ITI TF-2 §3.8.4.1.3: one Patient Identity
  Source per domain) (#85).
- The operator console moves to FerroUI 0.3.7, whose setting rows mark a
  value the environment set or nothing set.
- The changelog guard passes a pull request that adds a bullet to the
  newest `## [X.Y.Z]` section while no `vX.Y.Z` tag exists, so a fix that
  lands between the release pull request and the tag records itself in the
  notes the tag publishes, without the `no-changelog` label (#193).
- `ihe-atna` moves to 0.2.6, the FerroAUDIT release whose forwarder closes
  a syslog connection with `close_notify` before it reconnects and adds
  `Forwarder::stop`, so a product that pins 0.2.6 resolves `ihe-iti` beside
  it. FerroPIX's server delivers its audit records over the FHIR Feed and
  opens no syslog connection, so nothing else changes (#194, `ihe-iti`
  0.0.50).
- `SECURITY.md` states the response times every product of the Ferro family
  states: an acknowledgement within about 5 business days in place of seven
  days, an initial assessment within about 10 business days, both best
  effort, and a fixed release published within 7 days of the confirmed
  assessment for a Critical vulnerability, 30 days for High, 90 days for
  Medium and with the next release for Low.

### Fixed

- `ihe-iti`'s FHIR JSON body reader refuses a body that has no FHIR XML form
  at all as it refuses one whose XML form reads back changed, so the
  narrative the fuzzer found is still refused under `fhir-types` 0.1.128,
  whose XML writer now refuses that narrative instead of writing it changed
  (PIXm 3.1.0 §2:3.104.4.1.2; `ihe-iti` 0.0.51).

## [0.0.3] - 2026-10-24

### Added

- The span export of `[telemetry] otlp_endpoint` (#143): `serve` sends one
  `request` span per request over OTLP/gRPC, with the method, the matched
  route template and the status and nothing that names a patient, a caller
  or a query.

- The operator API's reveal and domain writes (#90).
  `POST /operator/persons/{id}/reveal` unmasks one identifier, carried
  identifier or pseudonym the person holds, with a required reason: a
  `reveal` steward action naming the person, the record and the domain, and
  a BALP Privacy Disclosure record with the person as subject and the reason
  as a detail, are written in one transaction before the value is answered
  once, `no-store`, shown 15 seconds by default and never more than 30.
  Behind the administrator scope, `POST /operator/domains` adds a local or
  authoritative domain whose Source an issuer lists, and
  `PATCH /operator/domains/{id}` renames one, gives it another Source or
  retires it for good, each a `domain-create` or `domain-update` steward
  action with its BALP record; the guard takes the new Source the moment
  the write commits. The migration `0014_steward_subjects` adds the
  identifier and pseudonymisation domain a steward action names, and the
  grants move to `0015`. The trail and its export carry both columns.
- The operator API the console reads (#90, `ferropix_server::operator`),
  under `{base}/operator` behind `[operator] enabled` and the steward or
  administrator scope the permission table names, with its documents in
  `ferropix-operator-api`. `GET /operator/overview` answers the dashboard;
  `POST /operator/search/identifier` finds the persons one identifier is
  cross-referenced to by its HMAC, a carried authoritative identifier
  included, and `POST /operator/search/demographics` runs the scorer over
  the blocking keys, each paged (20 by default, at most 50);
  `GET /operator/persons/{id}` answers the person with its identifiers per
  domain masked, its source records, its history (at most 200 entries) and
  its pseudonyms masked; `GET /operator/domains` and
  `GET /operator/domains/{id}` the identifier domains with their record
  counts and last 20 feeds; `GET /operator/matching` the `[matching]`
  section in effect with every field's weights; `GET /operator/actions` a
  page of the steward trail filtered by actor, kind, person and time, and
  `POST /operator/actions/export` the same as CSV, at most 10,000 rows.
  Every lookup that carries an identifier is a `POST`, every answer is
  `no-store`, and no refusal quotes the request. A person view writes a
  `view` steward action and a BALP Patient Read record, a search one BALP
  Patient Query record per person found or a Query record, and an export an
  `export` action and an Export record, each stored before the answer. The
  console's client reads the dashboard typed and walks every document field
  by field, so a renamed field fails its build.
- The operator console's image and release lane (#99).
  `docker/console/Dockerfile` puts the static console binary and its site
  bundle on the same distroless base, compiling nothing: user `65532`, port
  `3000`, the bundle under `/site`, and a `HEALTHCHECK` on
  `ferropix-console healthcheck`. A `v*` tag now builds, attests and
  attaches the console's musl binaries and site bundle and pushes
  `ghcr.io/ferrohealth/ferropix-console` for both platforms with SLSA
  provenance and SPDX SBOMs (`release-console.yml`), checked with
  `gh attestation verify`; the vulnerability record, the tag gate and the
  weekly scan cover it beside the server image. `compose.yaml` gains the
  `console` profile, signed in through the development issuer with the
  client secret as a file secret. CI builds the console image from a
  placeholder tree. The book's console page documents the image, its port
  and its verification.
- The PDQm Patient Demographics Supplier with the Match Operation Option
  (#70, #72, #73, `ferropix_server::pdqm`). ITI-78 answers
  `GET /fhir/Patient` and `POST /fhir/Patient/_search` alike with every
  parameter of PDQm 3.2.0 §2:3.78.4.1.2.1, AND and OR, `:exact`, the domain
  filter, and `searchset` paging by a cursor (`_count` 20 by default, at
  most 100), and `GET /fhir/Patient/{id}` reads one person. A string
  matches as a case- and accent-insensitive prefix, an `identifier` by the
  HMAC of its normalised value, so search opens no sealed value, and a
  `birthdate` with every FHIR prefix. Each `Patient` is the person, with
  its master identifier, the identifiers a PIX query answers for it and the
  demographics of an `authoritative` domain's record first. The six cases
  of §2:3.78.4.1.3 answer as PDQm names them, a merged person by
  `[pdqm] deprecated`. ITI-119 `POST /fhir/Patient/$match` scores the input
  with the scorer over the blocking keys, one entry per person most likely
  first with `search.score` and `match-grade` from the `[matching]`
  thresholds, `onlyCertainMatches`, `count`, and a `warning` entry for an
  input of fewer than three fields. Every search, read and match writes its
  PDQm Supplier BALP record, one per person answered, before the answer.
  The `CapabilityStatement` instantiates the PDQm Supplier statements with
  `read`, `search-type`, the search parameters and `$match`. The migration
  `0013_search` installs `unaccent` into `pix` with the functions the
  search reads, and the grants move to `0014`.
- The server image and the SLSA Build Level 3 release lanes (#74, #75,
  #76). `docker/Dockerfile` puts the static musl binary on distroless static
  pinned by digest, compiling nothing: user `65532`, ports `8080` and
  `2575`, `/var/lib/ferropix` with its `0700` audit spool owned by the
  runtime user, and a `HEALTHCHECK` on `ferropix healthcheck`. A `v*` tag
  now builds the binary per architecture with `cargo auditable`
  (`release-build.yml`), verifies those tarballs and pushes
  `ghcr.io/ferrohealth/ferropix` for `linux/amd64` and `linux/arm64`
  (`release-image.yml`), each with SLSA provenance and SPDX SBOMs a
  consumer checks with `gh attestation verify`; records every vulnerability
  finding of the image and the binaries joined with its OpenVEX judgement,
  refusing a release with an unjudged one (`scripts/checks/vex-coverage.sh`);
  and tags the image only after the HIGH and CRITICAL gate
  (`scan-and-tag.yml`). `image-scan.yml` scans the published image each
  week. `compose.yaml` runs the image beside PostgreSQL and a development
  OpenID Provider with file secrets, a read-only root, every capability
  dropped and ports on `127.0.0.1`; the quickstart configuration's issuer
  moved to that provider. CI lints the Dockerfile with hadolint and runs the
  quickstart to readiness on every change. `scripts/release/stage-dist.sh`
  stages a release's binaries for a local build. The book's Deployment page
  documents the image, its ports, its verification and the quickstart.
- The PIXm Manager (#66, #68, #52, #69). `$ihe-pix` (ITI-83) answers by
  `GET` and by `POST` of a `Parameters` body, the two forms alike, in FHIR
  JSON and XML, from `store::xref::lookup` through `ihe-iti`'s
  `pixm::server` reader and writer, with the five answers of PIXm 3.1.0
  §2:3.83.4.2.2. An identifier in an `authoritative` domain that no Source
  feeds, such as the BSN a hospital's `Patient` carries, is found and
  answered too, and one carried by records of two persons answers `409`
  `multiple-matches` (#167). ITI-104 adds, revises, resolves a duplicate
  and, with `[pixm] remove_patient`, removes through the feed transaction: `201` or
  `200` with an `information` issue and a `Location` naming the person,
  `403` for a client that is not the domain's Source, and `400` or `422`
  for a refused message. Each route passes the permission table and fills
  the audit place it took with its PIXm BALP record; an ITI-83 answer is
  withheld with `503` when its record cannot be stored. No query, body or
  identifier reaches a log line, a span or a refusal. `GET /fhir/metadata`
  serves the `CapabilityStatement` in JSON or XML, instantiating the PIXm
  Manager actor statement with `conditionalUpdate`, `conditionalDelete`
  only with the Remove Patient Option, and the `ihe-pix` operation;
  `_format` is honoured on every served route and an unsupported one
  answers `406`. `fhir::status` is the one table of every outcome the face
  answers. The book's new page "The PIXm Manager" says what it accepts.
- The conformance gate (#162, `scripts/checks/conformance.sh`): corpus
  tests in `ihe-iti` read and write every example of the vendored PIXm
  3.1.0, PDQm 3.2.0 and PMIR 1.6.0 packages, and check each audit example
  against the record `ihe-iti` writes. Each corpus ratchets against its pass
  list under `conformance/`, which names every failing example with its
  reason, and renders a shields.io endpoint badge under
  `conformance/badges/`. Today: PIXm 12 of 13, PDQm 10 of 11, PMIR 7 of 7,
  audit records 7 of 13 (the six Manager and Supplier records are the
  server's). CI runs the gate under `--check` in `conclusion`.
- The README opens on the family's badge row: CI, CodeQL, OpenSSF
  Scorecard, the SonarCloud quality gate and coverage, the licence, the
  latest release, the documentation, the crates.io and docs.rs badges of
  `ihe-iti` and `nl-generic-functions`, and the four conformance badges.
- The server's feed transaction (#60, `ferropix_server::feed`): an ITI-104
  add or revise, resolve duplicate or remove, as `ihe-iti` reads it, is one
  PostgreSQL transaction. The record is locked by `(domain, hmac)` or
  inserted and takes a version whose demographics hold no identifier; every
  identifier the `Patient` carries in a known domain is its own row, found
  by its HMAC and sealed in a sensitive domain, after its domain's rule
  normalised it (a BSN to nine digits passing the eleven-proof). Records
  that carry one `authoritative` identifier are joined into the oldest of
  their persons unless the birth year or a stated gender differs, which
  records a candidate instead; a `local` value never links across domains.
  Every record sharing a blocking key is scored and a pair graded
  `possible` or better becomes an open candidate, linked alone only with
  `auto_link = true` (#61). The advisory locks on identifiers, then the
  records, then the persons, each in key order, let two feeds that join the
  same persons both commit as one person. A resolved duplicate merges the
  persons with `kind = source` and a PIX query of the subsumed identifier
  answers the survivor's set (`store::xref`); a removal answers not found
  and keeps the versions. Every system action is a `steward_action` row,
  and `feed::record` writes the PIXm Feed Manager BALP record after the
  commit. The migration `0012_feed` adds `carried_identifier` and the
  blocking columns, the grants move to `0013`, and `db reseal` rewrites the
  carried identifiers too. `ferropix matching estimate` prints each field's
  `u` from the store's value frequencies.
- The installation report to FerroPULSE (#153). `ferropix serve` sends one
  `start` report (at most one per ten minutes) and one `daily` report on
  FerroPULSE's report envelope v2 with the product `ferropix`: the instance
  id kept under `usage_report.state_dir`, the version, the commit, the
  deployment kind `usage_report.deployment` states, the host size as ranges,
  the profile, the services switched on, the identifier domains as a range,
  the readiness of the store and the audit spool, and, once a day, latency
  per route group and the count of `4xx` answers from the request log. It
  never carries an identifier, a domain's system or name, a host name or a
  request path. It is on by default and announced at every start;
  `usage_report.enabled = false`, an unset `state_dir` or a CI environment
  (`GITHUB_ACTIONS`, `CI`) keeps it off. Every report is validated against
  the schema `scripts/vendor/ferropulse-schemas.sh` vendors from the pin in
  `docs/VERSIONS.md`, and `scripts/checks/usage-report-off.sh` holds every
  launcher of the server in a test lane to the switch.
- The server's probabilistic scorer (#61, `ferropix_server::matching`): a
  Fellegi-Sunter weight per field from the `[matching]` `m` and `u` (each
  field's default documented on the book's new Matching page), the
  comparators of each field (Jaro-Winkler on names, exact with half credit
  on birth dates, the four-character prefix on postal codes, the token
  overlap of addresses, telephone numbers on their last nine digits), a
  score in `[0, 1]` by the logistic of the total against a fixed midpoint
  of 10 bits, the grades `certain`, `probable`, `possible` and
  `certainly-not` against the thresholds, the blocking keys, and the
  evidence of every field with its values masked. The scorer reads no
  store; the feed records its candidates with #60.
- The server's BALP audit trail through `ihe-atna` (#63). `serve` opens the
  ITI-20 spool under `audit.spool_dir` and refuses to start on a directory
  open to other users, unwritable or holding a foreign file, and sends the
  records to `audit.url` over the FHIR Feed: a delivered record is removed,
  a refused one quarantined. Every audited route takes its record's place
  in the spool before it runs, so a full spool refuses the request with
  `503` and a `transient` issue. The records of ITI-83 and ITI-104 (the
  PIXm Query and Feed Manager audit profiles), ITI-78 and ITI-119 (the
  PDQm Query and Match Supplier profiles) and of a steward's view or
  decision are built from the token's caller, with the patient as the
  subject and a search's raw request base64 in `entity.query`, one record
  per person found. Readiness gains the `audit_spool` indicator, and the
  dependency report names the repository with its last outcome. The PIXm
  and PDQm packages now vendor the Manager and Supplier audit profiles and
  examples.
- The server's health family and request log (#64). `GET {base}/health/readiness`
  runs a registry of indicators, each bounded to two seconds, and answers
  `503` with a readiness document naming each one that is down; the
  indicators land with the subsystems they check (the store, the audit
  spool, the MLLP listener, the feed sender). `ferropix healthcheck` exits 1
  on that `503`. `GET {base}/operator/dependencies` answers the same report
  with the upstreams' last outcomes behind the steward scope. One request
  log line per request under the target `ferropix_server::request` records
  the request id, the method, the matched route template, the status, the
  latency, the caller and the domain a feed wrote to, and never the path as
  sent, a query, a body or a header value, so a BSN sent by `GET` to
  `$ihe-pix` stays out of the log. `ferropix-operator-api` is the new crate
  of the documents the server writes and the console reads. The usage
  report moves to #153, which waits on FerroPULSE taking the `ferropix`
  product.
- The operator console's browser journeys (#98), behind `FERROPIX_JOURNEYS`
  and run by CI's `journeys` job in headless Chrome for Testing 155.0.8059.79
  (pinned in `docs/VERSIONS.md`, installed locally by
  `scripts/release/journey-tools.sh`): sign-in and sign-out through the test
  OpenID Provider, the preferences round-tripping through their cookies, and
  the WCAG 2.2 AA battery over every screen's refused state in both themes,
  with a self-test that a wrong theme fails it. The console marks `<html>`
  `data-hydrated` once its islands run, which every wait waits for.
- The console's pseudo-locale (#97): a language cookie naming `qps` draws
  every console and library word accented and two fifths longer. Your
  preferences never offers it; the pseudo-locale journey walks every screen
  in it and fails on a word that skipped the catalog or a page that scrolls
  sideways at 1440 or 390 px.
- Authorization of the FerroPIX server through `ferrohealth-smart` (#62):
  `serve` reads the RFC 8414 metadata and key set of every
  `[[auth.issuer]]` at start, and every route of `{base}/fhir` and
  `{base}/operator` has a row in one permission table. A Consumer needs
  `system/Patient.rs`, a Patient Identity Source `system/Patient.cud` with
  its token's `client_id` equal to the domain's `source_client_id` and
  listed by the issuer that signed it, a PMIR subscriber
  `system/Subscription.cruds`, and the operator API `auth.steward_scope`
  or, for its domain writes, `auth.admin_scope`; each IHE transaction also
  admits its IUA scope (`ITI-83`, `ITI-104`, `ITI-78`, `ITI-119`). A
  missing token answers `401` and a missing scope `403`, each an
  `OperationOutcome` with a `security` issue, and a Source changing another
  domain `403` with a `forbidden` issue; no refusal names a claim, the
  token or a request value. `GET {base}/fhir/metadata` and
  `{base}/fhir/.well-known/smart-configuration` name the token endpoint and
  the scopes. The transaction routes answer `501` until their faces land.
  Basic users now need the `[dev]` table beside `profile = "development"`.
- The ITI TF-2 texts of the HL7 v2 transactions ITI-8, ITI-9, ITI-10,
  ITI-21 and ITI-22 (#84), pinned by checksum in `docs/VERSIONS.md` and
  fetched by `scripts/vendor/ihe-iti-tf.sh` into the local cache, never
  committed, because each page reproduces HL7 tables whose rights HL7
  reserves. The IHE citation guard checks a citation of them against the
  cached pages, and the book's conformance page says so.
- `ferropix-server`, the FerroPIX server crate with its binary `ferropix`
  (#58): `serve`, `config check`, `healthcheck` and `db migrate`. The
  configuration tree of
  `docs/architecture.md` §3 loads from one TOML file named by `--config` or
  `FERROPIX_CONFIG`, with `FERROPIX__<SECTION>__<KEY>` overrides, and every
  table refuses an unknown key. A secret is a `Secret` or `SecretUrl` that
  renders `***` (a URL with its user information and query replaced), read
  from its key or its `_file` sibling; `profile = "production"`, the
  default, takes the `_file` form only and refuses the `[dev]` table, Basic
  users and plain `http` bases off loopback. A `[[domain]]` seed whose
  `source_client_id` no `[[auth.issuer]]` lists in its `clients` is refused,
  as is a system seeded twice. `serve` runs `{base}/health` and
  `{base}/health/readiness` behind the request id, the panic catch, the
  request timeout, the body ceiling and the bounded drain on `SIGTERM`.
  `app/ferropix-server/quickstart.toml` is the smallest production
  configuration, and the book's
  [Configuration](https://ferropix.eu/docs/operate/configuration.html) page
  lists every key, held by a test.
- The cross-reference store of `ferropix-server` (#59): schema `pix` in
  PostgreSQL 18, built from a migration set embedded in the binary, with
  every relation of `docs/architecture.md` §4.2 and the temporal link
  constraint that keeps a source record in one person at any instant.
  `ferropix db migrate` and `serve` (unless `[db] migrate = false`) apply
  the pending migrations, check the sealing key and insert each
  `[[domain]]` the store lacks; `serve` first refuses a role that can read
  any schema beside `pix`, and its guard admits as Sources the domains the
  store holds after the seed; the readiness route reports the store as the
  `database` indicator. An identifier in a sensitive domain is sealed
  with AES-256-GCM and found by its HMAC-SHA256 in one index probe, so a
  dump shows no identifier. `db.data_key_file` now holds the base64 of 32
  random bytes, and a start under another key is refused. `ferropix db
  reseal --old-key-file <PATH>` moves every identifier column to the
  configured key in resumable batches. No identifier or name reaches a log
  line, a `Debug` rendering or an error of the store.
- `ihe-iti` 0.0.45 adds the server sides of PIXm and PDQm, typed and with
  no store and no HTTP server, so FerroPIX and FerroFED can each put them on
  their own stack. `pixm-server` is the PIX Manager (#67): `$ihe-pix` read
  from the `GET` query or the posted `Parameters` into one request, with the
  `OperationOutcome` of a second `sourceIdentifier`, a token without a
  system and an unknown parameter, the `Parameters` answer and the three
  failures of ITI-83 written, and the ITI-104 conditional update and delete
  on `Patient?identifier=` read, held to the PDQm Patient profile, the
  condition's identifier and the `replaced-by` link. `pdqm-server` is the
  Patient Demographics Supplier (#71): every ITI-78 search parameter read
  with `:exact`, AND, OR and the domain filter, the parameters it drops
  reported and left out of the `self` link, the `searchset` Bundle with its
  `total` and paging links written, the `$match` input read as `Parameters`
  or a bare `Patient`, and the Match Output Bundle written with each
  entry's `search.score` and `match-grade`. Both read and write FHIR JSON
  and FHIR XML (`ihe_iti::server::format::Format`). `TargetIdentifier::new`
  and `PatientReference::new` of `ihe_iti::pixm::identifier` are public, for
  the Manager's answer. The crate's README gains its PMIR section (#54).
- `ferropix-console`, FerroPIX's first operator console (#119), built new on
  FerroUI 0.3.6 (`ferrohealth-ui = "=0.3.6"`, with its `split` feature for
  the `--split` site build, #127, #131, #137, #139) in its FerroPIX brand as part
  of the family console rollout (FerroHEALTH/FerroUI#161): a Leptos islands
  app the server renders whole, with every island FerroUI's and every page
  working without its WebAssembly. It has the OpenID Connect sign-in
  (authorization code with PKCE) and the server-side session behind one
  `__Host-` cookie with refresh and sign-out, the `FERROPIX_CONSOLE__`
  configuration with `_file` secrets, the nonce Content-Security-Policy and
  the other browser security headers, Your preferences on FerroUI's three
  tabs with the reveal duration and hide on leave, About with the server's
  `CapabilityStatement`, search by an identifier masked as typed with
  FerroUI's hold-to-show eye, and every page of the reviewed design (dashboard,
  review queue and compare, search, patient with merge and unmerge, sources,
  identifier domains, pseudonymisation domains, configuration, audit trail).
  The FerroPIX server and its operator API are not built yet (#57, #90), so
  each page that reads them draws the design's refused state: the server
  refused the connection, did not answer, refused the console, or serves no
  operator API yet. The planned name `ferropix-viewer` is `ferropix-console`
  throughout; nothing was published under the old name. The book gains
  [The operator console](https://ferropix.eu/docs/operate/console.html).
- `docs/architecture.md`, the design of record for the server and the
  operator console: the process and its configuration, the PostgreSQL
  cross-reference store with its history and transaction boundaries, the
  matching in three tiers with the steward in the middle, the PIXm, PDQm
  and PMIR faces and the HL7 v2 listener, pseudonyms, authorization and
  audit, the two images released at SLSA Build Level 3, the CI lanes, and
  the console's information architecture, screens, wireframes and FerroUI
  component inventory. `CLAUDE.md` and the book name the console, the
  PostgreSQL store and the two images as planned, by milestone.
- The documentation site at <https://ferropix.eu/>: a landing page in the
  FerroHEALTH design with the FerroPIX brand, and the book under `/docs/`
  (what FerroPIX is and what is built or planned, getting started, the
  published crates with every feature, configuration, deployment, security
  and audit, operations, the specification pins, contributing and this
  changelog), built and link-checked on every pull request and deployed
  from `main` by the Docs workflow. The brand gains a favicon set and a mark
  for a dark ground (#45, #46, #47, #49).
- The guards that keep the book in step with the code, in CI's required
  `conclusion`: `book-guard.sh` refuses a change to a crate's source or
  features, the server or a deployment file that does not update the book
  (the `no-book` label is the escape), `docs-claims.sh` holds each crate's
  Features table to its `Cargo.toml`, refuses a typed crate version and a
  planned item without its tracker link, and `writing-style.sh` refuses an
  em dash, a banned word or AI attribution in the published prose. Each has
  a `--self-test` (#48).
- The release checks the family's Security changelog rules: every
  `### Security` entry names a GHSA advisory or an OpenVEX statement under
  `security/vex/`, and a Security section beside other changes opens with
  "Shipped with functional changes because:" and its reason (Regulation (EU)
  2024/2847 Annex I Part II(2), (4), (8)). CI checks `[Unreleased]`, and the
  release `plan` job the section it cuts, through `scripts/release/plan.sh`,
  which `scripts/release/preflight.sh` replays before the tag
  (`docs/release.md`). The release notes state the month the five years of
  security fixes end (Art 13(19)). The accepted `paste` advisory
  (RUSTSEC-2024-0436) is published as a generated OpenVEX statement,
  `security/vex/rust-advisories.openvex.json`, and `SECURITY.md` names the
  `info@cadasto.com` reporting route and the advisory each fixed
  vulnerability is published as (#123).

### Changed

- `ferropix-console` moves to FerroUI 0.3.3 (#127): the search page's
  identifier is FerroUI's masked input with the hold-to-show eye inside the
  field, which shows the typed identifier only while held and stays masked
  without WebAssembly; a refusal with no answer shows its summary alone as
  its title, the words "No answer:" read by assistive technology; and the
  site's `--split` build keeps the date picker in a chunk of its own through
  the library's `split` feature.
- `ferropix-console` moves to FerroUI 0.3.4 (#131): the Search entry of the
  navigation draws the design's `user-round-search` glyph in place of the
  magnifier.
- `ferropix-console` moves to FerroUI 0.3.5 (#137). The console draws no part
  0.3.5 changes, so its pages look and behave as before.
- `ferropix-console` moves to FerroUI 0.3.6 (#139). The console draws no
  activity chart, the one part whose interface 0.3.6 changes, so its pages
  look and behave as before.

- The repository builds with Rust 1.99.1 in place of 1.98.1, and the MSRV
  stays at 1.98: the FerroHEALTH family builds with the latest stable
  toolchain and declares the release before it as its MSRV. No published
  crate changes.
- `ihe-iti` 0.0.40 splits the `audit` feature in two: `balp`, the BALP
  `AuditEvent` of the PIXm, PDQm, mCSD and PMIR transactions on
  `ihe-atna/balp`, and `atna`, the ITI-55 audit message of `xcpd` on
  `ihe-atna/atna`, which compiles no FHIR model. A product that enabled
  `audit` enables `balp`, `atna` or both. Published between releases (#32).
- `ihe-iti` 0.0.41 takes `ihe-atna = "=0.2.1"` and drops its own copies of
  the record bound, the URL redaction and the FHIR base join: they are
  `ihe-atna`'s `balp::recording`, `redact` and `fhir_base` (FerroHEALTH/FerroAUDIT#8,
  #9, #61), taken through `ihe-atna`'s `recording` and `redact` features, so
  a profile without `balp` or `atna` takes no audit stack. **API breaks:**
  `ihe_iti::recording` is gone (use `ihe_atna::balp::recording`, whose `Late`
  is made with `Late::new()`); the `EventKind` constants of the audit modules
  are functions, since `ihe-atna` 0.2's `EventKind` holds a `Vec`
  (`pixm::audit::query_consumer()`, `pdqm::audit::query_consumer()` and
  `match_consumer()`, `mcsd::audit::query()` and `updates()`,
  `pmir::audit::feed_kind()`, `subscription_create()`, `subscription_read()`,
  `subscription_delete()` and `subscription_search()`). A product that
  implements `ihe_atna::balp::AuditRecorder` for `ihe-iti`'s clients moves
  to `ihe-atna = "=0.2.1"` with it (#35).
- `nl-generic-functions` 0.0.26 takes `ferrohealth-smart = "=0.4.0"`, so a
  product resolves one copy of it. The three checks the Nuts grant adds to
  the RFC 8414 issuer rule (the exact canonical issuer text, every endpoint
  on the issuer's origin, and a refusal of JSON that repeats a name) stay
  private in `nuts_auth`, as 0.4.0 does not carry them (#36).
- `ihe-iti` 0.0.42 takes `ihe-atna = "=0.2.2"`, which changes only the
  declared MSRV, raising it to 1.98; a product that takes `ihe-iti` moves to `ihe-atna
  =0.2.2` with it (#39).
- `ihe-iti` 0.0.43 takes `ihe-atna = "=0.2.3"`, the only supported release;
  0.0.42 was not published (#41).
- `ihe-iti` 0.0.44 takes `ihe-atna = "=0.2.4"`, the only supported release
  (#43).

### Fixed

- A PIXm feed body in FHIR JSON whose narrative is not well-formed XHTML,
  so that its FHIR XML form reads back changed, is refused as having no
  XML form; the server accepted it and would have answered with a
  different Patient in XML (#190, `ihe-iti` 0.0.49).
- `ihe-atna` moves to 0.2.5, the FerroAUDIT release that fixes a syslog
  frame lost before a dropped connection. FerroPIX delivers its audit
  records to a FHIR repository over HTTP and opens no syslog connection,
  so no `Connection::close` call is missing (#191).

- The PIXm ITI-83 reader refuses an empty `_format` with a 400, where it
  accepted one its `Parameters` form cannot carry (#185, `ihe-iti` 0.0.48).

- The PIXm client percent-encodes a space in its ITI-83 query as `%20`
  (RFC 3986 §2.1), where it wrote `+`, which a Manager reading the query
  as RFC 3986 takes as a literal plus (#164, `ihe-iti` 0.0.47).

- `ihe-iti` 0.0.46 fixes three request readers the new fuzz lane caught
  (#79). The ITI-83 `GET` reader refuses with a `400` and a `value` issue a
  query value no FHIR `string` holds (a vertical tab or a form feed), which
  it accepted although the same request posted as `Parameters` was refused.
  A FHIR JSON body whose XML form does not read back, such as a Patient
  whose narrative `div` is no XHTML, is refused by every body reader with
  the new `BodyError::NoXmlForm`, so a Manager or a Supplier never stores a
  resource it could not answer with in XML. The `self` link of an ITI-78
  search writes a space as `%20`, so following it reads the same search:
  it wrote the form encoding's `+`, which a URL query reads as itself.
  `QueryError::NotAString` is the new variant of the first refusal. The
  fuzz lane (`.github/workflows/fuzz.yml`, the `fuzz/` targets) runs cargo
  fuzz weekly over the ITI-83, ITI-104, ITI-78 and ITI-119 readers and the
  format parsers, on the nightly `docs/VERSIONS.md` pins.

## [0.0.2] - 2026-10-20

The move from FerroFED (FerroHEALTH/FerroFED#367): `ihe-iti` 0.0.39 and
`nl-generic-functions` 0.0.25 are published from FerroPIX, each copied with
its history and with the corpora it reads re-vendored at FerroFED's pins.
FerroFED pins both by exact version from crates.io.

### Added

- `ihe-iti` 0.0.39, moved from FerroFED with its history: the IHE PIXm,
  PDQm, PMIR, mCSD and XCPD clients and the IUA authorizer, a feature each.
  The `atna` and `balp` features are gone: the audit trail is the `ihe-atna`
  crate of FerroAUDIT. The audit record each profile defines for its own
  transactions stays here behind the new `audit` feature, on `ihe-atna`
  `=0.1.0`. A product changes `ihe_iti::user` to `ihe_atna::user`,
  `ihe_iti::balp` and `ihe_iti::atna` to `ihe_atna::balp` and
  `ihe_atna::atna`, and the features `balp` and `atna` to `audit` (#25).
- `nl-generic-functions` 0.0.25, moved from FerroFED with its history: NVI
  localization, the Mitz closed authorization question, LRZa addressing and
  the Nuts access token request, a feature each. `nuts-auth` no longer
  depends on `oauth-server-metadata`, which is retired: it takes the RFC
  8414 issuer rule and metadata location from `ferrohealth-smart` `=0.3.1`.
  A plain `http` issuer is now accepted on a loopback host only (#26).
- The IHE citation guard, `scripts/checks/ihe-citations.sh`, and the corpora
  its audit citations read at FerroFED's pins: the BALP package and
  narrative pages and the ITI-20 page with the RESTful ATNA supplement
  (#25).

- The corpora `ihe-iti` and `nl-generic-functions` read, vendored under
  `docs/specs/` by FerroFED's scripts at FerroFED's pins and byte-identical
  to FerroFED's copies: the IHE PIXm, PDQm, PMIR and mCSD packages and
  narrative pages, the ITI Technical Framework pages, the IUA supplement,
  the Swiss pins of PIXm, PDQm and IUA, the Netherlands Generic Functions IG
  source, the Mitz documents (cache only), the Nuts RFCs, the IETF OAuth
  RFCs, the W3C DID and VC texts and DIF Presentation Exchange, each with
  its `scripts/vendor/*.sh`, its `PROVENANCE.md` and its row in
  `docs/VERSIONS.md` (#24).

### Changed

- The minimum supported Rust version is 1.98, the version `ihe-atna`
  requires (#25).
- Two version lines, the model FerroBRIDGE uses: the product version is the
  workspace version and the release tag, and each published crate keeps its
  own version, which never adopts the product version. The crate-version
  guard holds both, and refuses a change to a crate's packaged content that
  does not bump it unless the pull request carries `no-crate-bump`. The
  release lane names each crate's files by the crate's own version (#23).

## [0.0.1] - 2026-10-20

The repository setup: the working discipline, the tracker helpers and the
guards, CI and the release lane, the workspace skeleton and the GitHub
settings. No crate is published in this release; the first crates arrive
with the move from FerroFED in 0.0.2.

### Added

- The tracker helpers under `scripts/gh/` (`fields.sh`, `rel.sh`,
  `labels.sh`, `watch-prs.sh`, `changelog-merge.sh`, and `project.sh`, which
  says FerroPIX has no roadmap board) and the guards under `scripts/checks/`
  (comment style, the pin matrix and licence headers, file length, `TODO`
  pointers, the crate version, the changelog and the contribution licence),
  each with a `--self-test` (#11).
- CI with the single required `conclusion` check, CodeQL, OpenSSF Scorecard,
  Dependabot, the release lane that refuses a tag whose milestone is not
  empty and closes it after the release, the crates.io lane through Trusted
  Publishing, and the pull request and issue templates (#12).
- `docs/VERSIONS.md`, the pin matrix the guards read (#11).
- The working discipline: `CLAUDE.md` with the scope the owner settled on
  2026-10-20, the rules, the `spec-researcher` and `implementer` agents, the
  `spec-lookup`, `next-task`, `phase-done` and `phase-status` skills, the
  hooks (the destructive-command hook with its self-test) and the memory
  (#13).
- The specification versions of every identity profile that moves from
  FerroFED in `docs/VERSIONS.md` (#13).
- `SUPPORT.md`, `GOVERNANCE.md` and `CODE_OF_CONDUCT.md`, and a README and
  CONTRIBUTING.md that name what FerroPIX is, how to build and test it and
  the specifications that govern it (#14).
- The owner's rule for moving the vendored corpora with the crates, in
  `.claude/rules/vendored-inputs.md` and the memory (#20).
- The Cargo workspace skeleton: the root manifest with the family lint set
  and the release profile, the pinned toolchain, and the cargo-deny, clippy
  and rustfmt configuration. The workspace has no member until the move from
  FerroFED; CI reads the manifest under the pinned toolchain meanwhile (#15).

### Changed

- `SECURITY.md` supports only the newest release, with the Cyber Resilience
  Act commitment to publish security fixes for at least five years after
  each release (#14).
