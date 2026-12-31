<!-- SPDX-FileCopyrightText: Cadasto B.V. -->
<!-- SPDX-License-Identifier: BUSL-1.1 -->

# The PMIR Registry

FerroPIX is the Patient Identity Registry of IHE PMIR 1.6.0. It receives
ITI-93, the Mobile Patient Identity Feed, from the Source of the master
domain, answers ITI-94, Subscribe to Patient Updates, and sends ITI-93 to
each subscriber.

Turn PMIR on with `[pmir] enabled = true`
([Configuration](../operate/configuration.md)).

## The feed a Source sends (ITI-93)

The master domain is the `[[domain]]` of kind `master`, whose system is the
server's `public_base_url`. Only its Source may send the feed: its client id
is the domain's `source_client_id`, and it holds `system/Patient.cud`. Any
other client is answered `403` with a `forbidden` issue, and with no master
domain every client is.

The Source sends `POST {base}/fhir` with a PMIR message Bundle in FHIR JSON
or XML. FerroPIX applies the changes of the history Bundle in order, all in
one transaction with the message's audit record. A message of more than 100
changes is refused with `413` and a `too-costly` issue before any change
runs:

- **Create:** the Patient's id must be a UUID, written in lowercase with
  hyphens. FerroPIX creates the patient with that id, so the id the Source
  chose is the id every face serves. A create of a patient FerroPIX holds
  already updates it.
- **Update:** the patient's demographics and identifiers are revised.
- **Merge:** a Patient sent with `active` false and a `replaced-by` link is
  merged into the patient the link names, as a merge by the Source. The
  merged patient then reads `inactive` with its `replaced-by` link, and its
  identifiers resolve to the survivor's in PIXm.
- **Delete:** the patient's master identifier is removed and answers as
  unknown from then on.

The response is a message Bundle with one `MessageHeader`. When every change
applied its code is `ok`. Otherwise it is `fatal-error`, and its `details`
point to an `OperationOutcome` with one issue per refused change, naming the
change's history entry and its status:

- `400` `invalid` for a Patient id that is not a UUID;
- `422` `business-rule` for a create or a merge that names an identity whose record
  was erased. Find out whether the patient is in care again before you drop the
  message: they are then sent under a new id.
- `404` `not-found` for an update, merge or delete of a patient FerroPIX
  does not hold;
- `405` `not-supported` for an update of a merged patient, which would undo
  the merge. Unmerge goes through the operator console, not the feed;
- `422` `code-invalid` for a `gender` other than `male`, `female`, `other` or
  `unknown`. The known one stays.

