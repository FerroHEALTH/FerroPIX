<!-- SPDX-FileCopyrightText: Cadasto B.V. -->
<!-- SPDX-License-Identifier: BUSL-1.1 -->

# Matching

FerroPIX decides that two records are one patient in three tiers. An
identifier in an `authoritative` domain links two records on its own. The
probabilistic scorer on this page compares demographics and grades a pair.
A data steward decides the pairs the scorer is unsure of. No IHE profile
governs how a Manager cross-references: PIXm leaves it to the Manager, and
PDQm asks only that a match carry a score and a grade. The rules below are
FerroPIX's own; [How FerroPIX manages patient identity](../explanation/patient-identity.md)
places them in the whole model.

A Source's feed runs the first two tiers in its own transaction, whether it
arrives as ITI-104 ([The PIXm Manager](../integrate/pixm-manager.md)) or as
ITI-8 ([The HL7 v2 face](../integrate/hl7v2-face.md)). The PDQm Supplier answers
ITI-119 `$match` with the scorer's score and grade
([The PDQm Supplier](../integrate/pdqm-supplier.md)), and the pairs that
wait for a steward are the review queue of the
[steward's guide](steward-guide.md).

## When a feed arrives

Each ITI-104 message is one database transaction:

- **Add or revise.** The record of the identifier is created or gets a new
  version. FerroPIX then looks for every other record whose current version
  carries one of the same identifiers in an `authoritative` domain, such as
  the BSN. A record that shares the number and states the same family name,
  first given name and full birth date is one patient with this one, so the
  record joins the patient that survives (a master identity first, then the one
  created first) and any other is merged into it. [A shared number
  alone](#a-shared-number) joins nobody. Nor does one over a birth year or a
  stated administrative gender that differs, or over two different numbers where
  a person has one.
  Such a [hard conflict](#hard-conflicts) links nothing: the pair becomes a
  candidate for review, with the conflict in its evidence. A value in a `local`
  domain never links across domains, even when two domains share it. Two
  master identities are never merged by matching: they become a candidate
  with the `master_identities` conflict, and only their Source merges them.
- **Scoring.** The new version is scored against every record in another
  patient that shares a blocking key with it. A pair graded `possible` or
  better becomes an open candidate, or refreshes the open candidate of the
  pair. With `auto_link = true`, a `certain` pair merges the two patients
  instead, unless a hard conflict stands between them or the two records state
  too little alike ([Automatic linking](#automatic-linking)).
- **Resolve duplicate.** When the Source says that one of its identifiers
  is replaced by another, the subsumed record stops answering for itself: a
  PIX query of it answers the survivor's identifiers, its patient is merged
  into the survivor's, the survivor takes the numbers the subsumed record
  carried, such as a BSN, and the cross-referencing runs again over the
  survivor. A survivor FerroPIX does not hold is refused.
- **Remove.** The identifier is answered as not found from then on, and the
  versions it had stay for the audit trail.

Every link, merge, candidate and removal is recorded as an action in the
audit trail the operator console reads. Two feeds that join the same
patients at the same moment both commit and end as one patient.

## A shared number

A number two records share in an `authoritative` domain joins them only when one
name of each states the same family name and the same first given name, both
state the same full birth date, and they do not state different genders. Accents
and capitals aside, the values have to be equal. This holds in every
`authoritative` domain and has no setting.

A number is not enough by itself. FerroPIX takes any number a source sends, and
the same one is typed for many patients when theirs is not known, such as
`000000000`. FerroPIX keeps no list of such numbers. A pair that shares a number
and states another name or birth date, or too little to tell, waits in the review
queue with the `number_alone` conflict.

Once more than five patients hold one number, it says nothing about any of them. The
children under five of one birth date and one family name count as one there.
FerroPIX then links nobody on it, puts no new pair in the queue for it, and does
not count it as another number than a patient's real one. The overview shows the
number once, with how many patients hold it
([A number with too many holders](steward-guide.md#a-number-with-too-many-holders)).
Within an hour after its sources corrected it and at most five hold it, it counts
again.

FerroPIX up to v0.0.70 joined such a pair unless the birth year or the stated
gender differed. An upgrade leaves those patients as they are. This lists them,
and writes nothing:

```sh
ferropix matching unconfirmed
```

Each line holds a person's id, how many records it has, the merge to undo, and the reasons
it is listed:

| Reason | What the records of the person show |
|---|---|
| `birth_order` | two children of one birth |
| `two_numbers` | two numbers of one identifier domain, for a child under five when the second record came |
| `unnamed` | two newborns without a name of their own, and nothing that says they are one; or a child under five joined only by a name its source calls old |
| `birth_order_unsaid`, `gender_unread` | a birth order or a sex that cannot be read, and no name that tells |
| `number_alone` | one number, and not one name and birth date |
| `name_alone` | a birth order or a sex that cannot be read, and only the name to go by |

A source that always sends a birth order nobody can read puts many patients under
`name_alone`. Look at the other reasons first.

FerroPIX up to v0.0.73 did not compare the birth order, so the list also holds
each person a number or a score joined with the records of two children of one
birth in it. Up to v0.0.74 a birth order or a sex that could not be read counted
as none, and records that said nothing of a birth were joined, so such persons are listed too. An
HL7 v2 source has to send that patient again first, because an earlier version did not
keep that there was a value. It shows no name and no number. A listed person may well be one patient, such as
one who took another name, so a steward looks at each:

- **A merge is named:** undo it when the records are of two patients
  ([Undo a merge](steward-guide.md#undo-a-merge)). The source and every PMIR
  subscriber are told, as they are of any merge undone.
- **The merge is `-`:** the record joined the person as it arrived, so there is no
  merge to undo. Take that record out of the person
  ([Take one record out](steward-guide.md#take-one-record-out)).

## What a steward keeps apart

FerroPIX joins no two patients again that a steward took apart: by undoing a
merge, by calling a pair two patients, or by taking a record out of a person. The
number, the name and the birth date may agree all the same. That is the case only
a person can judge.

Such a pair waits in the review queue with the `kept_apart` conflict, so a steward
can still link it. A pair called two patients is asked again only once one of the
two records changes. The decision also stands when a source merges one of the two
into another number of its own. A source's own merge joins them too, since the source states
that they are one.

## Hard conflicts

A hard conflict keeps two patients from becoming one, whatever else agrees:

- **Two numbers where a person has one.** The two patients hold different
  values in one `authoritative` domain whose `identifier_type` gives a person
  one: `NI`, `SS`, `JHN` or `HI`, such as two BSNs. FerroPIX compares the
  values of every current record of both patients. No feed joins them, and a
  steward's link and merge is refused too
  ([`identifier-conflict`](problems.md#identifier-conflict)). A passport
  (`PPN`), a health card, an insurance, a facility or a regional number is no
  conflict, since one person may hold several.
- **Another birth year or another gender**, when both records state one. No
  feed joins them, and a steward decides.
- **Two children of one birth.** Until a child is named, a hospital writes a
  stand-in such as "Baby girl", and two girls of one birth can then agree on
  the name, the birth date, the gender, the address and a number typed for want of
  their own. Their birth order tells them apart (`Patient.multipleBirth[x]`,
  PID-24 and PID-25 in HL7 v2). Two orders that differ are a conflict, and so is
  a single birth beside a multiple one. Such a pair is graded at most `possible`,
  also in ITI-119, and waits in the review queue with the `birth_order` conflict.
- **One of a multiple birth, and not said which.** When one record says that the
  patient is one of twins and the other does not say which child it is about, it may
  be the record of either. FerroPIX links the two by itself only when both state the
  same order. Until then the pair is graded at most `probable`, also in ITI-119, and
  waits in the review queue with the `birth_order_unsaid` conflict. ITI-119
  compares your order with every record of a person, so one record that states it is
  enough. A name is not, because twins may share a first given name. So a grown twin whom
  one hospital marks and another does not waits for a steward too.
- **Two newborns without a name of their own.** Most hospitals never say that a birth was
  a multiple one, and some send "no" for every patient. So two records of one birth date
  wait, with the `unnamed` conflict, when [no name tells the children
  apart](#when-the-name-tells-the-children-apart). ITI-119 grades such a match at most
  `probable`. A feed that shares a number still joins them when both state the same birth
  order, or when one record carries the other's own number, as a laboratory sends the
  hospital's number of the child. See [How a newborn does not
  wait](#how-a-newborn-does-not-wait).
  **None of this waits when every source sends the hospital's number of the child.** Ask
  whoever arranges the interfaces of the midwife and the laboratory for it first. Without it,
  2,000 births a year that three sources report can give up to 4,000 decisions, about 16
  on each working day. That is a reckoning and not a measurement. A source that first
  speaks of the child after 180 days waits too; it no longer ends the wait of the others.
  A third record that fits two such children joins neither of them, unless it carries the
  own number of one, also when each is sent again. When the two are one child, link them,
  and link the third as well. When they are two, say so for that pair, and link the third to
  the child it is about. **A name the hospital replaced counts as well.** When it calls one twin
  Emma and a late record still says "Baby", that record waits for you beside the twin who is
  "Baby" too, also when that twin died, and whether or not the hospital keeps "Baby" as an old name of
  Emma: FerroPIX has the earlier versions of her record, and of a record the hospital merged into it. This holds
  for a child under five, or a pair that waits since then. Emma need not carry the number any more: it also
  waits when she got her own number in its place, or her record was removed, before the late record came.
  When no pair leads to her, the page says that there is another child. A number that too many patients hold
  does not lead to a child who no longer carries it.

  **It also waits when one twin was removed, or got a number of their own, while still called "Baby",** and when
  the birth date of one was corrected and the late record states the old one. FerroPIX takes that twin for
  another child when one source had the two side by side under the number at one time, when you said "not a match",
  or when the source of that twin stated a multiple birth. When both twins left the number that way, the first
  late record stands alone and the next one waits beside it. A single child who was removed and then
  registered again was never there twice, so the late record joins. But any birth order the source ever stated
  asks you, also a 1 or one it corrected since. **Merge a double registration, do not remove it or make it
  inactive.** Such a record looks like a twin who left, and each further late source then asks you.

  **Four cases are not caught,** and the late record then joins the other child. Emma was never "Baby" in
  FerroPIX. Or the first twin had left the number in FerroPIX, still called "Baby", before the second came, as
  in a history that is loaded patient by patient. Or each twin was known to another source only, one left the
  number while still called "Baby" or got another birth date, and neither you nor a source said that there
  are two. Or the record of Emma was
  [erased](what-is-kept.md): FerroPIX keeps nothing of her then, so it cannot know that she was there.

  With `auto_link` on, a score alone can still join the late record when they share no number. Link the late
  record to the child it is about.
- **An open question stays open.** While a pair waits because no name tells two children apart, no message
  joins either record to anybody by a name, the number of the mother, the order of the birth or a score: not when the
  other twin gets another number or is removed, and not when a message says another name in between. Your answer
  ends it. So does a message with the hospital's own number of one child and a name of that child: the source then says
  whose the record is, it joins that child, and the pair with the other closes by itself (`withdraw-pair`, `own number`).
- **A corrected number.** A laboratory that sent the hospital's number of one child, and
  now sends that of the twin in its place, takes its record to the twin. The first child keeps
  every other record, and the two stay two. The trail names it "Record moved by a corrected
  number". **Any other number of that domain takes the record out of its patient as well**, also a
  typing error, or a new hospital number that is sent before the hospital merges the two. It
  holds for a child under five, and for a patient whose name changed in the same message. The record then
  waits beside its patient, the pair is in the queue, and the results are on two patients until
  the source sends the right number again, which joins them at once. An adult of the
  same name leaves only when [no number joins the record to its patient any more](#when-a-corrected-record-of-an-adult-leaves).
  The record stays, and the pair waits, when a steward linked it, or when a steward or a source merged it
  with a record that is still in the patient. Was the record whose number it carried already beside it at
  that merge? Then the merge does not hold it, and neither does a pseudonym that was given back.
- **A young child with two numbers of one source.** One hospital that gives two numbers may
  mean two children. Until the fifth birthday two patients wait, with the `two_numbers`
  conflict, when each holds a number of one identifier domain that the other does not. A pair that waits
  then goes on waiting after that birthday, until a steward decides or a source says that the two are one. A
  number both hold as well says nothing: it may be the mother's. A third record that fits
  both joins neither, unless it carries a number that one of the two alone holds. An
  older child or an adult who was registered twice, and of whom no pair waits, still becomes one patient by a shared
  number in an `authoritative` domain. The age is FerroPIX's own choice.
- **A birth order or a sex that cannot be read.** It is not the same as none. A
  record whose source sent a birth order FerroPIX cannot read joins no other by
  itself, with the `birth_order_unsaid` conflict. One whose sex cannot be read
  joins no record that states a sex, with the `gender_unread` conflict: the two may
  be a boy and a girl of one birth. Such a pair is graded at most `probable`. It holds
  only where [no name tells the children apart](#when-the-name-tells-the-children-apart).
  The source is told each time. A value that can be read ends it, and so does the
  statement that the source knows none: `""` in HL7 v2, and in FHIR the element left out
  or with the `data-absent-reason` `unknown`. An empty HL7 v2 field ends nothing,
  because it changes nothing. The page of an identifier domain in the console counts the
  records of that source with such a value (**Not readable**).
- **Two master identities**, which only their Source merges.

### When a corrected record of an adult leaves

One message of the source changes the number of another source that put the record into its
patient, and no record of that patient shares a number with it any more. The record then leaves and is
matched as one that is new. A typing error does the same: the source's own number then opens a
patient without the earlier results, until the source sends the right number again, which joins
them at once. The pseudonym stays with the first patient, and a steward is asked
[whose it is](steward-guide.md#whose-results).

The record **stays** in these cases, and the other patient's data stays visible with it:

- **Another record of the patient names it,** by any number of its own source. The laboratory's record
  carries the hospital's own number, so a mistyped national number does not part the hospital's record from
  the results. This holds for a child too. When the mistyped number is another patient's, the pair of the two
  waits for a steward. The record leaves only when it
  [is the other patient by now](#when-a-record-is-rewritten-to-another-patient).
- **Only a national number that both records state is corrected,** and neither carries the own number of
  the other.
- **The correction comes in two messages, the hospital's number first** and the national number
  second. In the other order it leaves. It also leaves when it then
  [is the other patient](#when-a-record-is-rewritten-to-another-patient).
- **The wrong numbers are left out first,** and the new ones come in a later message.
- **A steward said that the message is of that patient,** or one of the merges and links above
  holds it.

When two records state different national numbers, the person is under
[Persons with two numbers](steward-guide.md#persons-with-two-numbers).
Look there every day. Otherwise nobody is told. When
the record is of somebody else, use **Take out** on the page of the person.

### When a record is rewritten to another patient

A hospital can find that its number H-1 is of Bea and not of Ada, and rewrite the record: the name, the
birth date and the national number. What the record states now decides, in one message or one by one, and also after
a steward answered [**One patient**](steward-guide.md#same-patient). It leaves Ada for Bea, a child or an adult, when:

- it carries the own number of a record of Bea, such as the registry's, and agrees with that record on the
  family name, the first given name, the full birth date and the sex;
- it shares no number with the records that stay with Ada, and agrees with none of them in that way.

**The records that name H-1 by its own number go along,** such as the laboratory's. The pseudonym
stays with Ada, and a steward is asked [whose it is](steward-guide.md#whose-results).

**Nobody moves, and the pair waits for a steward,** when one of the records that would go shares a number with one
that stays, such as a laboratory's record that carries Ada's national number too. Every record of a
laboratory that sends both numbers is in this case, and a steward
[takes the records out](steward-guide.md#compare-and-decide). One that still states Ada's number cannot be
linked to Bea: its source sends the right number first, and until then it stands alone. The same holds when a
steward linked one of them, or when a steward or a source merged them with those that stay. A record that
others name also stays when it agrees with Ada, with both or with neither: that is how a typing error looks.

**A chart that is overwritten looks the same.** When a clerk writes Bea over Ada's record piece by piece, the
record and the results that name it go to Bea, although the older results are Ada's. FerroPIX
cannot tell this from a repair. The question about the pseudonym is the sign: compare with the papers before
you answer it.

No specification governs this: it is FerroPIX's own choice.

### How a newborn does not wait

**Connect a laboratory or a practice with the hospital's number of the child in its
messages**: in PID-3 beside its own, in FHIR as an `identifier`. That number says which child
the record is about, twin or not, so the records join at once. Nothing else releases a single
child, because FerroPIX does not know the hospital of birth, and twins of a hospital that
sends nothing leave the same records as one child who was moved.

**A maternity ward avoids every question with one thing:** the hospital's own number of the
child, never the mother's, on each registration and on each result.

Without that number each newborn is work for a steward, and each further source adds to it.
Three sources that each register every child and send neither the number nor an order come to
two decisions for each child: at most 20,000 a year in a region with 10,000 births. That is
reckoned, not measured, and it is the upper bound: a source that sends the number adds none.

**Send the birth order only for a multiple birth, and never a fixed `1` for every child.**
Order 1 beside order 1 is one child to FerroPIX, so two twins who both say 1 become one
patient. Only a PID-25 `1` beside a PID-24 `N` is read as no multiple birth.

| The child | HL7 v2 | FHIR | What it does |
|---|---|---|---|
| The second of twins | PID-24 `Y`, PID-25 `2` | `multipleBirthInteger` 2 | joins a record that states the same order |
| One of twins, order not known | PID-24 `Y`, PID-25 empty | `multipleBirthBoolean` true | waits for a steward |
| A single child | PID-24 `N`, PID-25 empty | `multipleBirthBoolean` false | is told apart from a second twin; a newborn still waits without the hospital's number |
| Not known | both empty | the element left out | a newborn waits without the hospital's number |

**When a hospital registers a child again under a new number**, the two wait until the
hospital sends the merge (HL7 v2 `A40`, or ITI-104 with a `replaced-by` link), or the old
number beside the new one in the next message. Either makes them one at once. After
a merge the pair stays in the review queue, with the word that a source removed one of the
records, and there is nothing left to link. The fifth
birthday alone does not: FerroPIX looks again only when a message about the child comes.

**While a pair waits**, FerroPIX holds two patients, and no answer says that there is another
record:

| An application asks | Answer | What to do |
|---|---|---|
| ITI-83 with the number of one source | `200` with the numbers of that patient alone | do not read it as every record of the child |
| ITI-83 with the number both carry | `409`, `multiple-matches` | show that the patient is not settled, and ask with the source's own number |
| ITI-119 with `onlyCertainMatches` | `200` without an entry, as for a child nobody knows | ask again without it before you call the child unknown |
| ITI-119 without it | both patients, `probable` at most | let a person choose |

### When the name tells the children apart

Twins who are named seldom share a first given name. So a birth order or a sex that
cannot be read keeps two records apart only while they may show a stand-in for a name, and
two records that say nothing of the birth wait only then. Two records of one family name, one first given name and one full birth date are
of one child when at least one of them bears that name as the patient's own:

- it is the first given name the record leads with, not an alias or an older name;
- the source does not call it temporary (`HumanName.use` `temp`; in HL7 v2 the name type
  PID-5.7 `TEMP` or `NAV`, which the HL7 v2-to-FHIR table map gives as `temp`);
- FerroPIX first heard of the patient under that number of the source more than 180 days
  after the birth. That number is FerroPIX's own choice: a birth may be registered weeks
  later, and twins born early move to another hospital late. A record that began earlier
  may still show the stand-in years later.

FerroPIX keeps no list of words such as "Baby", since each country has its own. Two
different second given names settle nothing, because some twins share the first. So until the
fifth birthday two records wait, with the `unnamed` conflict, when they share the first given
name and the second ones differ, such as "Maria Ada" and "Maria Eva". Such a pair
goes on waiting after that birthday too. The same holds for a name the source keeps as an
older one (`HumanName.use` `old`; in HL7 v2 the name type PID-5.7 `NOUSE` or `BAD`): a record that says "Baby girl" may be of the twin of a
child who was "Baby girl" and is Emma now. A name
never outweighs what a source does say: two birth orders that differ, or a child known to
be one of several beside a record that does not state the same order.

There are two limits. When you load the records of older children, FerroPIX first hears of
each one then, so it takes a stand-in that was never replaced for a name. "Baby girl" twice
looks the same as "Emma" twice, and holding both would ask about every young child of the
load. And a first twin who is registered under the mother's number looks the same as a child whose
laboratory sends the right number. Look at such
records in your source before you load them:

- children of one family name and birth date who share a national number;
- children whose given name is a stand-in, such as the word your maternity ward uses;
- children who were registered under the number of their mother. FerroPIX takes that number
  for the child's own, so a laboratory that sends it for a twin names the first child.

Correct them in the source first. After the load run `ferropix matching unconfirmed`.

### When a number changes

When a Source corrects a number, it sends the new one, and the old one either
no longer or marked as retired: `Identifier.use` is `old`, or
`Identifier.period.end` has passed (in HL7 v2, the expiration date CX-8 of
PID-3). A retired number in an `authoritative` domain links nothing, conflicts
with nothing and is not answered by ITI-83. A number that is sent with an end
in the future stops by itself: from that moment that record is no longer found by
it. **Another source that states the same number without an end keeps it alive.** The
number then goes on finding the first patient, and once the next holder is known too,
ITI-83 answers `409`. So let every source that sends the number send its end. The records
a number joined before stay one patient. Before v0.0.76 the end was not kept, so have
your sources send the patients again whose numbers have one.

A number whose period begins later is kept and finds nobody until then, and its Source
gets no warning. So one message in December can state the old insurance number until 31
December and the new one from 1 January. A number that is renewed can stand in it twice,
once for each period, and finds the patient all the time. From its first moment on the number
finds the patient, in ITI-83, ITI-9, ITI-78 and ITI-21, however many numbers begin at that
moment. It joins no two patients by itself: when another patient has the
number too, ITI-83 answers `409`, and the next message of either is matched on it. A
merge gives no number that begins later to the surviving patient, and its Source is told.

Whether two patients have different numbers is asked of the numbers they have at that moment:
in ITI-119, when a feed or a steward joins two patients, and in the list of patients with two
numbers. A number that is over contradicts nobody.

**After a change of many numbers, such as at New Year, some things follow later.** FerroPIX
writes the change to the patients' records one patient at a time, at most 128 in a row, and
sends waiting messages in between. Feeds and queries go on meanwhile. How long it takes
grows with the number of patients and with how slowly the subscribers answer. Until a
patient's record is written:

- subscribers and ITI-10 consumers have no message of the change yet;
- a message of another source with the new number is not matched on it, so that patient can
  be there twice until the next message of either.

### A date without a time zone

A last or a first valid day sent as a date is a day somewhere. **Name that place once, in
the settings of the domain:** `time_zone = "Europe/Amsterdam"` in `[[domain]]`, or
`PATCH /operator/domains/{id}` for a domain that exists. The old number then stops and the
new one starts at midnight there, in summer and in winter time. FerroPIX reads the date in
the first of these it has:

| Known | The number stops or starts |
|---|---|
| `period.end` or `period.start` with a time and a zone | at that moment |
| the time zone of the domain | at midnight in that zone |
| the time zone in MSH-7, such as `20261215093000+0100` | the old number an hour after midnight at that offset and the new one an hour before it, since the clocks may change between the message and the day |
| none of these, as with every date over FHIR | the last day ends when it has ended everywhere, at 12:00 UTC on the day after; the first day begins when it begins anywhere, at 10:00 UTC on the day before |

Without a zone nobody can say for 26 hours which number is valid, and with the one in MSH-7
for 2 hours. FerroPIX lets both find the patient, so nobody is lost at New Year. In those
hours:

- a number that passed to another patient FerroPIX knows answers `409` in ITI-83, and
  ITI-78 returns both patients. The `409` names the moment from which to ask again when the
  source of the next patient states a
  [first day after the last one](../integrate/pixm-manager.md#a-number-that-passes-to-another-patient).
  It names none when one source sends over HL7 v2 with an offset in MSH-7 and the other a date
  without a zone;
- a number that passed to a patient FerroPIX does **not** know yet still finds its former
  holder. This is the reason to name the time zone;
- when the domain gives a person one number, such as a BSN, the patient holds two. ITI-119
  grades them `possible`, a first message of another source with one of the numbers waits
  for a steward, and the list of patients with two numbers shows them.

### The number a record is fed under

A Source can feed a patient under a number of an `authoritative` domain itself. When that
number ends, it finds the patient no more, and its Source gets a warning when it states an
end that has come. The record stays: the patient is found by name and by their other
numbers, and ITI-78 shows the number with its `period` and `use` `old`.

**The last day that was sent stands until a later message states another period.** Over HL7 v2
the later message is the one with the later EVN-2: an older one changes nothing of the period, and
its answer has a warning. A `PUT` of ITI-104 says no time, and neither does a message without
EVN-2, so there the message that arrives last counts. When it states the first day and no last day,
it takes the last day away, and its answer has a warning. That is expected when the source does so
on purpose; if the number does end, send the last day again. When it states another last day, that
one counts, and the answer has a warning that names the day it replaced. Send that day again if it
was right.

**A new period that has still to begin does not end the old one.** A source can state the new period
alone, such as the card from 1 January, while FerroPIX holds the last day of the old card. The
patient then keeps the number until that last day, and has it again from the new first day. On the
days between the two nobody has it, and it passes to no other patient: a message that does not agree
with the patient is refused, and a query by the number finds nobody, also when a record of another
patient lists it. A message without days changes neither period. When FerroPIX holds no last day, the
number finds the patient before the new first day too. The new period counts from its first day, also
when it ends before the old one. Was the patient merged or removed meanwhile? Then the new period
waits on: the number finds the surviving patient, or the patient once they are sent again.

**A period that is over ends at once.** When the message lists the number twice, with
a period that is over (or `use` `old` in ITI-104) and with the one still to begin, the patient does not
have it until the new first day.

**A number a record lists beside its own waits in the same way,** such as the insurance number of a
patient the hospital feeds under its own number. When a message lists it with the new period alone,
the patient keeps it until the last day held, and has it again from the new first day. On the days
between the two a query by the number still finds another patient whose record lists it. A number the
message does not list leaves the record at once, and so does its next period. So list it in every
message.

**When the last day taken back was over already,** the message can be an old one and the number the
next patient's. From then on a message that states no first day and does not agree with the patient on family
name, first given name, full birth date and sex waits for a steward
([Same patient?](steward-guide.md#same-patient)), also after a marriage. An earlier message of that
patient, with a name or birth date they had before, is theirs. A merge needs two patients who agree.

**The period before the one held changes nothing,** whatever its EVN-2: the last day of an old card, sent
again after the new period, is before the first day held. The new period stands, the patient is found
by the number, and the answer has a warning. A number that was sent with a wrong first day ends in two
messages: the right first day alone, and then the last day.

**A last day that arrives late over HL7 v2 counts,** also after a newer message without days, which
says nothing of the period. One case is left: the period held came without a time, over ITI-104 or
without EVN-2. FerroPIX then does not know which of the two is the later one. It keeps the one it
holds, and the answer has a warning: send the last day again with a new EVN-2.

Two patients can then have had one number, and a message names the number alone. **When a
message does not say which of the two it means, FerroPIX writes over nobody and tells the
Source.** Once a number may be over, the family name, the first given name, the birth date
and the sex in the message are compared with those of the patient who has it:

- they agree: it is the same patient. With a new period the number finds them again.
  Without a period the last day sent before stands, and the Source gets a warning once it
  is over: an old message that is sent again leaves the period out as well;
- they differ, and the message states the period again that was sent before: it is the same
  patient, as when the expiry date of a card is sent on after it. A last day alone says so only
  for a number that nobody else had and that was never removed, and not beside a new period;
- they differ otherwise, or the message states too little to tell: it begins a new patient, and
  nothing of the former one is changed. The two always wait in the review queue, with the
  `number_passed_on` conflict, and the Source gets a warning.

**So a patient can be there twice** whose name, sex or birth date changed while the number
was renewed: after a marriage, as a transgender patient, after a corrected birth date, or as
a newborn who got a name. Their history stays with the former record, and a confidentiality
code sent for it is not on the new one, until a steward joins the two. A hospital keeps one
patient from the start in either of these ways:

- **list the number twice in one message**, with the period it had, as it was sent before,
  and with its new one: two entries in `Patient.identifier`, or two repetitions in PID-3.
  The period it had needs its first day: a last day alone can be that of a whole insurer, and
  the message then begins a second patient. This holds for every single change. A new given name together with
  another birth date is refused, because a whole insurer can share one period and a mistyped number has it too;
- after a marriage, send the former name beside the new one, each with the given name: a
  second `Patient.name`, or a second repetition of PID-5;
- send the renewed number first with the name, birth date and sex as they were, and the
  change in a second message.

After the number passed to another patient, or was removed once, these messages under it are
read as follows:

| The message | What FerroPIX does |
|---|---|
| agrees with the patient who has the number now | it is of that patient |
| states the period it was stored with for a former holder, with its first day | it is of that former holder: this is how you send a late correction or a death |
| states the last day alone that a former holder was stored with | it is of that former holder when it agrees with them and not with the patient who has the number now. Refused when it agrees with neither |
| states a last day alone that both were stored with, and agrees with the patient who has the number now alone | it is of that patient. Refused when a former holder was stored with the same name, birth date and sex before: it is then a late message about them |
| agrees with a former holder and states a period of now | refused: the patient who has it now is not written over |
| states the period held of the patient who has it now, with its first day | it is of the patient who has it now: this is how you send a correction. Refused when it agrees with something a former holder was stored with before: it is then a late message about them. Without a full birth date the name decides: refused when a former holder had it and the present one has another |
| is older than the message that stated the period held, and states the same first day (HL7 v2 alone, by EVN-2) | it is of the patient who has it now, also with a former name, and it changes nothing that is newer. Refused when a former holder was stored with what it states |
| states another period of now | refused: a former holder can have sent it before their number ended, and it can be the next patient's |
| would change the given name and the birth date of the patient it is of | refused |
| states none of these, and nothing in it differs from the patient who has the number now | [a data steward says whose it is](steward-guide.md#whose-number-is-this) |
| states none of these, and differs from that patient | refused |
| removes the number | refused once another patient had it; a number that was only removed before can be removed again |

#### A message that is refused

The answer is `422` in ITI-104 and `AE` in HL7 v2. Nothing is stored, and the text says which
of these it is. The period is `Patient.identifier.period`, or CX-7 and CX-8 in PID-3.

| Refused | What to send |
|---|---|
| a patient without a period, with a last day alone, or with a period that fits neither patient | For the patient who has the number now: first the patient unchanged, with a period that includes today and states the first day, then the change of that same person with that same period. For a former one: the period you sent for them before, with the same dates, and no other. For the next patient: first the one who has the number now, unchanged with the last day, then the next one |
| a patient with another given name and another birth date than the patient who has or had the number, or a name for a nameless child with another sex | The same patient: first the new name with the birth date and the sex as they were, then the rest in a second message. Mistyped: the right number. Passed on: first the patient who has it, unchanged with the last day, then the next holder once that day is over. Registered under the wrong person: see below |
| the message that a patient died, when the living patient who has the number has another given name, birth date or national number: one of the three is enough | The same patient: first the correction, then the death in a second message. Mistyped: the right number. Passed on: as in the row above |
| a former patient, with a period that includes today, while another patient has the number | First the other patient, with the last day of the number. Then this one, who begins a new patient that a steward joins with the former record |
| a patient who differs from the one who has the number, both with a first day, and not the same one | The same patient: first as they were with the new first day, then the change. Another patient: first the one who has it, with the last day, then this one |
| the next holder before their first day | First the patient who has the number now, with their last day. Then the next holder, on their first day or later |
| a removal (ITI-104 only) | The patient, with the last day of the number |
| a merge into or out of a number that may be over, had another holder, was removed once or had its last day taken back, of two records that differ in name, birth date or sex | The patient under the surviving number, then the merge again. Or let a steward join the two: then the merge is not needed |

- **Without periods FerroPIX cannot tell a next holder from a correction,** nor after a
  restore from a backup that does not hold the last day. Send each number with its first and
  last day.
- **The last day of the present patient comes first.** Without it FerroPIX does not know that
  the number ends, and reads the next holder as a correction of the patient who has it. It
  refuses the message only when no given name is the same and the birth dates differ. **A next
  holder who shares the first given name or the birth date, or whose message leaves one of them out,
  still takes the place of the patient before them.** Twins share the birth date, and a parent
  and a child can share the name. The sex is not compared here: many next holders have the
  same one.
- **Two birth dates differ in what both state.** `1950` and `1950-11-30` do not, nor do
  `1950-11` and `1950-11-30`.
- **A name given for want of one is no given name:** one with the use `temp` or `anonymous`, or
  with an XPN-7 that the terminology server translates to one of them, as the published map does
  with `TEMP`, `NAV` and `MSK`. So "Baby girl" sent as `temp` can become "Mirabel" with a
  corrected birth date in one message, and both are told. That holds while the two birth dates
  are full and at most 7 days apart. Another sex is another child, also on the same birth date:
  the boy of a boy and a girl is refused under the number of his sister, and so is an adult.
  **Another child of the same sex and the same week is stored over the baby,** with a warning at
  the name that no steward sees: compare the two. While the patient stays nameless, another birth date is
  told. The other way about, "Mirabel"
  who becomes "Baby girl" with another birth date is refused. Without the use, FerroPIX reads
  "Baby girl" as the name of the child, and the two corrections need two messages.
- **A changed given name or birth year is always told, and so is another birth date with
  another given or family name,** with a warning, in every domain: at
  `Patient.name` or `Patient.birthDate`, or at PID-5 or PID-7. The message is stored. Let
  somebody compare it with the patient you meant: when it is another person, send the one who
  had the number again, and this one under their own number. The audit record of the message
  names the field that changed, and no value.
- **Registered under the wrong person, in ITI-104?** The correction changes the name and the
  birth date at once, so it is refused as well. Let a data steward confirm that they are two
  people. Then have the source remove the number and send the right patient under it. **Never
  remove it for the same patient whose name and birth date are both corrected,** such as a baby:
  send the two corrections in two messages, since a removal cuts the baby off from their
  history. Never remove it for the next holder either: send the last day of the one before. The other records of the wrong person stay with that person. A patient who does
  not agree with the one removed gets a record of their own, and from then on the number had
  two patients: a message or a removal of the wrong person that comes late is refused. To
  correct the right patient later, first send them as they are with the first day of the
  number, then the change with that same day. The wrong person sent again under the number gets
  their record back, and it too is corrected in these two messages from then on.
- **Registered under the wrong person, in HL7 v2?** There is no removal. Send the new name in
  one message and the new birth date in the next, right after each other. The links stand, so
  let a steward look at the patient afterwards, and take the record out when it is linked to
  records of the wrong person. Never do this for the next holder of a number: it writes over
  the one before.
- **A patient without a full birth date or a given name: send the first day of the number from the
  start.** Put it in the first message about them under the number, and in every one after that. That
  is the first message after a removal, or the first one of the next child. From then on the period
  says whose message it is, and their name and birth date can be corrected.
- **Without that first day, under a number that was removed once or had another holder before, such a
  message stores nothing by itself.** When all it says is what FerroPIX holds, it is taken, and it changes
  nothing. Another number or a confidentiality in it that is not held is not stored, and the answer has
  a warning that names it. When it says more, such as a first day, a name or a death, and nothing in it
  differs from the patient held, it waits for a data steward, who says
  [whose number it is](steward-guide.md#whose-number-is-this). Do not send it again: it is stored after
  the answer. A message that differs from the patient held is refused.
- **After a removal the unchanged message gets the record back,** when it says nothing that is not
  held and leaves out nothing that is. A message without the death or the sex begins a new record, and
  a data steward sees the two as a pair. A child under five gets a new record too, since two children
  of one birth can have no name yet. Once one of them had the number, a message without a name and a
  first day waits for a data steward.
- **A patient who died stays dead until a message says that they live.** An ITI-104 request about them
  without `Patient.deceased` keeps the death, also after a removal, and so does an HL7 v2 message after a
  removal. The answer has a warning. Do they live? Send `Patient.deceasedBoolean` `false`, or PID-30 `N`.
  After a removal, a message that differs in the name, the birth date or the sex is not about them and
  has no death.
- **A death that one source states is shown for the whole patient,** also while another source's record leads and
  says nothing of it, or says that the patient lives. It stays when that source removes its record or replaces it
  by another, and when its domain is retired. A record that a steward takes out of the patient takes its death along. An erased record leaves nothing
  behind, its death included
  ([A death that another source states](../integrate/pixm-manager.md#a-death-that-another-source-states)).
- **Send the patients of one number in the order of their periods,** the earliest first, such
  as at a first load. A former holder whom FerroPIX never knew is refused once the number is
  another patient's.
- **One refused message is no reason to stop.** It never passes unchanged. Let the interface
  put it aside and go on with the next patient
  ([HL7 v2](../integrate/hl7v2-face.md#when-a-message-is-refused), [ITI-104](../integrate/pixm-manager.md#feed-the-cross-reference-iti-104)).

The first patient ever fed under a number is found by it at once, also when its period
begins later. In a `local` domain the number is the key of the system's own record, and its end
changes nothing.

**A number of a `local` domain does not pass on to another patient.** A message that changes
two of these three at once waits for a data steward, who says whether both are one patient
([Same patient?](steward-guide.md#same-patient)):

- the first given name. "M." and "Mira" are the same, and so are "Mira" and "Mira Johanna". A second
  name or an initial behind the first says nothing: "Mira" and "Ilse M." are two. Initials written
  together count by the first one: "J.M." can be "Johannes Maria", and not "Pieter";
- the birth date;
- the number of an `authoritative` domain whose identifier type gives a person one, such as a
  national number. A message that states none changes none, and the next one is compared with the
  last number the source stated. A number many persons hold does not count.

**A death waits at one difference.** A message that says that the patient died, while the patient
who has the number lives in the index, waits when it states itself another first given name, birth
date or national number. A death on the wrong record ends the care of somebody who lives, and one
that waits is an invitation too many. The death of a patient who is the same in what the message
states is written at once, also with a marriage name, an added second name or no national number.
Under the number of an `authoritative` domain no message waits, so there such a death is refused,
and the answer says what to send. **Nobody in FerroPIX is told of a refused death,** so have somebody
read the refusals of the source each day. A system that repeats the death in every message cannot
send the correction without it: let somebody send the correction by hand
([#1443](https://github.com/FerroHEALTH/FerroPIX/issues/1443)).

**A death that "one patient" kept does not leave without a word.** The patient held had died, and
what waited left the death out or said that the patient lives. Its source knows nothing of the
answer and sends the same again. From then on:

| The source sends | The death |
|---|---|
| a message that says nothing of it, the same or another one | stays, and the rest of the message is stored |
| the message that waited and said that the patient lives, once more | stays. A new message id or sending time makes it no other message, another time of the event does |
| a new message that says that the patient lives (`deceasedBoolean` `false`, PID-30 `N`) | goes, or waits for a steward once when it is stored for a number of an `authoritative` domain |
| a message that says that the patient died | is the source's own from then on, and ends when a message says that the patient lives |

The same counts for each earlier message that waited and said so, also when a later one took its
place. Over ITI-104 a request has no time, so a source that says again that the patient lives, word
for word as the message that waited, is not heard, also when it is true this time. Undo the
answer, or have the source send it with another change. A source that fills PID-30 with `N` in every
message says so anew with each event, and under a national number asks again after each "the patient
died": have it leave PID-30 empty for who lives.

PIXm, PDQm and the feeds to subscribers show the death all the while. This counts for answers given
after the upgrade. No specification governs this: our own design.

Nothing of it is in the index until then. The answer is `AA` with a warning in HL7 v2 and `422` in
ITI-104, and it says that the message is kept. The source has two ways that do not wait:

- **the same patient:** send one change at a time, each in a message of its own. A corrected national
  number together with a corrected name is two changes. A death comes after the correction;
- **another patient:** send them under a number of their own.

A patient without a name of their own, sent with the use `temp` or `anonymous` or as `TEMP` in
XPN-7, gets a name and another birth date in one message, with a warning at each, when one of
these holds and the sex does not change:

- the two birth dates are at most 7 days apart, as with a newborn;
- none was held;
- the one held can be an estimate, a year alone or 1 January, and both are adults, as with an
  unknown patient of the emergency department. **Somebody who was really born on 1 January is
  treated the same.**

Every other such message waits. Without the use FerroPIX reads "Unknown" as a name.

**Two ordinary corrections wait as well,** because they look like a second patient:

- a newborn registered under the mother's national number, who gets a name and a number of their own
  in one message, when the first name was sent without the use `temp`;
- a desk that fetches the official data with the national number, when the name, the birth date or
  the number change together, as "Jan" to "Johannes" with another birth date.

**What still goes over the patient who has the number.** The rule asks for two
differences in one message, and for one at a death. These are written on that patient, with at
most a warning:

- twins, and a father and son with one given name, when the national number of either is not known
  or not stated;
- a person with one first given name and one birth date;
- a given name or a birth date that is missing on either side;
- another person whose first given name begins like the first: "M." and "Mira", "Jan" and "Janneke";
- another person whose changes come one at a time. When the birth date of a son came alone, it was
  taken as a correction, and his death is then written on his father;
- the death of a son with his father's first given name, when the message states no birth date and no
  national number;
- a master identity of ITI-93, a death included.

After "another patient" that person is refused by their first given name, their birth date or their
national number, each where it differs from the patient who has the number.

A master identity of ITI-93 is not asked: its manager can come to state another of its records. No
specification governs this: these limits are FerroPIX's own.

A Source's own `replaced-by`, A40 or ITI-93 merge otherwise joins two patients whatever
they hold.

## How a pair is scored

The scorer follows Fellegi and Sunter. For each field you configure two
probabilities: `m`, that the field agrees when the two records are one
patient, and `u`, that it agrees for two records picked at random. A field
that agrees adds `log2(m / u)` bits to the total, a field that differs adds
`log2((1 - m) / (1 - u))` (a negative number), a partial agreement adds half
the agreement weight, and a field missing on either side adds nothing.

The total maps to a score between 0 and 1:

```text
score = 1 / (1 + 2^(10 - total))
```

A total of 10 bits scores 0.5: the evidence for the pair has to outweigh
odds of one in 1,024 that two records sharing a blocking key are one
patient. The mapping is the same in every deployment, so a score means the
same thing everywhere.

## The fields and their defaults

| Field | `m` | `u` | Agree adds | Differ adds | How it compares |
|---|---|---|---|---|---|
| `family_name` | 0.95 | 0.01 | 6.57 | -4.31 | Jaro-Winkler over the folded name: 0.92 or more agrees, 0.85 to 0.92 agrees half |
| `given_names` | 0.90 | 0.02 | 5.49 | -3.29 | Jaro-Winkler over the first given name, or any given name equal; agreeing initials count half |
| `birth_date` | 0.97 | 0.003 | 8.34 | -5.05 | equal to the day; the day and month swapped, or one digit off, counts half; a date without a day is missing |
| `gender` | 0.98 | 0.5 | 0.97 | -4.64 | equal; `unknown` counts as missing |
| `postal_code` | 0.85 | 0.001 | 9.73 | -2.74 | equal; the first four characters equal counts half |
| `address` | 0.80 | 0.001 | 9.64 | -2.32 | the words of the lines and the city: agrees when the other address holds half the words of the shorter one |
| `telephone` | 0.60 | 0.0001 | 12.55 | -1.32 | the last nine digits, equal |
| `email` | 0.60 | 0.0001 | 12.55 | -1.32 | equal after trimming and lowercasing |
| `mothers_maiden_name` | 0.90 | 0.01 | 6.49 | -3.31 | Jaro-Winkler, 0.92 or more agrees |
| `local_identifier` | 0.50 | 0.00001 | 15.61 | -1.00 | the same value in a `local` domain both records carry an identifier of; evidence, never proof |

Names and addresses are folded before they are compared: accents removed,
lowercased, punctuation read as a space. Where a field holds several values
(several names, addresses or numbers), the best pair counts. Override a
field under `[matching.fields.<field>]` in the
[configuration](configuration.md#matching); each override must hold
`0 < u < m < 1`.

## Grades

| Grade | When | What happens |
|---|---|---|
| `certain` | the score is at or above `link_at` (0.95), and no birth order stands in the way ([Hard conflicts](#hard-conflicts)) | a candidate at the top of the queue; linked without a steward only as [Automatic linking](#automatic-linking) says |
| `probable` | at or above `review_at` (0.80) | a candidate in the review queue |
| `possible` | at or above `possible_at` (0.60) | a candidate, below the probable ones |
| `certainly-not` | below `possible_at` | not queued |

**A pair closes by itself** when the two records shared a national number, nothing else made them a
pair, and a message states another number of that domain in its place, such as the right number after a typing error or after
an import with its numbers shifted by a row. It leaves the queue, also when a steward deferred it, and
the trail names it (`withdraw-pair`). The same number sent again makes the pair again. These stay:

- a pair that the name and the birth date make as well, and one of two who may be children of one
  birth, unless a source states the own number of one, or whose number passed from one to the other;
- a pair a steward answered: **Not a match** holds as it did;
- a pair whose number a message only leaves out, which says nothing of whose it is. It also stays when a
  second message then states the right number, so correct a number in one message;
- a pair by a number that too many persons hold, and one whose number ended by its last day.

Pairs that were open before the upgrade close only when a later message replaces a number. No
specification governs this: our own design.

Change a threshold in `[matching]` and the grade of every later score moves
with it; no code changes.

ITI-119 `$match` answers each person with the best score of its records
against the `Patient` you send, as `search.score`, and its grade as the
`match-grade` extension, whose codes are the grades above (PDQm 3.2.0
§2:3.119.4.2.2.4). A person graded `certainly-not` is no match and is left
out of the answer.

## Automatic linking

`[matching] auto_link` is `false` by default, so a `certain` pair is a
candidate at the top of the review queue and a steward decides it. Turn it
on only once your own data shows the scorer has earned it: load your
records, run `ferropix matching estimate` (below), set the weights it
prints, and read the scores of the candidates your stewards link and hold
apart against `link_at`.

With `auto_link = true`, a `certain` pair links in the feed that scored it when
both hold:

- no [hard conflict](#hard-conflicts) stands between the two patients;
- one name of each record states the same family name and the same first given
  name, both records state the same full birth date, and they do not state
  different genders. Accents and capitals aside, the values have to be equal.

Every other `certain` pair goes to a steward. The score alone is not enough: a
family name with a birth date already grades `certain`, and so do twins at one
address. When such a pair links,
the younger patient merges into the older, and each record that moves gets
a link of kind `probabilistic` that keeps the score and the evidence the
pair was graded on. The merge is recorded as an `auto-link` action of the
Source's client and can be reverted like any other merge. To look through the
merges made this way, open **Merges** in the console and set **Kind** to
Probabilistic, or read `GET /operator/merges?kind=probabilistic`. The dashboard's
auto-link rate counts these links alone: the records created in the last 24
hours that the scorer linked, over all the records created in that time.

## Blocking

A pair is scored only when the two records share a blocking key, so a feed
scores the few records that could be the same patient and never the whole
table:

- `birth_year_family_phonetic`: the birth year and the Soundex code of the
  last word of the family name, so a prefix such as `van der` does not
  decide the block, narrowed by the birth month or the first letter of the
  first given name: two records share the key when they agree on the month
  or on that letter. A record without a full birth date or a given name
  shares the key with every record of its birth year and Soundex code;
- `postal_code_birth_date`: the postal code and the full birth date;
- `shared_identifier`: an identifier both records carry.

The narrowing reads and scores about a third of the records the birth year
and Soundex code alone would. It misses a true pair only when both the
birth month and the given name's first letter differ, the postal code and
birth date do not agree, and the two records share no identifier.

The store keeps the keys of each record's current version, so a
blocking read touches only the current records that carry the key. A record revised
many times costs a blocking read no more than a record fed once. A feed reads
the records of all its keys in one read, from that row alone: the store
keeps on the row the person each record is in, whether the record is active
and removed, and the identifiers its current version carries. The version
number of the other record is read only for a pair the feed queues. An
ITI-119 match reads its candidates from the same rows, which also keep each
record's identifier domain. A revision of unchanged demographics leaves every
open candidate it scores the same untouched, and only a pair it queues is
checked against the stewards' not-a-match decisions, through an index of
its own. Whether an open candidate already holds a pair's score is read from
an index alone.

Beside the keys, the store keeps the fields the scorer compares for each
record's current version, already normalised, so scoring a candidate reads
none of its stored demographics. When a new FerroPIX version changes the
normalisation, `ferropix db migrate` (and `serve`, unless
`db.migrate = false`) rewrites those fields and the keys for every record,
a thousand at a time, before the server takes traffic.

## Evidence

Every score keeps its evidence: one entry per field with the comparator,
the two values as compared, masked to their last three characters (at most
half the value), how the field agreed, the comparator's reading (such as the
Jaro-Winkler similarity) and the weight it added, plus the blocking key
that produced the pair. The operator console draws its score breakdown from
it. The store keeps the evidence in a compact binary form of its own, about
205 bytes a candidate. No log line and no error shows a compared value.

## Estimating `u`

`u` depends on your population: a common family name agrees by chance more
often than a rare one. Once the store holds your records, run

```text
ferropix matching estimate
```

It counts how often each value of each field occurs over the current
version of every record and prints, for each field that at least 100
records state, the `[matching.fields.<field>]` table that would set its
`u`, beside the `m` your configuration holds. Paste the tables you agree
with into your configuration. A field whose estimate reaches its `m` is
named in a comment and left out, since `[matching]` refuses it. The output
holds counts and probabilities, never a value.
