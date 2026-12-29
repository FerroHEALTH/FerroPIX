<!-- SPDX-FileCopyrightText: Cadasto B.V. -->
<!-- SPDX-License-Identifier: BUSL-1.1 -->

# The PDQm Supplier

FerroPIX serves the IHE PDQm 3.2.0 Patient Demographics Supplier, with the
Match Operation Option, under `{base}/fhir` in FHIR R4 JSON and XML: ITI-78
finds patients by their demographics and identifiers and reads one by its
id, and ITI-119 `$match` scores a patient you describe against every patient
the cross-reference holds. `[pdqm] enabled` switches both on (the default)
and `[pdqm] deprecated` chooses how a merged patient is answered
([Configuration](../operate/configuration.md)).

Every request needs an access token or, on a development surface, a Basic
user ([Security](../operate/security-and-audit.md)). A Consumer
holds `system/Patient.rs`, or the IUA scope `ITI-78` for the search and the
read and `ITI-119` for `$match`. A read of one patient needs the `r`
permission, a search the `s` permission.

FerroEHR from 6.0.0-rc19 on also searches here (ITI-78, `POST {base}/fhir/Patient/_search`)
when its identity feed meets a patient for the first time: give its client
`system/Patient.rs`.

## The Patient you get back

Each `Patient` is a person of the cross-reference, the same resource the
PIXm Manager names in `targetId`:

- `id` is the person's id, and the first identifier is that id in the
  Master Patient Identification Domain, whose system is
  `public_base_url`.
- The other identifiers are the identifier of every record a Source fed for
  the person, each in its domain's system, opened from its sealed form for
  the answer alone.
- The demographics are the current version of one of the person's records:
  a record of an `authoritative` domain first, then the most recently
  received. When a Source fed the person's master identity over ITI-93, two
  things it states are shown beside that record: the links to related persons,
  and the general practitioner when the record has none of its own. These two
  return until the master identity's own Source removes them. Nothing else of it
  is shown, so an address, a contact or a death that a hospital deleted does not
  come back from the older master identity, also when that is sent again unchanged or with
  only another link or general practitioner. Any other change in it shows the master
  identity from then on.
