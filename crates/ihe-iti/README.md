<!-- SPDX-FileCopyrightText: Cadasto B.V. -->
<!-- SPDX-License-Identifier: MIT OR Apache-2.0 -->

# ihe-iti

The IHE IT Infrastructure (ITI) identity profiles in Rust: one crate for the
technical framework, with a feature per profile. It is published from
[FerroPIX](https://github.com/FerroHEALTH/FerroPIX), the FerroHEALTH Master
Patient Index, which adds the server sides of the profiles as features.

| Feature | Profile | Transactions |
|---|---|---|
| `pixm` | Patient Identifier Cross-reference for Mobile | ITI-83 |
| `pdqm` | Patient Demographics Query for Mobile | ITI-78, ITI-119 |
| `mcsd` | Mobile Care Services Discovery | ITI-90, ITI-91 |
| `pmir` | Patient Master Identity Registry | ITI-93, ITI-94 |
| `xcpd` | Cross-Community Patient Discovery | ITI-55 |
| `soap` | The SOAP 1.2 envelope reader of ITI TF-2 Appendix V, with no profile, and the HTTP post the envelope travels on: what `xcpd` sends and reads its messages through, and what another crate's Appendix V transaction sends and reads its own through, its body read by a visitor it supplies | Appendix V |
| `balp` | The BALP `AuditEvent` each FHIR profile above defines for its transactions, recorded on the audit trail of [`ihe-atna`](https://crates.io/crates/ihe-atna): the client side's, and the PIXm Manager's and the PDQm Supplier's from a `received::Received` request | ITI-83, ITI-104, ITI-78, ITI-119, ITI-90, ITI-91, ITI-93, ITI-94 |
| `atna` | The ITI-55 DICOM audit message of `xcpd`, in `ihe-atna`'s ATNA model, with no FHIR model | ITI-55 |
| `rest` | The FHIR R4 search value escaping and the JSON media types of an answer every FHIR client here shares, with no FHIR model: what the NVI client of `nl-generic-functions` reads its answers with too | FHIR R4 search, HTTP |
| `outbound` | The send every client goes through, over the `OutboundClient` of [`ferrohealth-smart`](https://crates.io/crates/ferrohealth-smart) that an endpoint table builds, with no FHIR model: what the clients here and the NVI and Mitz clients of `nl-generic-functions` send through | ITI-72 |
| `pixm-source` | The Patient Identity Source side of PIXm: the HTTP client of the Patient Identity Feed | ITI-104 |
| `pixm-server` | The Patient Identifier Cross-reference Manager side of PIXm, typed, with no store and no HTTP server | ITI-83, ITI-104 |
| `pdqm-server` | The Patient Demographics Supplier side of PDQm, typed, with no store and no HTTP server | ITI-78, ITI-119 |
| `pmir-server` | The Patient Identity Registry side of PMIR, typed, with no store and no HTTP server | ITI-93, ITI-94 |

The crate depends on no application, so a federation gateway, a master patient
index or any other caller can use it as it is. Only the `soap` and `xcpd`
features may carry the SOAP 1.2 stack and only `xcpd` the HL7 v3 and SAML XUA
stack; a build without them compiles none of it.
The profiles are published at <https://profiles.ihe.net/ITI/>.

## Endpoint tables and access tokens (IUA ITI-72)

Every client (`PixmClient`, `PdqmClient`, `McsdClient`, `PmirSubscriber`,
`XcpdClient`) is built from the
`ferrohealth_smart::client::outbound::OutboundClient` its endpoint table
builds, the one outbound client of the FerroHEALTH products: the base URL,
the TLS and client certificate, the timeouts, no redirect, the `retry` table
and the credential every request carries. `PixmClient::new(client)` reads
the FHIR base from the table's `url`; `XcpdClient::new(client)` posts only to
a gateway on that URL's origin.

The credential is HTTP Basic, or the OAuth 2.0 client credentials token of
`[<lane>.credentials.oauth]`, incorporated in the `Authorization` header as
IUA ITI-72 §3.72.4.2 asks: as a bearer token, or for a grant bound to a
`DPoP` key as a `DPoP` token with a proof of the request (RFC 9449 §7.1),
whose `htu` holds no query, so no patient identifier or search criterion
reaches it. A `401` that demands a `DPoP` nonce keeps the token, so the one
resend carries a proof with the nonce (§9); any other `401` drops the refused
token, so the one resend carries a new one (§3.72.4.3). A token that cannot
be obtained is the client's `Unauthenticated` error, whose source is the
outbound client's `SendError`, and nothing is sent. The timeout a call takes
bounds every try the `retry` table allows, the waits between them and the
reading of the answer.

## PIXm (`pixm`)

`ihe_iti::pixm::PixmClient` is the Patient Identifier Cross-reference
Consumer of ITI-83 (PIXm 3.1.0): `GET [base]/Patient/$ihe-pix` with one
`sourceIdentifier` and any number of `targetSystem` domains, read into a
cross-reference, the profile's not-found answer, or a typed error. A client
built with `.invoked_by(Invocation::Post)` posts the same parameters in a
`Parameters` body to `[base]/Patient/$ihe-pix` instead (FHIR R4 Operations
§3.2.0.1), so the source identifier is in no request URL; ITI-83 prescribes
the `GET`, the default, so post only to a Manager that accepts it. A `404` is
"patient unknown" only when its `OperationOutcome` carries a `not-found` issue,
so an outage or a misrouted request is never mistaken for a patient with no
identifiers. Every answer is held to the `$ihe-pix` `OperationDefinition`: the
two out parameters, an assigning authority on each identifier, identifiers only
from the domains asked about, and never the source identifier itself.

Identifier values travel in `secrecy::SecretString`, with redacted `Debug` and
no `Display`, and no error carries a value, the request URL or body, or the
Manager's free text. The outbound client follows no redirect, so the source
identifier goes nowhere the base does not name. The client's `Debug` shows
its URL with the userinfo replaced by `***` and whether it carries a
credential, never the credential.

## PIXm Patient Identity Source (`pixm-source`)

`ihe_iti::pixm::source::PixmSourceClient` is the Patient Identity Source of
ITI-104 (PIXm 3.1.0), built from an endpoint table like every other client.
`feed` sends Add or Revise Patient, the conditional update
`PUT [base]/Patient?identifier=system|value` with the Patient as it now
stands; `resolve_duplicate` sends the same update on the subsumed identifier,
its Patient carrying a `replaced-by` link to the survivor in the same domain;
`remove` sends Remove Patient, the conditional delete on the identifier. A
Patient that breaks the PDQm Patient profile's constraints or does not carry
the identifier the message names is refused before anything is sent.

The answers are FHIR R4's conditional update and delete: `Fed::Created` for
a `201`, `Fed::Updated` for a `200`, each with the `Location` the Manager
named and the warnings it answered beside the success (`Receipt::warnings`: the
issue type and the place of the identifier or the link it is about, never its
value),
`Removed::Deleted` for a `200` or `204` and `Removed::Accepted` for a
`202`. A `412` is `SourceError::NotSelective`, every other answer
`SourceError::Rejected` with its status and the issue types of its
`OperationOutcome`, so a refusal or an outage never reads as an applied
message. No error carries an identifier, a demographic or the Manager's
free text.

## PDQm (`pdqm`)

`ihe_iti::pdqm::PdqmClient` is the Patient Demographics Consumer of ITI-78
(PDQm 3.2.0): a `POST [base]/Patient/_search` with the criteria of a
`PatientQuery` (every Patient search parameter ITI-78 names, with `:exact` on
the string ones), read into a page of matching Patients with the `total`, each
match's `fullUrl`, `search.score` and `match-grade`, the warnings of any
`OperationOutcome` entry, and the `next` link that `next_page` follows on the
Supplier's own origin. No match is a `total` of `0`; a `404` is "identifier
domain not recognised" only when the query names a domain and the
`OperationOutcome` carries a `not-found` issue. Every answer is held to the
Query Patient Resource Response Message profile: a `searchset` with a
`total`, and a `fullUrl` on every entry. The Patients are decoded as FHIR R4,
not held to the PDQm Patient profile, as the profile asks of a Consumer.

`retrieve` reads one Patient by its resource id as it stands now (ITI-78,
§2:3.78.4.3), `None` when the Supplier has none. A merged Patient is `active`
false, and `replaced_by` names what replaced it when the Supplier says so. A
search keeps the survivor a Supplier includes beside a merged match apart from
the matches, in `included`.

The same client is the Consumer of ITI-119, Patient Demographics Match:
`match_patient` posts a `MatchInput` (the input Patient's identifiers, with
`onlyCertainMatches` and `count` when set) in a `Parameters` resource to
`[base]/Patient/$match`, and reads the Match Output Bundle into the matched
Patients, most likely first, each with its `fullUrl`, its score between 0
and 1 and its `match-grade`. No match is an answer with no Patient. An
answer is refused when a Patient entry lacks its search mode `match`, its
score or its grade, or when a `200` carries an `OperationOutcome` of
`error` or `fatal` severity.

The criteria travel in the request body, so no URL carries them. They, every
matched Patient and every page link redact their content in `Debug`, with no
`Display`, and no error carries a value, a URL or the Supplier's free text.
The client's `Debug` shows its URLs as the PIXm client's does.

## mCSD (`mcsd`)

`ihe_iti::mcsd::directory::Directory` reads the `Organization` and `Endpoint`
resources a care services directory publishes (mCSD 4.0.0) from one FHIR R4
JSON `Bundle` of type `collection` or `searchset`. It resolves the references
between them inside the Bundle as FHIR R4 §2.36.4.1 does: a relative
`[type]/[id]` against the root of the referring entry's REST `fullUrl`, an
absolute reference against an entry's `fullUrl`. A reference it cannot
resolve is reported as outside the Bundle, never guessed. It refuses an entry
of another resource type, a resource with a `modifierExtension`, and a
repeated `fullUrl` or logical id. Each resource stays as `fhir-types` decodes
it, with accessors for what addressing reads; what a caller accepts as a
connection type, a status or an identifier is the caller's policy. The
`Debug` of an entry shows its `fullUrl`, and an endpoint's `address`, with the
userinfo and the query replaced by `***`, and leaves out an endpoint's
`header` list.

`ihe_iti::mcsd::client::McsdClient` asks a directory over HTTP. `find` is
ITI-90, Find Matching Care Services: `GET [base]/Organization` or
`GET [base]/Endpoint` with the search parameters you give, answered with a
`searchset` Bundle. `updates` is ITI-91, Request Care Services Updates:
`GET [base]/[type]/_history?_since=[instant]`, answered with a `history`
Bundle, newest version first, a deletion as a `DELETE` entry. Both follow
every `next` link on the directory's own origin and return the `Date` the
directory stamped its first page with, as written. Every walk draws on a
`budget::Budget`: one deadline for the whole walk, and caps on the pages,
the answer bytes and the entries it reads (by default 200 pages, 64 MiB and
50,000 entries). Running out of any of them is an error, never a shorter
answer. A status other than `200`, an answer that is not the interaction's
Bundle, a match of another type and a page link to another origin are errors
that carry no URL and no text of the directory's.

`ihe_iti::mcsd::replica::Replica` holds a directory's `Organization`s and
`Endpoint`s in a `Scope` (every resource, or those carrying an identifier in
a system you name), read with ITI-90 and kept in step with ITI-91 from an
instant you choose, usually from the `Date` it keeps of its last read. The
newest version of each resource wins, a deletion or a version that leaves
the scope removes it, and a refresh with no instant reads everything again.
A refresh returns a new replica and leaves the old one as it was, and
`directory` answers the content as a `Directory`.

## PMIR (`pmir`)

The Patient Identity Subscriber and Patient Identity Consumer sides of PMIR
1.6.0. `ihe_iti::pmir::PmirSubscriber` is ITI-94, Subscribe to Patient
Updates: it creates a `Subscription` at the Patient Identity Registry from a
`SubscriptionRequest` (the criteria the Registry must accept, and your
channel endpoint), reads its status, enables and disables it, and deletes it.
`ihe_iti::pmir::subscription::Subscribed::at` rebuilds the handle from the
`Location` you stored, refusing one off the Registry's base, so a subscriber
that keeps no state between requests can read or delete its subscription. `ihe_iti::pmir::feed::Feed::read`
is the Consumer side of ITI-93, Mobile Patient Identity Feed: it reads a
message the Registry sends to your channel into typed creates, updates,
deletes and merges, refuses one that departs from the PMIR profiles, and
`acknowledgement` writes the response message. The feed keeps the resource
ids, the identifiers with their types, `active` and every link (`feed::Link`, its
FHIR R4 `link-type` and the other reference). `PatientIdentity::demographics`
hands over the names, the birth date and the administrative gender; every other
demographic is dropped as it reads. Each id, value and text is in a
`secrecy::SecretString`. It refuses
a created, updated or merged Patient that omits `active`; no type has `Display`, and no error
carries a value, a URL or the Registry's text. PMIR leaves the
authentication of the Registry to your channel to the two parties, so your
code authenticates each message before it reads it.

## The server sides (`pixm-server`, `pdqm-server`, `pmir-server`)

Each server side is the profile's request readers and answer writers, with
no store, no matching and no HTTP framework, so any server can put them on
its own stack: you hand a reader the query string, the media type and the
body, and send the `ihe_iti::server::answer::Answer` it or a writer returns,
its status and its resource encoded by `encode`. Every server reads and
writes FHIR JSON and FHIR XML, as the profiles require;
`ihe_iti::server::format::Format` names the encoding of a body from its
`Content-Type` and of the answer from `_format` and `Accept`. Every refusal
is an `Answer<OperationOutcome>` whose diagnostics are fixed text, so no
outcome quotes the request. Identifiers and demographics travel in the
client sides' redacting types, and no type has `Display`.

- **`pixm-server`, the PIX Manager:** `pixm::server::query::PixQuery` reads
  `$ihe-pix` from the query of the `GET` ITI-83 prescribes or from the
  posted `Parameters` (FHIR R4 Operations), refusing a second
  `sourceIdentifier`, a token without a system and a parameter the
  operation does not define; `pixm::server::answer::cross_references`
  writes the `Parameters` answer, leaving out the source identifier and the
  domains not asked for; `pixm::server::Refusal` writes the three failures
  ITI-83 names. `pixm::server::feed::Feed` reads the ITI-104 conditional
  update on `Patient?identifier=system|value`, held to the PDQm Patient
  profile and to the identifier of the condition, as an add or revise or,
  with a `replaced-by` link, a duplicate resolved; `feed::Removal` reads the
  conditional delete.
- **`pdqm-server`, the Patient Demographics Supplier:**
  `pdqm::server::search::PatientSearch` reads every ITI-78 search parameter,
  with `:exact`, AND and OR, and the domain filter, drops a parameter or a
  modifier it does not support and says so, and writes the `self` link of
  what it respected; `pdqm::server::searchset::searchset` writes the
  `searchset` Bundle with its `total` and paging links, the identifiers
  pruned to the domains asked for. `pdqm::server::matching::MatchRequest`
  reads the `$match` input `Parameters` or a bare `Patient`, and
  `matching::match_set` writes the Match Output Bundle, most likely first,
  each entry with its `search.score` and `match-grade`, honouring
  `onlyCertainMatches` and `count`. `pdqm::server::Refusal` writes the
  unrecognised domain of Case 4 and the missing Patient of a retrieve.
- **`pmir-server`, the Patient Identity Registry:**
  `pmir::server::feed::FeedMessage` reads an ITI-93 feed message in FHIR
  JSON or XML, held to the PMIR Bundle, `MessageHeader`, history Bundle and
  merged Patient profiles, into creates, updates, deletes and merges that
  keep their Patients; `feed::response` writes the response message, `ok`
  or `fatal-error` with a contained `OperationOutcome` correlating each
  refused entry, such as the `405` of an unmerge, and
  `feed::response_with_warnings` adds what the Registry did not keep of an
  entry it applied, as issues of severity `warning` that leave the code `ok`.
  `pmir::server::subscription::RequestedSubscription` reads an ITI-94
  `Subscription` with one of the four criteria, and `Criteria::matches`
  says whether a Patient falls under it. `pmir::server::notification::message`
  builds the ITI-93 message for a subscriber, which `pmir::feed::Feed` reads.

## XCPD (`xcpd`)

`ihe_iti::xcpd::XcpdClient` is the Initiating Gateway of ITI-55, Cross
Gateway Patient Discovery (ITI TF-2 §3.55, Revision 20.1): a
`PRPA_IN201305UV02` in a SOAP 1.2 envelope with the WS-Addressing headers of
Appendix V, posted to one Responding Gateway, which asks by the shared
patient identifier alone (the identifier mode of §3.55.1, no demographics).
The answer reads into a `Discovery` for Cases 1 to 4 of §3.55.4.2.3, each
match with the `homeCommunityId` that holds it, or a typed error for Case 5,
a SOAP fault, a status with no answer, a timeout, and any answer that does not
hold to the transaction: a `RelatesTo` naming another request, a match with no
community, a `NF` with matches, a document type declaration. Only the
synchronous exchange with an immediate response is offered.

A `RespondingGateway` is `https` only, since the request carries the
patient identifier and any XUA assertion; `unencrypted_for_development`
admits `http` for development and tests. The endpoint table of the
`OutboundClient` you build the client from carries the mutual TLS of the
ATNA Secure Node the actor is grouped with, and a gateway off the origin of
its `url` is refused before anything is sent.

The crate signs nothing. `XuaAssertion` holds a SAML 2.0 assertion your
identity provider signed, checked to be exactly one `saml2:Assertion`
element that declares every prefix it uses, and the client sends its bytes
unchanged in a WS-Security header. The patient identifier, every identifier
an answer returns, and the assertion redact their content in `Debug`, and no
error carries a value or the gateway's free text.

`XcpdClient::audited` hands the ITI-55 Initiating Gateway audit message of
every exchange (§3.55.5.1.1) to an `AuditRecorder` you route to your ATNA
audit repository; the client awaits `record` before it returns the answer.
The message carries the query parameters, which name the patient, as a
`SecretString`. A message the recorder refuses fails the discovery with
`XcpdError::Audit`, so no answer is used without its audit. With `atna`,
`AuditEvent::message` writes it as the DICOM PS3.15 audit message the
Initiating Gateway's table fills, in `ihe-atna`'s ATNA model.

`ihe_iti::xcpd::responding` is the Responding Gateway's side of ITI-55.
`responding::query::read` reads a `PRPA_IN201305UV02` from its SOAP 1.2
envelope in any of the three modes of §3.55.1: the WS-Addressing
`MessageID`, a non-anonymous `ReplyTo` (an asynchronous exchange), the
`CorrelationTimeToLive`, the sender's and the target community, the
reverse-query assigning authority, the `responsePriorityCode` and every
parameter of Table 3.55.4.1.2.2-1. It refuses a request that names neither an
identifier nor a name and a birth time, with a typed `Refusal` that quotes
nothing. `responding::answer::envelope` writes the `PRPA_IN201306UV02` of
the case your matcher decided (Cases 1 to 5 of §3.55.4.2.3): one
`RegistrationEvent` per match with the custodian's `homeCommunityId` and
the Health Data Locator code, the `DetectedIssueEvent` of a request for more
attributes or of an error, the `RelatesTo` of the request and the copy of its
query. `answer::deferred_refused` writes the `NS250` acknowledgement of a
Deferred request you do not take, and `answer::fault` a SOAP 1.2 fault.
`responding::audit::RespondingAuditEvent` is the Responding Gateway audit
message (§3.55.5.1.2); with `atna` its `message` writes the DICOM audit
message. Matching, and the asynchronous exchange on the `ReplyTo`, are the
deployment's.

The XML is read and written with `quick-xml`, which the FHIR features
compile already through `fhir-types`; `xcpd` adds only `uuid` for the
message ids and `jiff` for the creation time, and no other feature but
`balp` and `atna`, which write timestamps too, compiles either.

## Whom an exchange is made for

`PixmClient::cross_reference`, the `PdqmClient` searches, pages and
matches, and `XcpdClient::discover` each take an `ihe_atna::user::OnBehalfOf`,
the user model the audit trail shares:
the `User` an OAuth 2.0 access token names (its `iss`, `sub`, `client_id`,
`aud` and purposes of use), or `System` for an exchange the client's own
system makes. An audited exchange's record names the user: the `AuditEvent`
of the `balp` feature carries the BALP `agent:user` and an Application agent
with the `client_id` (PIXm §2:3.83.5.2.1, BALP 1.1.4 §3:5.7.5.4), and the
ITI-55 message carries the Human Requestor, with `UserName` written
`aud<sub@iss>` (ITI TF-2 §3.55.5.1.1, IUA ITI TF-2 §3.72.5.1). A `System`
exchange names no user. `User`'s `Debug` shows none of its values. The mCSD
and PMIR exchanges are always the system's own.

## BALP (`balp`)

With `balp`, every PIXm, PDQm, mCSD and PMIR client takes an
`ihe_atna::balp::AuditRecorder` through `.audited(…)` and records the BALP
`AuditEvent` its profile defines for each transaction: the PIXm Query
Consumer of ITI-83, the PIXm Feed Update and Delete Sources of ITI-104
(`pixm-source`), the PDQm Query and Match Consumers of ITI-78 and
ITI-119, the mCSD Query and Updates Clients of ITI-90 and ITI-91, and the
PMIR Feed Consumer and Subscriber of ITI-93 and ITI-94. The client awaits
the recorder before it returns, its `timeout` bounds the record too
(`ihe_atna::balp::recording::Late`), and a record the recorder refuses fails the exchange
as an audit failure, so no answer is used without its audit. The audit
trail itself, ATNA ITI-20 with its syslog sender, spool and forwarder and
the ATX: FHIR Feed, is the [`ihe-atna`](https://crates.io/crates/ihe-atna)
crate of [FerroAUDIT](https://github.com/FerroHEALTH/FerroAUDIT).

## Licence

Licensed under either of the MIT License (`LICENSE-MIT`) or the Apache
License, Version 2.0 (`LICENSE-APACHE`), at your option, from 0.42.1 on.
Versions before 0.42.1 were published under the Business Source License 1.1.
Source: <https://github.com/FerroHEALTH/FerroPIX>.

Unless you explicitly state otherwise, any contribution intentionally
submitted for inclusion in the work by you, as defined in the Apache-2.0
license, shall be dual licensed as above, without any additional terms or
conditions.
