<!-- SPDX-FileCopyrightText: Cadasto B.V. -->
<!-- SPDX-License-Identifier: BUSL-1.1 -->

# The operator API

The operator API is what the operator console reads: the dashboard, the two
searches, a person with everything the index holds about them, the
identifier domains, the sources, the matching configuration and the audit
trail. It is
mounted under `{base}/operator` when `[operator] enabled = true`, and every
route needs a bearer token with a product scope
([Security](security-and-audit.md)). No specification governs the
API; its shape is FerroPIX's own design.

The documents are JSON, defined once in the `ferropix-operator-api` crate
that the server writes and the console reads, so the two cannot drift apart.
Every answer carries `Cache-Control: no-store`. A refusal is an RFC 9457
problem, `application/problem+json`, whose detail never quotes the request;
[Problem types](problems.md) lists every type with what to do about it.

## Routes

| Route | Scope | Answers |
|---|---|---|
| `GET /operator/overview` | steward | The dashboard: the open queue, the records created and linked in the last 24 hours, the versions fed today, the sources fed today against those admitted, the HL7 v2 messages refused today, the HL7 v2 senders whose last message lagged more than 60 seconds behind its MSH-7, the merges of the last 7 days with their stewards and those undone, the subscriptions in error, the notifications waiting per destination (an endpoint by its host, a consumer by its name), the listeners (the HTTP port and its requests in the last whole minute, the MLLP port, its last message and the senders seen today), the queue depth over 30 days, the feeds per hour by channel over 24 hours and the five oldest open candidates as the queue lists them, with their persons and sources: a view action and a BALP Patient Query record per person shown. |
| `GET /operator/dependencies` | steward | The server (its version, the commit it was built from with that commit's time, and when it started) and the readiness document with the last outcome of every upstream ([Operations](operations.md)). |
| `GET /operator/deliveries` | steward or administrator | The PMIR subscribers and HL7 v2 consumers that do not take their messages, the longest behind first: who, since when, how many messages wait, why the last attempt failed and when the next one is. `next_attempt_at` is absent when a subscriber answered `fatal-error`: that message waits for your `retry` or `skip`. |
| `POST /operator/deliveries/{id}/retry` | administrator | Tries the message that holds a recipient back at once. `204`, or `404` when it holds nobody back. |
| `POST /operator/deliveries/{id}/skip` | administrator | Passes over that message for good, with a `reason`: the recipient never learns of the change it tells of, such as a merge undone, and the next message goes out. The action trail keeps who did it and why. A message that says whose a pseudonym is (`decides` in the list) is not repeated, so its skip also says `load`: `true` sends the subscriber the last word on each pseudonym that was in question, `false` does not. Without it the answer is [`answer-in-message`](problems.md#answer-in-message), `409`. |
| `GET /operator/subscriptions` | administrator | The PMIR subscriptions: the client each belongs to, its address, its `status`, the names of its headers, the pseudonym domain it carries (`pseudonyms_of`) and those its client may read and is not sent (`pseudonyms_left_out`). |
| `POST /operator/subscriptions/{id}/client` | administrator | Gives the subscription to the client `client_id`, with a `reason`. `204`. |
| `POST /operator/subscriptions/{id}/end` | administrator | Ends the subscription, with a `reason`: what waited for it is not sent. `204`. When a message of an [erasure](what-is-kept.md) waited: `200`. `erasures` are the acts whose deletion is still sent, until `sent_until`, 7 days at most. `not_told` are the acts the subscriber is not told of, because it was `off` or the patient stays with other records: tell it yourself (GDPR Art. 19). |
| `POST /operator/search/identifier` | steward | The persons one identifier is cross-referenced to. |
| `POST /operator/search/demographics` | steward | The persons the scorer finds for the fields you know, the most likely first, each with its score and grade. |
| `GET /operator/persons/{id}` | steward | One person: `conflicts`, the domains that give a person one number in which it holds several, each number masked with the domains whose records state it; the identifiers per domain, masked; the source records with their demographics; the history; the pseudonyms, masked. |
| `GET /operator/persons` | steward | A page of every person, the latest change first: its state (`active`, `inactive` when no live record is left, `merged`), the name, birth date and sex the PDQm Supplier serves, its live records and their domains, and when it last changed. `domain` (a system), `state`, `two_numbers=true` and `shared_number` (an id, both below) filter it, `offset` and `limit` (at most 100) page it. Each person shown is recorded as viewed. |
| `POST /operator/persons/filter` | steward | The same page with `text` in the JSON body: a person id's first characters, or words that each start a family or a given name. A name never sits in a URL. |
| `GET /operator/persons/two-numbers` | steward | How many persons hold two different numbers in a domain that gives a person one ([Persons with two numbers](steward-guide.md#persons-with-two-numbers)). It names no person, so it records no view, and it reads every record's current version. |
| `POST /operator/erasures/preview` | `operator.erasure_scope` | Under `profile = "development"` only. What goes with a record when it is erased, by ids alone ([Erasing a person](what-is-kept.md)). `503` without a journal of erasures. |
| `POST /operator/erasures` | `operator.erasure_scope` | Under `profile = "development"` only. Erases one record of a source with what the preview said goes with it. It cannot be undone ([Erasing a person](what-is-kept.md)). |
| `POST /operator/erased-numbers/accept` | steward or administrator | Under `profile = "development"` only. Has an erased number taken again, with a `reason`: the `system`, the `value`, and `taken_for` `another-person` or `same-patient` ([Erasing a person](what-is-kept.md#an-erased-number-that-is-needed-again)). `404` when the number is not refused, `503` without a journal of erasures. |
| `POST /operator/persons/{id}/separate` | steward | Takes one record out of the person into one of its own, with the record's id, the `version` you read and a `reason`, and answers the person it got ([Take one record out](steward-guide.md#take-one-record-out)). `questions` in the answer names the questions it leaves about [whose the results are](steward-guide.md#whose-results): `GET /operator/pseudonyms/questions?ids=` lists them, and until the answer the current pseudonym stays with the person the record left. `400` for the person's only record or a master identity's own, `409` when the record changed or left, and [`later-merge`](problems.md#later-merge) when a later merge has to be undone first. |
| `GET /operator/persons/shared-numbers` | steward | A page of the numbers more than five persons hold, the most held first: the number's id, masked value and domain, how many persons hold it, and when a feed found it ([A number with too many holders](steward-guide.md#a-number-with-too-many-holders)). `offset` and `limit` (at most 100) page it. It names no person, so it records no view. |
| `POST /operator/persons/{id}/reveal` | steward | One identifier or pseudonym of the person unmasked, or that of an open `question` which can be theirs, with your reason: a privacy disclosure. |
| `GET /operator/domains` | steward or administrator | A page of identifier domains by system, with their record count, last feed, creator (none for a domain the file seeds) and whether a shared identifier links two records without a steward (`match_exactly`, true for an authoritative domain). |
| `GET /operator/domains/{id}` | steward or administrator | One domain with its last 20 feeds (time, channel, whether the feed created or revised a record, and the person the record is in) the versions fed on each of the last 30 days, and `unread`: how many of its current records hold a multiple birth (`births`) or a sex (`genders`) the source sent and FerroPIX cannot read. |
| `POST /operator/domains` | administrator | A new identifier domain. |
| `PATCH /operator/domains/{id}` | administrator | A domain renamed, given another Source, or retired. |
| `GET /operator/pseudonym-domains` | steward or administrator | Every pseudonymisation domain by namespace, with its consumers, its creator, the pseudonyms minted in it and its resolutions over 30 days. |
| `GET /operator/pseudonym-domains/{id}` | steward or administrator | One domain with the pseudonyms minted and re-pointed by a merge since the first of the month, and its latest 10 resolutions: time, steward and reason, never a pseudonym or a person. |
| `POST /operator/pseudonym-domains` | administrator | A new pseudonymisation domain whose namespace no identifier domain holds. |
| `PATCH /operator/pseudonym-domains/{id}` | administrator | A domain renamed, given its consumers, or retired, with your reason. `consumer_client_ids` and `reader_client_ids` are given together and take the place of both lists; an empty one leaves none. |
| `POST /operator/pseudonym-domains/{id}/send` | administrator | Sends the pseudonyms that exist to the domain's subscribers once more, with your reason. `202` with the domain: the sender writes them in the background, changes first. |
| `POST /operator/pseudonyms` | steward | Mints the person's pseudonym in a domain when its survivor has none, and says whether it did; the value is shown by a reveal. |
| `GET /operator/pseudonyms/questions` | steward | The pseudonyms that can be of more than one patient, after a record was taken out, a merge was undone or a source corrected the number that put its record into a person ([Whose results](steward-guide.md#whose-results)): the `total` and 50 at most, first those that a patient still has and then the oldest, each with its domain, its last characters, when it was made, the `first` patient and the `others`, each with their masked `numbers`, `aside`, false while it is still named at the first, and `made_for`, `first` or the `person` of one of the others when it was made for that one alone, a hint and no answer. `answered` holds the latest that were left at the first patient, whose `id` takes a new answer. `ids` lists the questions with those ids alone, separated by commas. |
| `POST /operator/pseudonyms/questions/{id}/answer` | steward | `whose` it is, `first`, the `person` of one of the `others`, or `neither` for a mix of more than one or when nobody can tell, for good, and your `reason`. `neither` about a question whose `aside` is false empties the first patient's record until somebody has moved the documents. The answer names the `merge` a revert undoes; there is none after `neither`, nor when the pseudonym already was the first patient's. `409` when it was answered or a patient changed since. |
| `POST /operator/pseudonyms/return` | steward | Gives a patient the pseudonym back that a restored store no longer holds: the domain's `namespace`, the `pseudonym`, the `system` and `value` of an identifier of the patient, and your reason. It answers the person and the merge that a revert undoes, no `merge` when the patient had it already. That answer and `pseudonym-held` say whose the pseudonym is or is not, so each is recorded as a resolution, a privacy disclosure ([Bring pseudonyms back](backup.md#bring-pseudonyms-back)). |
| `POST /operator/pseudonyms/resolve` | steward | The person a pseudonym resolves to, through the merge chain, with your reason: a privacy disclosure. |
| `GET /operator/sources` | steward or administrator | Every system allowed to feed: each FHIR client an issuer lists in its `clients` and each `[[hl7v2.senders]]` entry, with its channel, how it is admitted, the domains that name it, its last activity, its messages today, an HL7 v2 sender's refusals today and its lag (the seconds from its last message's MSH-7 to its receipt), and its health: `no_messages` when the store holds none of it, `quiet` when it has been silent for more whole days (UTC) than at any time between two days it sent on in the 28 days up to its last message, `slow` past 60 seconds of lag, `too_little_history` when it sent on one day alone, else `healthy`. |
| `GET /operator/sources/{id}` | steward or administrator | One source with its day (the messages per hour from midnight UTC, accepted and refused, the trigger events, the median lag, the last refusal and the refusals for an unknown identifier), the settings that admit it with their origin, and its last 20 messages: time, channel, what it asked, its outcome (`applied`, or the HL7 v2 acknowledgment code), and for an HL7 v2 message its control id, trigger event, first error code and lag, and the person its record is in. An HL7 v2 sender's id is its facility and application joined by `.`. |
| `GET /operator/matching` | steward or administrator | The thresholds and automatic linking in effect with where each came from; the blocking keys with the pairs each found in the last 30 days, queued or linked on their score; and every field with its comparator, its `m` and `u` with what each adds to a score when the field agrees or differs, what agrees in part (a similarity range, agreeing initials, a transposed date or a prefix) and where its weights came from. |
| `GET /operator/configuration` | steward or administrator | The running settings as `ferropix config check` renders them, grouped by top-level table: each key with its value written as TOML and where it came from (`file`, `environment`, `default`), the file named once. A secret shows as `***` and a URL with its credentials masked. `[matching]`, `[[domain]]` and `[[pseudonym_domain]]` are left out, since the matching and domain documents carry them. |
| `GET /operator/candidates` | steward | A page of the review queue, `limit` candidates (50 by default, at most 100): the open candidates and the deferred ones whose day has come, the grade first, then the score, then the age, each with the two records' domains and the leading names and birth dates they state now, and in `changed` whether that differs from what was scored. `total` counts every candidate the filters admit, also for a page past the last one. `grade`, `domain` (a system), `older_than_days` and `deferred=true` (the deferred candidates whose day has not come) filter it, `offset` pages it. |
| `GET /operator/candidates/{id}` | steward | One candidate: the score, the grade and the evidence of every field, the two records with their persons' identifiers masked, whether a record of a waiting candidate `changed` since it was queued (the score, the evidence and the records are then the current ones) or is `gone`, the thresholds, whether a link merges two persons and what it would do (the surviving person, the identifiers that move, the domains both persons hold a record in, the authoritative identifiers after it, and in `conflicts` the domains that give a person one identifier and in which the two hold different ones, for which a link is refused with `identifier-conflict`), the other pairs in the queue that hold either record with their score and the fields that differ, and the candidates before and after it in the queue. |
| `POST /operator/candidates/{id}/decide` | steward | Your decision with the two versions you read and your reason: `link`, `not-a-match`, or `defer` with an `until` day after today. |
| `GET /operator/questions` | steward | A page of the messages about another person that wait ([Same patient?](steward-guide.md#same-patient)), `limit` questions (50 by default, at most 100), those that report a death first and then the oldest: the domain, the name, birth date and sex of the patient who has the number and of the person of the message, when it was asked first and last, and how often. `death` is there when what waits reports one, with the `date` it states, to the day. `joined` says that the number was merged into another one, so that only `another-patient` is left, `passed` that it passed on to another patient, with the same one answer left, `whose` that it asks [whose the number is](steward-guide.md#whose-number-is-this), and `lives` that all it asks is whether the patient lives. `answered=true` lists the answered ones, the latest first. |
| `GET /operator/questions/{id}` | steward | One question: the record that has the number with its person's identifiers masked, the person the messages state, the `death` they report, in `stores` the death the number has after `one-patient` (`one`) and after `another-patient` (`another`, where that answer stores what waits), absent where the patient is stored as living, and the `held_death` of the record, the national `numbers` of both, masked, with whether they are the `same`, each message with its moment, its channel, the `demographics` and the `death` it states itself, and its `kinds` (`death`, `lives` when it says that a patient lives whom the record or another message that waits has as dead, `correction` of a name, the birth date or the sex, `address` for an address or a contact point, and `other` when it is none of these), in `passed` whether the number of an open question passed on to another patient, so that only `another-patient` is left and a change of the former patient has to be sent again with the days they had it, in `passes_on` whether `another-patient` gives the number to a new record with what waits, so that `neither` can be answered too, in `lives` whether all that is asked is [whether the patient lives](steward-guide.md#same-patient), in `joins` the other persons who have a national number the messages state, whom `one-patient` can join (the names of their `sources`, how many `records` they have, and whether both persons have `pseudonyms` in one domain), and after `one-patient` the patient of before, with `changed` when the record changed since, so that it cannot be undone. `404` once the number was removed. |
| `POST /operator/questions/{id}/answer` | steward | Your `verdict`, `one-patient`, `another-patient` or, when `passes_on` is set, `neither`, which stores nothing and leaves the number with its patient, with the `version` of the record and the id of the last `message` you read, and your `reason`. `409` when either changed since or `neither` cannot be answered, [`still-one-person`](problems.md#still-one-person) when another patient's record would stay in the person, and [`message-refused`](problems.md#message-refused) or [`retired`](problems.md#retired) when a message is not taken any more: nothing is changed then. `written` is `false` when what waited was older than what the source sent since, so that nothing changed, and after `neither`. |
| `POST /operator/questions/{id}/undo` | steward | Takes the answer back, with the `version` you read and your `reason`. `409` after `one-patient` once the source changed the record, after `neither` and after an `another-patient` that gave the number to a new record, and [`still-one-person`](problems.md#still-one-person) when another patient's record would stay in the person. |
| `GET /operator/merges` | steward | A page of the merges, the newest first: both persons with their name, birth date and sex, the kind (`steward`, `source`, `deterministic`, `probabilistic`), who made it and when, whether it stands, and whether it is the survivor's latest, the one a revert may undo. `kind`, `actor` and `state` (`active`, `undone`) filter it. Each person shown is recorded as viewed. |
| `POST /operator/merges/filter` | steward | The same page with `text` in the JSON body: a merge's or a person's id prefix, or name words. |
| `GET /operator/merges/{id}` | steward | One merge: its reason, the pair it settled with its score, its request id, the undo when there was one, the identifiers it moved (masked), the survivor's identifier count, the pseudonyms that resolve to the survivor, the notifications its transaction wrote while the outbox keeps them, and the open pairs it closed. |
| `GET /operator/merges/preview` | steward | The whole effect of merging `merged` into `survivor`, or of reverting the merge `revert`, written nowhere: both persons with their versions, name, birth date, sex and identifiers (masked), in `conflicts` the domains that give a person one identifier and in which the two hold different ones, the identifiers that move (masked), the pseudonyms that resolve to the other person, the PMIR subscriptions told and the candidates the merge closes; for a revert, the reason the merge was made, the later merge to revert first, when there is one, in `stays` the identifiers that arrived during the merge and stay with the survivor (masked), and in `removes` the ones FerroPIX knows from the merge message alone, which the revert removes (masked). `merged` is absent for a source's merge that joined no two persons. |
| `POST /operator/merges` | steward | Merges `merged` into `survivor` with both versions you read and your reason. A version is an opaque digest of one person and its records, never a time: send back the text the preview gave, and `409` means that person is another one or changed since, or, as `identifier-conflict`, that the two hold different identifiers in a domain that gives a person one. |
| `POST /operator/merges/{id}/revert` | steward | Reverts the merge with the survivor's version you read and your reason. `questions` in the answer names the questions it leaves, as for `separate`. |
| `GET /operator/actions` | steward | A page of the audit trail, the newest first. |
| `POST /operator/actions/export` | steward | The same filter answered as CSV. |

Every route in the table is served: the server refuses to start when a row
of the guard's table has no handler, and names the row.

## Deciding a candidate

A decision names the versions of both records you read. When the candidate
was decided by someone else, or a feed changed either record since, the
server answers `409` and decides nothing: read the candidate again and
decide on what it says now. A `link` of two records in two persons merges
the persons, the older surviving, and every candidate between them closes
as linked. A `not-a-match` keeps the pair out of the queue until either
record's demographics change; a feed that changes only an identifier leaves
it out. A `defer` takes the pair out of the queue until the day you name,
when it comes back in its place. Nothing a decision does deletes a row.

## Merging and unmerging

Read the preview first: it names both persons with their versions, and a
merge or a revert carries those versions back. When either person changed
since, a link opened or closed or a record fed, the server answers `409` and
changes nothing: read the preview again. A merge moves every record of the
merged person onto the survivor and closes the candidates between the two
as linked. Only the latest merge into a survivor can be reverted, so merges
unwind in order: a revert of an earlier one is `409`, and its preview names
the merge to revert first. A revert moves the records back and makes the
merged person active again; the merge row stays, marked reverted.

## Identifiers stay off the URL and out of the answer

A search that carries an identifier is a `POST` with a JSON body, so the
value never sits in a URL, a proxy log or a browser history; a `GET` on a
search route answers `405`. A body is read only as `application/json`
(`415` otherwise), and a body that is not the route's document answers `400`
without saying which value failed.

An identifier in an answer is masked: its `last` field holds its last three
characters, never more than half of the value (`"last": "123"`), and nothing
else of it. The server opens a sealed identifier only to mask it, and the
unmasked value does not leave the server. The one identifier a URL carries
is the person id FerroPIX minted.

## Revealing an identifier

`POST /operator/persons/{id}/reveal` takes the handle the person document
gave the identifier or pseudonym, your reason and how long the console
should show the value:

```json
{"target": {"record": "0192..."}, "reason": "the patient asked at the desk", "seconds": 15}
```

The target is `{"record": id}` for a record's own identifier, `{"carried":
id}` for an authoritative identifier the person's records carry, or
`{"pseudonym": domain-id}` for the person's pseudonym in a
pseudonymisation domain. It must belong to the person: any other answers
`404`. The reason is required, at most 500 characters (`400` otherwise).

A reveal is a privacy disclosure. The server writes a `reveal` steward
action, naming you, the person, the record and the domain but never the
value, and a BALP Privacy Disclosure record (BALP 1.1.4 §3:5.7.7) with the
person as its subject and your reason as a detail, in one transaction.
Only once both are stored does it answer the value, once, with
`Cache-Control: no-store`, beside the domain's system and the seconds to
show it: 15 by default, never more than 30. Looking again is another
reveal. The value never reaches a log line.

## Writing identifier domains

Behind the administrator scope, `POST /operator/domains` adds a domain:

```json
{"system": "urn:oid:2.999.1.9", "name": "Clinic", "kind": "local", "identifier_type": "PI", "source_client_id": "clinic-feed", "reason": "a new clinic"}
```

The system is an absolute URI no other domain holds (`409` otherwise), the
kind is `local` or `authoritative`, `identifier_type` is one of the codes
`[[domain]]` takes (see the configuration reference), `sensitive` defaults to
`true`, `time_zone` is the IANA name of the zone the dates of its numbers are days in,
such as `Europe/Amsterdam` (`400` for another text, and none when absent), and the
Source must be a client a `[[trust.issuer]]` lists in its `clients`
(`422` otherwise); a Basic user is never one. The answer is `201` with the domain.

`PATCH /operator/domains/{id}` takes `name`, `source_client_id`, `time_zone` and
`retire`, any of them, and a required `reason`. `"time_zone": null` takes the time zone
away. A change of it counts for the messages after it. A number the store holds keeps the
moment it had, and `moments_kept` in the answer says how many of them have a first or a
last day to come. When that is not 0, have your sources send those patients again. Until
then a number read in a zone too far east starts too early, and one read in a zone too far
west stops too late. A retired domain answers as
unknown everywhere and stays retired: a change to it answers `409`. Each
write is a `domain-create` or `domain-update` steward action with a BALP
record, and the guard takes the new Source the moment the write commits:
the new Source can feed at once, and the old one is refused.

## Searching

`POST /operator/search/identifier` takes `{"system": "...", "value": "..."}`.
Without `system` it asks every domain that is not retired, in one request
with one entry in the audit trail for each person found. A person is listed
once, and `found_in` names the domains the identifier is theirs in.
The value is normalised by its domain's rule and found by its HMAC, as a PIX
query finds it, so no sealed value is opened to search. An authoritative
identifier that no Source feeds, such as a BSN the records carry, finds the
persons whose current records carry it; when two persons carry it, both are
listed. A domain the index does not know, or has retired, answers `422`.

`POST /operator/search/demographics` takes any of `family`, `given`,
`birth_date`, `gender` and `postal_code`, at least one, and runs the scorer
over the blocking keys as `$match` does ([Matching](matching.md)). A search
without a family name and a birth date, and without a postal code and a full
birth date, finds nobody whoever is held, so it is refused with
[`too-few-fields`](problems.md#too-few-fields). `few_fields` in the answer says
that the search stated fewer than three fields, so the match rests on little.

Both take `offset` and `limit` (20 by default, at most 50) and answer
`total`, `offset`, `next` when more persons follow, and the persons of the
page.

## Paging

Every list is bounded. The domains page by system: pass the `next` of one
page as `after` for the following one (`limit` 50 by default, at most 200).
The trail pages by `offset` and `limit` (50 by default, at most 200), the
newest first, and every page carries `total`, the actions the filter
matches. An export answers at most 10,000 actions and, when more follow,
names its last action in its `x-ferropix-next` header: post that id as
`before` for the rest, which an action made meanwhile does not move.

## Subscriptions

A PMIR subscription belongs to the client that made it, and that client alone
reads and changes it ([PMIR](../integrate/pmir-registry.md#subscriptions-iti-94)).
`GET /operator/subscriptions` lists first the ones that belong to nobody: they were
made before v0.0.72 and their subscriber has not enabled them since. Their messages
go on. Where `claimable` is `true`, ask the subscriber to enable the subscription as
it was made. Where it is `false`, it waits for you: no header value shows whose it
is, so give it to the `client_id` of the subscriber's access token. Check first whose
address it is: the client you name reads and changes the subscription from then on.
No answer shows the value of a header.

A subscriber that is answered `404` for its old subscription may make a new one, as
FerroBRIDGE and FerroEHR do. The old one then goes on beside it, and every change
arrives twice, each subscription in its own order. The list shows both with the same
`endpoint`. End the old one, but first read `GET /operator/deliveries`: while the old
one is listed there, messages still wait for it, and ending it drops them. The new one
holds only the changes made after it, so a merge among them would be lost. Wait until
the old one is gone from that list.

## The audit trail

`GET /operator/actions` filters by `actor`, `kind`, `person` (a person id),
`from` and `to` (RFC 3339 instants) and `before` (only actions older than
the action with this id), each in the query; the actor is a
steward or a Source's client id, never a patient value. Each action names
its kind, who acted, whether a `person` at the operator API did it or the
`system` on a Source's feed (`by`), when, the person (and in `second_person` the
other one of a pair kept apart, which the `person` filter finds too), record, candidate or merge it
concerns, the reason given and the request id. The kinds a feed records
are `feed`, `link`, `merge`, `auto-link`, `candidate`, `withdraw-pair`, `remove` and
`resolve-duplicate`. The operator API records `link` and `merge` too, with the
steward's reason, and `one-patient`, `another-patient`, `one-patient-undo`,
`another-patient-undo`, `neither-patient`, `not-a-match`, `defer`, `unmerge`, `separate`, `view`, `reveal`,
`export`, `domain-create`, `domain-update`, `pseudonym-domain-create`,
`pseudonym-domain-update`, `pseudonym-domain-send`, `pseudonym-mint`,
`pseudonym-return`, `pseudonym-place`, `pseudonym-resolve`, `retry-delivery`, `skip-delivery` `erase` and `erased-number-accept`. An action names the identifier domain it wrote or whose
identifier it revealed, and the pseudonymisation domain whose pseudonym it
revealed.

`POST /operator/actions/export` takes the same filter as a JSON body and
answers `text/csv` as an attachment. A cell a spreadsheet would read as a
formula starts with `'`.

## What each route records

| Route | Steward action | BALP record |
|---|---|---|
| `GET /operator/persons/{id}` | `view` | Patient Read |
| either search | `view` of each person on the page, none when it finds no one | one Patient Query record per person found, or one Query record when none was, with the raw request |
| `POST /operator/persons/{id}/reveal` | `reveal` | Privacy Disclosure at the source |
| `POST /operator/actions/export` | `export` | an Export event |
| `GET /operator/candidates` | `view` of each person the page shows, none for an empty page | one Patient Query record per person the page shows, or one Query record when it shows none, with the raw request |
| `GET /operator/candidates/{id}` | `view` of each of the two persons and of the person of each other pair it names | a Patient Read of each of the two persons |
| `POST /operator/candidates/{id}/decide` | `link`, `not-a-match` or `defer`, with your reason | a Patient Update of the person the records end in |
| `GET /operator/questions` | `view` of the patient who has each number, and nothing of the person of the message, who is in no index | one Patient Query record per patient the page shows, or one Query record when it shows none |
| `GET /operator/questions/{id}` | `view` of the patient who has the number, and of each person `joins` counts | a Patient Read of each of them |
| `POST /operator/questions/{id}/answer` | `one-patient`, `another-patient` or `neither-patient`, with your reason | a Patient Update of the person the record is in |
| `POST /operator/questions/{id}/undo` | `one-patient-undo` or `another-patient-undo`, with your reason | a Patient Update of the person the record is in |
| `GET /operator/merges/preview` | `view` of each of the two persons | a Patient Read of each of the two persons |
| `POST /operator/merges` | `merge`, with your reason | a Patient Update of the survivor |
| `POST /operator/merges/{id}/revert` | `unmerge`, with your reason | a Patient Update of the person the revert reactivates |
| `POST /operator/erasures/preview` | none | a Read of the erasure, with the id of the record |
| `POST /operator/erasures` | `erase`, which names nobody | a Delete with the ids of the records, the act, the number of its line, the ground, the case number and who was not told, and a Delete of each subscription it ended |
| `POST /operator/erased-numbers/accept` | `erased-number-accept`, with your reason | an update that names the number, whom it is for and the number of its line, and no patient |
| `GET /operator/pseudonyms/questions` | `view` of each patient a question names | one Patient Query record per patient the page shows, or one Query record when it shows none |
| `POST /operator/pseudonyms/questions/{id}/answer` | `pseudonym-return` when a patient gets the pseudonym, else `pseudonym-place`, with your reason | a Patient Update of each patient the question names, and a create for each who gets a pseudonym, never the value |
| `POST /operator/persons/{id}/separate` | `separate`, with your reason | a Patient Update of each of the two persons |
| `POST` and `PATCH /operator/domains` | `domain-create`, `domain-update` | a create or update of the domain, naming no patient |
| `POST` and `PATCH /operator/pseudonym-domains`, `POST …/send` | `pseudonym-domain-create`, `pseudonym-domain-update`, `pseudonym-domain-send` | a create or update of the domain, naming no patient |
| `POST /operator/pseudonyms` | `pseudonym-mint` | a create that names the patient and the domain, never the value |
| `POST /operator/pseudonyms/resolve` | `pseudonym-resolve`, with your reason | Privacy Disclosure at the source |
| `POST /operator/deliveries/{id}/retry` and `/skip` | `retry-delivery`, `skip-delivery` with your reason | an update of the waiting message, naming no patient |

The server stores the BALP record before it sends the answer, and answers
`503` with the problem [`audit-unavailable`](problems.md#audit-unavailable)
when it cannot. A read that shows a person writes its `view` steward
action before its BALP record, one per person shown. The dashboard, the
domain and source reads, the matching configuration and the trail name no
patient and record nothing.

## Sources and configuration are set in the file

FerroPIX keeps no configuration store. A source is admitted by the file:
an issuer's `clients` or an `[[hl7v2.senders]]` entry. The
matching settings are read from `[matching]` at start. So the operator API
shows both read-only, and you change them in the file; a change takes effect
at the next start. An environment variable `FERROPIX__…` wins over the file,
and the configuration document says which setting it set.