- `active` is `false` when the Source of every record says so
  ([below](#an-inactive-patient)).
- `meta.security` holds the strictest confidentiality any of the person's records has
  ([below](#security-labels)).
- A merged person reads `active = false`, carries no demographics and has a
  `link` of type `replaced-by` to the person it was merged into (FHIR R4
  Patient, "Patient records that have been merged").
- The mother's maiden name, when a Source sent it, stays in the
  `patient-mothersMaidenName` extension (PDQm 3.2.0 §2:3.78.4.2.2.2).

Every `Patient` claims the PDQm Patient profile in `meta.profile`.

### Security labels

**A security label does not protect a patient in FerroPIX.** Everybody who may
read patients reads a patient labelled restricted (`R`) or very restricted (`V`)
too. FerroPIX enforces its [scopes](../operate/security-and-audit.md#who-may-call-the-server)
and nothing else. FHIR R4 obliges whoever receives a labelled resource to act on the
label. FerroPIX does not do that. It hands the label on, and the system that shows the
patient has to act on it.

**One label is kept: the code of HL7 v3 Confidentiality** (`U`, `L`, `M`, `N`, `R` or
`V`, from the least strict to the strictest, of the system
`http://terminology.hl7.org/CodeSystem/v3-Confidentiality`). It is given back in
ITI-78, ITI-119 and the ITI-93 messages to subscribers.

- When several Sources know the patient, you get the strictest of their codes and
  no other. A Source that sends none takes none away.
- A Source changes its own code by sending another: `N` lifts its `R`. A message
  without a code leaves the one the Source sent before.
- When a Source merges two of its own patients, the survivor has the strictest of
  both, until the Source sends the survivor with a code. An undo of the merge gives
  each its own again.
- When a record is removed or its domain retired, its code goes with it, also when the
  person is still served from another Source.
- A code covers the one `Patient` it stands on, and no other patient that names it.

**A label of any other kind is not kept,** such as a sensitivity (`PSY`, `HIV`) or a
handling instruction. Everybody who reads the patient would read it, and it can tell
the illness it is to protect. Its Source gets a
[warning](pixm-manager.md#feed-the-cross-reference-iti-104).

Do not send a label because the patient restricted the access to their data (Art. 8 of
Regulation (EU) 2025/327, the EHDS): a care provider is not to see that there is such a
restriction, and FerroPIX would show it to them.

HL7 v2, XCPD, the answer of ITI-83 and the console show no label, and neither does an
ITI-93 message about a patient that was merged or deleted. Other parts of `meta`, such
as `tag`, are not kept.

FerroPIX kept no label before this was built. Have your Sources send the patients
that are not of normal confidentiality again after the upgrade.

## Search (ITI-78)

**A search by a number can find its former holder,** alone or beside the next one, for up
to 26 hours around its last day, and without a limit when another Source states the number
without an end. Compare the name and the birth date
([why, and how the operator ends it](pixm-manager.md#a-number-that-passes-to-another-patient)).

`GET {base}/fhir/Patient?…` and `POST {base}/fhir/Patient/_search` answer
alike (§2:3.78.4.1.2). A `POST` sends the parameters as an
`application/x-www-form-urlencoded` body, which keeps them out of the URL;
parameters in its URL join those of the body.

| Parameter | Matches |
|---|---|
| `_id` | the person's id, exactly |
| `active` | `true` for an active person, `false` for a merged one and for one whose every record its Source calls inactive |
| `family`, `given` | a name part that starts with the value |
| `identifier` | `system\|value` in that domain, or `value` in any domain, found by the value's HMAC; the master domain's value is the person's id |
| `telecom` | a contact point's value, in the `ContactPoint.system` the token names |
| `birthdate` | the birth date, with the FHIR prefixes `eq`, `ne`, `gt`, `lt`, `ge`, `le`, `sa`, `eb` and `ap`, each value at its own precision: a year, a month or a day of the calendar |
| `address` | any part of an address that starts with the value: a line, the city, the district, the state, the postal code, the country or the text |
| `address-city`, `address-country`, `address-postalcode`, `address-state` | that part of an address |
| `gender` | one administrative gender code |
| `mothersMaidenName` | the mother's maiden name extension |

A string parameter matches a value that starts with yours once both are
folded to their base letters and lowercased, so `proef` finds `Próefsma`;
`:exact` matches the value as written (§2:3.78.4.1.2.2). Repeating a
parameter asks for both values (AND) and a comma between values for either
(OR). Every combination of parameters is supported, the two PDQm requires
included (§2:3.78.4.1.2.1.1). A parameter FerroPIX does not read, or another
modifier, is ignored and left out of the `self` link, which names exactly
what the search respected.

A search reads the demographics each `Patient` shows. FerroPIX keeps each
person's searchable values in an index, written in the same transaction as
every feed, merge, removal or domain change, so a search costs the same
whether the store holds a thousand persons or a million. A merged person
holds no records, since a merge moves them to the survivor, so only `_id`
and `active` find it.

### An inactive patient

A Source says with `Patient.active` `false` that its record is no longer in use. A
person is served as inactive when the Source of **every** record of the person says
so. While one record is in use, the person stays active, and the Source that said
`false` gets a `warning`. What follows from that:

- **A person with an HL7 v2 record stays active.** An ITI-8 message has no field that
  says a record is no longer in use, so such a record always counts as in use.
- **A source that stopped sending keeps its patients active.** When a system is gone for
  good, an administrator retires its domain
  ([`PATCH /operator/domains/{id}`](../operate/operator-api.md)). Its records then no
  longer count. Its identifiers are answered as unknown from then on, and a retired
  domain cannot be taken back.
- **A record made in error is removed, and not made inactive.** An inactive record is
  still found and served. Its Source removes it with a
  [`DELETE` of ITI-104](pixm-manager.md#feed-the-cross-reference-iti-104), which an
  administrator switches on with `[pixm] remove_patient`. HL7 v2 has no message for it here.
- **`active=true` hides inactive patients.** Before you register a new patient, search
  without `active`. Otherwise you may create a patient who is there already.
- ITI-83 and ITI-119 answer an inactive person like any other, and the PID of an ITI-21
  answer has no field to show it.

### Identifier types

Every identifier of a returned `Patient` carries `identifier.type`, the type
its domain names (`identifier_type`). An HL7 Identifier Type code is a
coding of `http://terminology.hl7.org/CodeSystem/v2-0203`. The EHDS codes
`HI`, `HIN`, `REGPID` and `REGION` of the draft EEHRxF Annexes, Table 26,
are written as `type.text`, because no published code system holds them
yet. The persons' own identifier in the Master Patient Identification
Domain is `PI`.

### The domain filter

`identifier=system|` with no value names a domain whose identifiers you
want back, and repeats or takes a comma for several (§2:3.78.4.1.2.3). Every
returned `Patient` then holds only the identifiers of those domains.

### Paging

`_count` sets the page size: 20 when you name none, at most 100 whatever
you ask, and `0` answers only the `total`. The `searchset` Bundle carries
the `total` of every match, a `self` and a `first` link, and a `next` link
while matches follow. Pages run in the order of the persons' ids and the
`next` link names the last person of the page, so a person created or
merged while you page does not move another person onto two pages or off
all of them. Follow the links as the server writes them; the paging
parameter is FerroPIX's own.

### The answers

| Case | Answer |
|---|---|
| matches found | `200`, a `searchset` Bundle with its `total` and one `match` entry per person (§2:3.78.4.1.3, Case 1) |
| a domain filter of known domains | `200`, each `Patient` holding only those domains' identifiers (Case 2) |
| no match | `200`, `total` 0 and no entry (Case 3) |
| a domain filter naming a domain FerroPIX does not hold | `404`, `warning`, `not-found`, "targetSystem not found" (Case 4, the preferred response) |
| a `_format` or `Accept` that names neither JSON nor XML | `406`, `not-supported` (Case 5) |
| a merged person matched | `[pdqm] deprecated = "inactive"` (the default): the person with `active = false` and its `replaced-by` link, the survivor included as an `include` entry; `"omit"`: the person left out (Case 6) |
| a malformed value: an empty one, a gender that is no code, a date that is no FHIR date | `400`, with the issue naming the fault |

## Read one patient (ITI-78)

`GET {base}/fhir/Patient/{id}` answers `200` with the `Patient`, or `404`
with an `error` `not-found` issue when no person has the id
(§2:3.78.4.3.3). A merged person answers `200` with `active = false` under
`"inactive"` and `404` under `"omit"` (Case 3). A format the read cannot
write answers `400` (§2:3.78.4.4.2).

## Match (ITI-119)

`POST {base}/fhir/Patient/$match` takes the PDQm Match Input `Parameters`,
with the `Patient` in `resource` and the optional `onlyCertainMatches` and
`count`, or, when you use neither, the bare `Patient` (§2:3.119.4.1.2). The
mother's maiden name goes in its extension on that `Patient`
(§2:3.119.4.1.2.1).

FerroPIX reads your `Patient` as if a Source had fed it, finds the records
that share a blocking key with it, scores each with the scorer of the
[Matching](../operate/matching.md) page, and grades each person by the best
score of its records. Your `Patient`'s identifiers in `local` domains are
compared by their HMAC. Send the national number you know: a person that holds
another one, in a domain that gives a person one
([Hard conflicts](../operate/matching.md#hard-conflicts)), is graded at most
`possible`, whatever else agrees, so `onlyCertainMatches` never answers it. That
also holds for a patient whose number has just changed, until FerroPIX has written the new
one to the record ([when a number changes](../operate/matching.md#when-the-name-tells-the-children-apart)): `onlyCertainMatches`
then answers nobody. A
number you mark as retired (`use` is `old`) is not compared. Send
`multipleBirthInteger` for a twin: when your `Patient` or any record of the
person is of a multiple birth, and no record of the person states the same birth
order as your `Patient`, that person grades at most `probable`, and at most
`possible` when the orders differ. The answer is the PDQm Match Output
Bundle:

- one entry per person, ordered from the most to the least likely, each with
  `search.score` in `[0, 1]` and the `match-grade` extension, `certain`,
  `probable` or `possible`, from the `[matching]` thresholds
  (§2:3.119.4.2.2.4); a person graded `certainly-not` is no match and is
  left out;
- with `onlyCertainMatches`, only `certain` entries, and none at all when
  more than one person is certain (Cases 3 to 5);
- with `count`, at most that many entries (Case 6);
- a `warning` `OperationOutcome` entry when your `Patient` states fewer than
  three of the scorer's fields, so the match rests on little (Case 10).

| Case | Answer |
|---|---|
| one or more matches | `200`, the entries as above (Cases 1, 2, 3 and 6) |
| one match that is not `certain`, with `onlyCertainMatches` | `200`, no entry (Case 4) |
| several `certain` persons, with `onlyCertainMatches` | `200`, no entry (Case 5) |
| no match | `200`, no `Patient` entry (Case 7) |
| a merged person | never returned: it holds no records, so its survivor is matched (Case 8) |
| a body that is no Match Input: no `Patient`, an unknown parameter, a bare `Patient` with `count` in the query | `400`, with the issue naming the fault (Case 9) |
| a `Patient` nobody can be found by: no family name with a birth date, no postal code with a full birth date, no identifier of a `local` domain | `400`, `required`: nobody was looked for (Case 9) |
| a body that is neither FHIR JSON nor FHIR XML | `415`, `not-supported` |
| a `_format` or `Accept` that names neither JSON nor XML | `406`, `not-supported` |

## Every route

- `_format` (`json`, `xml` or a FHIR media type) chooses the answer's
  encoding over `Accept`.
- A store that cannot be reached answers `503` with a `transient` issue,
  and so does a request whose audit record has no room in the spool.
- Every search, read and match writes the PDQm Supplier BALP record, one per
  person in the answer, or one naming no patient when the answer names none,
  before the answer is sent
  ([The audit trail](../operate/audit-trail.md#the-servers-audit-trail)).
  The request log records the matched route and never the query, the body,
  a name or an identifier ([Operations](../operate/operations.md)).

`GET {base}/fhir/metadata` declares the Supplier on the one `Patient` entry
of its `CapabilityStatement`: it instantiates the PDQm Supplier statement
and the statement of the Match Operation Option, and names the PDQm Patient
profile, the `read` and `search-type` interactions, every search parameter
above with its `:exact` form, and the `match` operation. `_lastUpdated`,
which the PDQm Supplier statement lists, is not read: the person has no
version of its own to date.