An identifier that does not find its patient, such as one of a system FerroPIX has
no domain for, is named there too, by an issue of severity `warning`. Its
`expression` is the place, such as
`Bundle.entry[1].resource.entry[0].resource.identifier[1]`, and never the value. The
change is applied, and a warning alone leaves the code `ok`. The reasons are those of
[ITI-104](pixm-manager.md#feed-the-cross-reference-iti-104), and one more: an
identifier without a system or a value is not stored, with the code `required`.
ITI-104 refuses such a `Patient`.

A `link` of type `replaces`, `refer` or `seealso` merges nothing. One to another
record of the same patient, such as an identity merged into this one, says what
FerroPIX holds already.

A `seealso` link to a `RelatedPerson` is stored with the patient (PMIR 1.6.0
§2:3.93.4.1.2.5). It links a mother to her newborn: her own `Patient` points to the
`RelatedPerson` that stands for her at the child, and the `patient` of that
`RelatedPerson` is the child (FHIR R4 Patient, §8.1.8). FerroPIX gives the link back
in ITI-78 and ITI-119 and in the messages to subscribers, to everyone who
may read the patient. An update without the link removes it. Five things to know:

- **Put it on the mother's `Patient`, never on the child's.** In FHIR the link
  says that both are the same person, and the `RelatedPerson` is the mother herself. On
  the child's `Patient` it says that mother and child are one person, and a reader may join
  their records.

- **Only the reference is stored,** such as
  `https://ehr.example.org/fhir/RelatedPerson/123`. An identifier or a name beside it is
  not stored, and a `warning` says so: a number of the mother goes to the identifiers of
  her own `Patient`. Do not put a patient number in the reference.
- **Send a full URL.** FerroPIX serves no `RelatedPerson`, so a reader asks the system
  that holds it, and the URL says which one that is. Two hospitals can both have a
  `RelatedPerson/123`. A relative reference is completed when the `fullUrl` of its entry is an
  `http` or `https` address: `https://ehr.example.org/fhir/Patient/7` makes it
  `https://ehr.example.org/fhir/RelatedPerson/123`. Under a `urn:uuid` `fullUrl`, as in the
  example of PMIR 1.6.0, and over ITI-104, nothing says which system holds it: the message is
  accepted, the link is not stored, and a `warning` says so. The same holds for an address of
  FerroPIX itself (`public_base_url`), which an interface engine writes when it puts
  FerroPIX's address into each `fullUrl`. An engine that writes its own address there makes
  the same mistake, and FerroPIX cannot see it: check that the `fullUrl` names the system that
  holds the `RelatedPerson`. FerroPIX compares with `public_base_url` as it is written, so its own
  address with `http` in place of `https`, or with an internal host name, is stored as another
  server's.
- **It joins nobody.** The matching never reads the link, so a mother and her child, or
  two children of one mother, stay the patients they are.
- **It is shown beside another Source's record.** A `Patient` shows the demographics of
  one record ([PDQm](pdqm-supplier.md)), and the links and the general practitioner of the
  master identity beside it.

**A master identity sent again unchanged overrules nobody.** When a hospital's mistake is
shown, such as a death or a wrong name, a repeat of the master identity is answered as a
success and changes nothing, also when only a link or the general practitioner in it is
new: the hospital corrects its own record.

A link to anything else is not stored: the change is applied, and a `warning` with the
code `not-supported` names the link, such as at
`Bundle.entry[1].resource.entry[0].resource.link[0]`.

One `warning` with the code `not-supported` on the `Patient` of the change says that a
security label of it is not kept, and never which. FerroPIX keeps the code of HL7 v3
Confidentiality alone, and limits nobody by it
([Security labels](pdqm-supplier.md#security-labels)).

One with the code `value` on the `Patient` says that its `multipleBirth[x]` or its
`gender` is not read, as for ITI-104.

A refused change is rolled back on its own and the other changes apply.
When the store fails, or concurrent feeds keep moving the same patients,
the whole message is rolled back and answered `503`, and the Source sends it
again; nothing of it was applied. Each message writes one BALP record,
following PMIR's Feed audit profile, committed with its changes.

## The feed FerroPIX sends (ITI-93)

Every committed change to a patient is an ITI-93 message to each active
subscription whose criteria match. A message is written in the same
transaction as the change, so a change is never left unannounced, and it is
written in the format the subscription's `channel.payload` names. Every
`Patient` in a message states `active` and carries its current links, so a
subscriber reads the patient's state from the message alone. A merged
patient is sent as the deprecated `Patient`, `active` false with its
`replaced-by` link, carrying beside its master identifier the identifiers
its records held before the merge, each in its domain's system. A deleted
patient's entry carries the deleted `Patient` with the identifiers it held.
A subscriber that keys its state by source identifier reads from the
message which identifiers now resolve elsewhere. A steward's revert of a merge is one message that sends
both patients as they now stand: each `active` true, with no `replaced-by`
link.

The sender posts a subscription's messages to its channel endpoint one at a
time and in order, with the headers the subscription's `channel.header`
lists. It follows no redirect. A subscription carries no credential (PMIR
1.6.0 §2:3.94.5), so you name each Patient Identity Consumer the sender
authenticates to in `[[pmir.feed.consumers]]`: a message to an endpoint
under its `url` carries its IUA token, renewed once when it answers `401`,
in place of any `Authorization` header the subscription names, and presents
its client certificate for ATNA mutual TLS (§2:3.93.5,
[Configuration](../operate/configuration.md)). An endpoint under no entry
gets no credential. A `401` or `403` after the renewal is a failed attempt,
and the subscription's `error` names the refusal. A failed post is tried again with a doubling
wait.

Answer with an error status, or with `200` and a message `Bundle` whose
`MessageHeader.response.code` says what became of the message (PMIR 1.6.0
§2:3.93.4.2.2). FerroPIX reads that code:

| Your `200` | What FerroPIX does |
|---|---|
| `ok`, no body, or a body without such a code | the message is delivered |
| `transient-error` | a failed attempt: the message is tried again |
| `fatal-error` | the message is not sent again by itself, the subscription's `status` is `error` at once, and the later messages wait until an administrator decides or you enable the subscription |

The subscription's `error` names the code and the issue types of your
`OperationOutcome`, never its text.

A subscriber that you name on a pseudonymisation domain gets the patients'
pseudonyms in these messages, and nobody else learns of them
([Pseudonyms](pseudonyms.md#in-the-feed)).

**A pseudonym that is no longer among a patient's identifiers is not theirs now, when the `Patient`
carries another of that namespace.** Stop showing what is filed under it at that patient, also when
you do not read the extension below. A `Patient` that carries none says nothing about them: you get
none once the domain is retired or you are taken off its list. One message can tell of two patients,
each in a `Patient` of its own.

**One number at two patients.** After a record is taken out, or while two sources state one number for
two patients, a number of an authoritative domain can stand at two `Patient` resources without a mark,
and ITI-83 answers `409`, `multiple-matches` for it. So key on `Patient.id` or the pseudonym, never
on such a number, and do not refuse the message for it.

**A pseudonym that can be of more than one patient.** Results of each can be filed under one that was
in use while patients were one person, so it can be of any of them once they are taken apart. The
`Patient` of each then carries the
extension
[`https://ferropix.eu/fhir/StructureDefinition/pseudonym-in-question`](https://ferropix.eu/fhir/StructureDefinition/pseudonym-in-question),
one for each such pseudonym, with the pseudonym as `identifier`, its `state` and `since`:

| `state` | What it says of the patient who carries it | What your record does |
|---|---|---|
| `open`, and the pseudonym is not among the identifiers | nobody has said whose it is | do not show here what is filed under it, and warn that data can be missing |
| `open`, and the pseudonym is among the identifiers, as the current one or with `use` `old` | it stays with this patient until somebody answers | warn that data of another patient can be in the record |
| `this-patient` | it is theirs | show it here |
| `other-patient` | it is another patient's | show it here no longer |
| `neither` | what is filed is a mix of more than one patient, or nobody can tell, for good | do not show it here, warn that documents can be missing, and have somebody move each one: some can be this patient's |

- **Each word is about the `Patient` that carries it, and about no other.** The patients of one
  question can come in different messages, in any order. When you read `open` or `other-patient` at
  one, leave the pseudonym with the patient who has it until a message about that patient comes.
- Every message about such a patient carries an `open` one. **An answer comes once, in the
  message that tells of it.** Of two statements about one pseudonym, the one with the later
  `since` holds. An answer that is undone is `open` again.
- When you lost a message, or an operator passed over one, ask the administrator to send the
  pseudonyms again: `POST /operator/pseudonym-domains/{id}/send`. That states the last word on
  each. A new subscription, and one you enable, starts with it.
- The extension says nothing else of another patient. There can be more than two.

No message is dropped because a subscriber is away. After
`pmir.feed.max_attempts` attempts the subscription's `status` becomes `error`
and its `error` says why, and FerroPIX goes on trying the same message, every
`pmir.feed.max_backoff`. Its later messages wait behind it, those of changes made
meanwhile included, so the subscriber receives everything in the order it
happened. The first message it takes sets the `status` back to `active`. An
enable (`PUT` with `status` `requested`) starts at once with the first message it
did not take. A message can arrive twice when its answer got lost: the
`MessageHeader.id` is then the same.

A subscriber that refuses one message for good holds back the ones behind it. An
administrator sees who is behind with `GET /operator/deliveries`, and can have that
message tried again once the subscriber is repaired, or pass over it with a reason
([The operator API](../operate/operator-api.md)). The subscriber then never
learns of that change. The `feed_recipients` readiness indicator is `degraded`
while anybody is behind; the server stays ready.

The operator API's dependency report names each subscriber with the outcome
of its latest message ([Operations](../operate/operations.md)).

## Subscriptions (ITI-94)

A subscriber holds the `system/Subscription.cruds` scope. A subscription belongs
to the client that made it, the `client_id` of its access token. For any other
client it is not there: a read, an update and a delete answer `404`, as for an id
that names none. A token that names no client cannot make one (`403`). An
administrator gives a subscription to another client, for one that got a new id
([The operator API](../operate/operator-api.md#subscriptions)).

- **Create:** `POST {base}/fhir/Subscription` with a `Subscription` in FHIR
  JSON or XML. It must hold to the Subscription Profile for PMIR
  (`IHE.PMIR.Subscription.Request`, PMIR 1.6.0 §2:3.94.4.1.2.1, the profile
  the `CapabilityStatement` declares): a `message`
  channel, a payload media type, every contact with its system and value,
  and one of the four criteria listed below. FerroPIX activates the
  subscription at once. It answers `201` with the `Location` and the stored
  `Subscription`, now `active`.
- **Read:** `GET {base}/fhir/Subscription/{id}` answers the subscription as
  it stands, with `status` `error` and the latest error text while it does not
  take its messages.
- **Headers:** each entry of `channel.header` is written `name: value`. FerroPIX
  seals the values at rest and answers with the names alone. An update that
  states a name alone keeps its value while the endpoint stays the same, so you
  can write back what you read; with another endpoint, or with no value on
  record, it answers `400`. A header that you leave out is no longer sent. PMIR
  has no credential travel in a subscription (§2:3.94.5): have the operator name
  your endpoint in `[[pmir.feed.consumers]]` instead of stating one here.
- **From before:** a subscription made before v0.0.72 has no client on record.
  Enable it (`PUT` with `status` `requested`) with the endpoint and the headers
  exactly as you stated them, values included, and it is yours. Anything else
  answers `404`, and so does one that has no header with a value, since nothing in
  it shows whose it is. An administrator then gives it to your client.
- **Resuming:** each `Subscription` FerroPIX answers with carries the extension
  `https://ferropix.eu/fhir/StructureDefinition/subscription-resumes` with
  `valueBoolean` `true`. It states that the feed goes on with the first message
  not taken, which PMIR leaves open, so a subscriber can rely on it without
  comparing versions. A Registry without it does not state this.
- **Pseudonyms:** each `Subscription` FerroPIX answers with also carries the extension
  `https://ferropix.eu/fhir/StructureDefinition/subscription-pseudonyms`. Its part
  `carried` is `false` when the feed carries no pseudonyms, and `text` then says so in
  words. Log that text: the messages themselves do not show that pseudonyms are left
  out. When your client may read the pseudonyms of a domain, the text says that too and
  what to ask of the administrator. It names no domain. No text comes with a feed that
  leaves nothing out. Every answer states it (create, read and update), so after the
  administrator changed the list, the next read shows it ([Pseudonyms](pseudonyms.md)).
- **Enable and disable:** `PUT {base}/fhir/Subscription/{id}` with `status`
  `off` disables it, and with `requested` enables it again. A disabled
  subscription is sent nothing: messages that already waited go out once it is
  enabled, and changes made while it is disabled are not kept for it. Any other status is refused.
- **End:** after the moment that the `Subscription.end` you stated names, no change is
  written for your subscription. Messages that already waited still go out, and
  the `status` goes on reading `active`. To be sent nothing at all, delete the
  subscription. To go on, enable it with a later `end`, or with none.
- **Delete:** `DELETE {base}/fhir/Subscription/{id}` answers `204`. When a message that a
  patient was erased still waited, it is not sent any more, and the answer is `200` with an
  `OperationOutcome` that says so. The subscription is gone for every later request, and
  FerroPIX sends it nothing, what waited included. A message that is being sent at that
  moment cannot be called back: when `[[pmir.feed.consumers]]` names you and you answer it
  with a `5xx`, or not in time, it is sent up to `pmir.feed.consumers[].retry.max_attempts`
  times.

The four criteria are:

- `Patient`: every patient;
- `Patient?_id=X`: one person;
- `Patient?organization=X`: the patients of one Organization;
- `Patient?identifier=X`: a FHIR token, by system, value or both.

The channel endpoint must be `https`. Plain `http` on a loopback host is
accepted only under the development profile's `[dev]` table. A criteria
outside the four, a missing channel and any other endpoint are refused with
`400` and an `OperationOutcome`.

Every request writes its BALP record, following PMIR's subscription audit
profiles, before its answer leaves. The operator dashboard counts the
subscriptions in error.
