<!-- SPDX-FileCopyrightText: Cadasto B.V. -->
<!-- SPDX-License-Identifier: BUSL-1.1 -->

# The PIXm Manager

FerroPIX serves the IHE PIXm 3.1.0 Patient Identifier Cross-reference
Manager under `{base}/fhir`, in FHIR R4 JSON and XML: ITI-83 answers which
identifiers the cross-reference holds for a patient, and ITI-104 lets each
domain's Patient Identity Source feed it. `[pixm] enabled` switches both
on (the default) and `[pixm] remove_patient` adds the Remove Patient
Option ([Configuration](../operate/configuration.md)).

Every request needs an access token or, on a development surface, a Basic
user ([Security](../operate/security-and-audit.md)). A Consumer
holds `system/Patient.rs` or the IUA scope `ITI-83`; a Source holds
`system/Patient.cud` or `ITI-104`, is a machine with a client credentials
token, and must be its domain's `source_client_id`.

## Ask for a patient's identifiers (ITI-83)

The Manager accepts `$ihe-pix` in two forms that answer the same:

- `POST {base}/fhir/Patient/$ihe-pix` with a `Parameters` body carrying
  `sourceIdentifier` (one `system|value`) and any number of `targetSystem`,
  each a `valueString` (FHIR R4 Operations, "Executing an Operation"). The
  identifier stays out of the URL, so no browser history, proxy log or trace
  holds it. Use this form: it is what `ihe_iti::pixm::Invocation::Post`
  sends, and every FerroHEALTH client calls the Manager this way
  ([The published crates](../crates/index.md)).
- `GET {base}/fhir/Patient/$ihe-pix?sourceIdentifier=system|value{&targetSystem=…}`,
  the form PIXm prescribes (§2:3.83.4.1.2), for a Consumer built strictly
  to IHE. The identifier then sits in the query string; FerroPIX's request
  log never records a query, but a proxy in front of it might.

The answer is a `Parameters` resource with one `targetIdentifier` per
identifier the person holds in the domains asked for (every domain when no
`targetSystem` is given), leaving out the identifier asked about, and one
`targetId` naming `Patient/{id}`, the person (§2:3.83.4.2.2.1). The
identifiers are the records each Source fed and every identifier in an
`authoritative` domain that those records carry and no Source feeds, such
as the BSN on a hospital's `Patient`; you can ask by that BSN too. A
pseudonymisation domain is a `targetSystem` too: the answer carries the
person's pseudonym in it, minted on the first ask of the domain's consumer
and answered to that consumer alone ([Pseudonyms](pseudonyms.md)).

| Case | Answer |
|---|---|
| found | `200`, the `Parameters` |
| the identifier was subsumed by a resolved duplicate, or its person merged | `200`, the survivor's identifiers (§2:3.104.4.2.3) |
| the domain is known, the identifier is not, or was removed | `404`, `not-found`, "sourceIdentifier Patient Identifier not found" (§2:3.83.4.2.2.2) |
| the source domain is unknown or retired | `400`, `code-invalid`, "sourceIdentifier Assigning Authority not found" (§2:3.83.4.2.2.3) |
| a target domain is unknown or retired | `403`, `code-invalid`, "targetSystem not found" (§2:3.83.4.2.2.4) |
| a carried identifier sits in two persons the steward has not resolved | `409`, `multiple-matches` |
| a number passes from one patient to another in [the hours around its last day](#a-number-that-passes-to-another-patient) | `409`, `transient`, with `Retry-After` |
| a malformed request: no `sourceIdentifier`, two, no system, an unknown parameter | `400`, with the issue naming the fault |

The merged-identifier and `409` rows are FerroPIX's own policy: PIXm
leaves the merged case to the Manager (§2:3.83.4.2.2.5) and names no
conflict case.

### A number that passes to another patient

**Around the last day of a number, compare the name and the birth date of the patient you
get with yours.** When the domain of the number has no time zone, its former holder is
found for up to 26 hours after that day ended, at the latest until 12:00 UTC on the day
after. When FerroPIX does not know the next holder yet you get the wrong patient with a
`200`, and when it does a `409`. What you do with that `409` depends on its issue code:

- **`transient`:** nobody has to do anything. `Retry-After` is the date and time from which one
  patient has the number, by the clock of the server. Ask again then, and do not
  use what an earlier answer gave you for the number: that can be the former patient.
- **`multiple-matches`, without `Retry-After`:** FerroPIX does not know that the number is being
  handed on. A data steward may have to say whose it is, so show that the patient is not settled.

FerroPIX gives `transient` only when the source of the next patient states the day from which they
have the number, and that day comes after the last day of the former one. In these cases you get
`multiple-matches`, although it can also end by itself when the last day is over everywhere:

- the next patient has no start, or one on or before the last day of the former one
- the next patient's own end comes no later than the moment the last day is over everywhere
- another period of the number begins before that moment, or a third patient has it
- one source sends over HL7 v2 with an offset in MSH-7 and the other a date without a zone: the two
  days then do not meet
- before the release that brought `transient`, FerroPIX stored the start of a number that was already
  valid, or the last day of one that a patient carries beside the number they are fed under

ITI-9 answers `AE` with code `207` for both, and ERR-8 names the same moment for the first. When
another Source states the number without an end, its former holder is found without a
limit. The operator ends the 26 hours with
[a time zone for the domain](../operate/matching.md#a-date-without-a-time-zone).

## Feed the cross-reference (ITI-104)

- `PUT {base}/fhir/Patient?identifier=system|value` with a `Patient` body
  is Add or Revise Patient (§2:3.104.4.1): `201` when the identifier is
  new, `200` when it is known, with a `Location` naming the person. The
  body must carry the identifier of the condition and is read up to the
  PDQm Patient profile.
- The same `PUT` whose `Patient` has a `link` of type `replaced-by` to
  another identifier of the domain is Resolve Duplicate Patient
  (§2:3.104.4.2): `200`, and from then on a query of the subsumed
  identifier answers the survivor's set. Send it on the patient that is replaced: a
  `link` of type `replaces`, `refer` or `seealso` merges nothing. One to another record
  of the same patient says what FerroPIX holds already, and you get no warning.
- `DELETE {base}/fhir/Patient?identifier=system|value` is Remove Patient,
  served only with `[pixm] remove_patient = true` (§2:3.104.4.3): `200`,
  and the identifier is not found afterwards. Removing an identifier the
  cross-reference does not hold also answers `200` (FHIR R4 RESTful API,
  delete).

A new cross-reference is visible to the next query once the feed commits.
Each answer is an `OperationOutcome` with one `information` issue on
success, or one `error` issue.

Beside a success stands one `warning` issue for each identifier, link, label, element or change in this table.
Its `expression` is the place, `Patient.identifier[1]` for the second identifier, and
its `diagnostics` the reason. It never holds the value, the reference or the label. The feed is applied, so do not read a warning as a refusal:

| Identifier, link, label, element or change | Issue |
|---|---|
| its system names no domain FerroPIX holds, or a retired one | `code-invalid`: not stored |
| of an authoritative domain, with `use` `old` or a `period` that is over | `business-rule`: not stored. When it is the one you feed, the record is kept and is not found by it |
| of an authoritative domain, with a `period` that has not begun, in a merge | `business-rule`: the surviving record does not get it; send the surviving patient with it. Outside a merge such a number is [kept for its first day](../operate/matching.md), without a warning |
| the one you feed, which was another patient's before | `business-rule`: this message began a new patient, and a steward sees the two. If it is one person, [this is how to send it](../operate/matching.md#the-number-a-record-is-fed-under) |
| the one you feed, with a `period` that has no `end` where one was held | `business-rule`: the last day sent before is taken away. Expected when you do so on purpose. If the number does end, send the patient again with the last day |
| the one you feed, with a `period` that ended before the first day held of it | `business-rule`: not stored, and the patient is still found by it. If the first day held is wrong, send the right one alone, and then the last day |
| a second one of the domain you feed | `business-rule`: feed or merge it on its own |
| another first given name (`Patient.name`) or another birth year (`Patient.birthDate`) than the record had, or none any more, or another birth date together with another given or family name | `business-rule`: it is stored. If the message is about another person, it was written over the one who had the identifier: [this is what to do](../operate/matching.md#a-message-that-is-refused) |
| one a merge does not give the survivor, because a person has one of its domain | `business-rule`; without `expression` when the message does not list it |
| one a merge gave the patient, which your revision leaves out | `business-rule`, without `expression`: this record no longer holds it; send the patient again with it if it is theirs |
| the death that is held, which the message does not state | `business-rule` at `Patient.deceased`: the patient still counts as dead. If they live, send `Patient.deceasedBoolean` `false` |
| `Patient.deceasedBoolean` `false`, while another source states that the patient died | `business-rule` at `Patient.deceased`: what you state is kept, and the patient is served as dead until that source takes its word back |
| `Patient.active` `false` without a `replaced-by` link, while another record of the patient is in use | `business-rule`: the record is kept, and the patient is served with `active` `true` |
| a `link` of type `replaces`, `refer` or `seealso` to what is no record of this patient here | `not-supported`: not stored, and it merges nothing |
| a security label in `meta.security` that is no code of HL7 v3 Confidentiality, or a milder code beside a stricter one | `not-supported`: not stored ([Security labels](pdqm-supplier.md#security-labels)) |
| a `seealso` link to a `RelatedPerson` by a relative reference, such as `RelatedPerson/123`, or at the address of FerroPIX | `not-supported`: not stored; send its [full URL](pmir-registry.md#the-feed-a-source-sends-iti-93) |
| a `seealso` link to a `RelatedPerson` with an identifier or a name beside its reference | `not-supported`: stored with [its reference alone](pmir-registry.md#the-feed-a-source-sends-iti-93) |
| a `multipleBirthInteger` below 1, or a `multipleBirth[x]` or `gender` without a value, unless its `data-absent-reason` says that you know none, such as `unknown` (`masked` and `as-text` say that there is a value) | `value`: the record of a newborn may wait for a data steward instead of joining another ([Hard conflicts](../operate/matching.md#hard-conflicts)) |

A merge gives the survivor the identifiers of the subsumed patient. An identifier
of another Source's local domain is kept without a warning. It finds the patient
once that Source has fed it and the two records are linked.

### A death that a revision leaves out

A revision replaces the record of the patient, with one exception: a death it leaves out stays. FHIR R4 says of
`Patient.deceased[x]` that no value is "no statement on whether or not the individual is deceased", and a
patient who died must not be shown as alive because a message was silent.

This is a deliberate departure, for this element alone. FHIR R4 asks a server to accept an update as
submitted (RESTful API, update, a SHOULD), and permits it to merge what it holds (§3.1.0.13). PIXm 3.1.0
§2:3.104.4.1.3 does not require a Manager to maintain a `Patient` at all.

- **The answer** has a warning at `Patient.deceased`. It is an `OperationOutcome` and holds no `Patient`: read the
  patient over [ITI-78](pdqm-supplier.md) to see what is stored.
- **The death was wrong:** send `Patient.deceasedBoolean` `false`, or PID-30 `N` over HL7 v2.
- **The date is known later:** send `Patient.deceasedDateTime`. It takes the place of `deceasedBoolean` `true`.

### A death that another source states

A patient can have records of several sources, and one of them leads: its name, address and telephone number are
shown. A death that any of them states is shown with it, in ITI-78, ITI-119, XCPD and the ITI-93 messages to
subscribers. No specification says how records make one patient, so this is our own design.

- **Your message says nothing of the death:** the patient still counts as dead. Silence contradicts nothing.
- **Your message says that the patient lives:** the patient still counts as dead, and your answer has a warning at
  `Patient.deceased`. FerroPIX cannot tell which source is right. Ask the other source.
- **Two sources state different dates:** the date of the record that leads is shown. A date is shown before a death
  without one.
- **You reported the death and it was wrong:** send `Patient.deceasedBoolean` `false` or PID-30 `N`. After you
  removed the record this works only when the record joins the same patient again. So send it before you remove a
  number that was registered under the wrong person: the next patient under that number cannot take the death of the
  first one back.
- **You replace the record by another one,** with `replaced-by` or an ADT^A40: the death stays with the patient until
  a message about the other record states a death or says that the patient lives.
- **You remove the record, or its domain is retired:** the death stays with the patient.

The confidentiality you send is given back to whoever reads the patient, and it limits
nobody in FerroPIX: do not rely on this server to protect the patient.

A success without a warning does not promise that each identifier finds this patient.
Records of two persons can carry the same number, and ITI-83 then answers `409`. An
identifier your revision leaves out is told once: if you lost the answer, ask ITI-83
for the number.

A feed that is refused changes nothing:

| Case | Answer |
|---|---|
| the caller is not the domain's Source | `403`, `forbidden` (§2:3.104.5) |
| the condition is missing, names two identifiers or no domain | `400` |
| the body is no `Patient`, breaks the PDQm Patient profile or lacks the condition's identifier | `400` |
| the condition's domain is unknown or retired | `400`, `code-invalid`, "identifier Assigning Authority not found" |
| an identifier with an empty value | `422`, `business-rule` |
| a `gender` other than `male`, `female`, `other` or `unknown` | `422`, `code-invalid`; the known one stays |
| a message that would create or merge a record whose identifier was erased | `422`, `business-rule`; a new identifier of the same patient is taken, also with the same national number. Find out whether the identifier is in use before you drop the message: a patient who is in care again, or a new patient who was given it, is sent under a new one |
| a revision of an identifier the Source subsumed | `422`, `business-rule`; the diagnostics name the merge, which a data steward can undo |
| a survivor that names no active record of the domain | `422`, `business-rule` |
| an identifier that is or was another patient's, when the message does not say whose it is, states another given name and another birth date, names a nameless child with another sex, reports the death of a living patient who differs in given name, birth date or national number, comes before its first day, removes it, or merges two patients who differ | `422`, `business-rule`; the diagnostics say what to send ([each case](../operate/matching.md#a-message-that-is-refused)) |
| two of another given name, another birth date and another national number than the patient who has the identifier, or one of them in a message that the patient died, in a `local` domain | `422`, `business-rule`, "not yet in the index, kept for a data steward": the request is kept, and a data steward says whether both are one patient ([Same patient?](../operate/steward-guide.md#same-patient)). Do not send it again. FHIR R4 names no status for an update that is kept, so it is not `202` |
| a patient who does not agree with the one who has the identifier, in an `authoritative` domain, after its last day was over and was taken back | `422`, `business-rule`, "not yet in the index, kept for a data steward": as above. The diagnostics say what to send when it cannot wait |
| a patient who fits the one who has the identifier, in an `authoritative` domain, when another patient had it before or it was removed once and the request does not say whose it is | `422`, `business-rule`, "not yet in the index, kept for a data steward": as above. It is stored after the answer, for the one or for the next patient |
| a patient who does not agree with the one who has the identifier, after a last day was taken back and a data steward said that it is another patient | `422`, `business-rule`; send them under an identifier of their own, or, when the number passed on to them, first the one who has it with the last day |

### The code of a refusal

Each `422` says in `OperationOutcome.issue.details.coding` why, from the code system
[`https://ferropix.eu/fhir/CodeSystem/feed-refusal`](https://ferropix.eu/fhir/CodeSystem/feed-refusal).
Let your software read the code, and show the `diagnostics` to a person: their text can change
between releases. No profile names these codes, they are FerroPIX's own.

| Code | The message |
|---|---|
| `kept-for-data-steward` | is stored and waits for a data steward. Do not send it again |
| `said-another-patient` | is of another patient, as a data steward said. Send them under an identifier of their own |
| `another-patient` | states another person than the patient who has the number |
| `death-refused` | says that the patient died, and states another given name, birth date or national number than the living patient who has the number. Send the correction first, then the death |
| `holder-unclear` | does not say whose number it is: another patient had it before, or it was removed once |
| `returned` | is of a former patient of the number and states it for now |
| `not-begun` | comes before the first day of the number for this patient |
| `other-first-day` | states another first day of the number and another name, birth date or sex |
| `removal-unclear` | removes a number that two patients had, or one a data steward is asked whose it is |
| `merge-unclear` | merges two patients who differ, and a number of one may be over |
| `identifier-refused` | has an identifier whose value breaks the rule of its domain |
| `gender-invalid` | has a `gender` that is no code |
| `identifier-merged` | revises an identifier that was merged into another |
| `identifier-erased` | names an identifier whose record was erased |
| `survivor-not-found` | merges into an identifier that names no active record |

A later release can add a code. Handle one that you do not know as you handle any `422`.

### What a source can rely on

**The `CapabilityStatement` states that a message about another person is never written over the
patient who has the number.** It has the extension
[`https://ferropix.eu/fhir/StructureDefinition/number-holder-kept`](https://ferropix.eu/fhir/StructureDefinition/number-holder-kept)
with `valueBoolean` `true`. So a source can send such a message and let FerroPIX ask the data
steward, and does not have to ask somebody itself.

- It holds for a message that adds or revises a patient, over ITI-104 and over
  [HL7 v2](hl7v2-face.md), in each kind of domain.
- Another person is one with another given name **and** another birth date. Both messages have to
  state both, and a name with the `use` `temp` or `anonymous` does not count. An initial is no other
  name than the one it begins, and of initials written together the first one counts: "J.M." can be
  "Johannes".
  [Who is still written over](../operate/matching.md#the-number-a-record-is-fed-under) says what
  is not caught.
- It says nothing of a merge, whose sender says that two are one patient, nor of an update of a
  master identity over [ITI-93](pmir-registry.md).
- **Read it again before you rely on it,** and take a missing extension as "not stated". The
  replica that answers speaks for itself alone: after a rollback, or beside a replica of v0.0.78,
  the message can go to one that writes over the patient
  ([the order of an upgrade](../operate/upgrades.md#a-message-about-another-person-under-a-hospitals-own-number-from-v0079)).

A `422` does not pass by itself: the same request gets it again. Put the request aside, go
on with the next patient, and let a person correct it. FerroPIX takes requests in the order in
which they arrive, so send the corrected one with the patient as they are by then. Repeat a request as it is only after a
`503`.

## Every route

- `_format` (`json`, `xml` or a FHIR media type) chooses the answer's
  encoding over `Accept`; a request that accepts neither answers `406`
  with a `not-supported` issue, and a body in another media type `415`.
- A store that cannot be reached answers `503` with a `transient` issue,
  and so does a query whose audit record has no room in the spool, before
  anything is read, or a feed whose record cannot be kept, in which case
  nothing is changed: a feed and its record commit together.
- Every query and every feed writes its PIXm BALP record
  ([The audit trail](../operate/audit-trail.md#the-servers-audit-trail)). The
  request log records the matched route and never the query, the body or
  the identifier ([Operations](../operate/operations.md)).

`GET {base}/fhir/metadata` serves the `CapabilityStatement`, in JSON or XML,
that instantiates the PIXm Manager actor statement: the `Patient` entry
with the PIXm Patient profile, the `update` interaction with
`conditionalUpdate`, the `delete` interaction with `conditionalDelete` only
while the Remove Patient Option is on, and the `ihe-pix` operation, next to
the security service and the scopes the permission table enforces.
