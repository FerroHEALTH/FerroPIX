<!-- SPDX-FileCopyrightText: Cadasto B.V. -->
<!-- SPDX-License-Identifier: BUSL-1.1 -->

# Pseudonyms

A clinical store such as FerroEHR names a patient by a value that identifies
no one on its own: a UUID per patient and pseudonymisation domain. FerroPIX
mints that pseudonym and keeps it, so identifying data stays outside the
clinical record.

## Pseudonymisation domains

A pseudonymisation domain is a namespace: an absolute URI, the system the
pseudonyms carry. It names the clients that read its pseudonyms, the domain's
consumers, and those that only read. Declare one in the configuration:

```toml
[[pseudonym_domain]]
namespace = "urn:oid:2.999.7.1"
name = "Clinical domain"
consumer_client_ids = ["ferrobridge"]
reader_client_ids = ["ferroehr"]
```

The server adds a domain the store lacks at every start and leaves one it
holds as it is ([Configuration](../operate/configuration.md)). An
administrator adds or renames a domain, names its consumers or retires it
through the operator API ([The operator API](../operate/operator-api.md)).
A namespace that an identifier domain holds is refused. A retired domain
mints nothing and answers as unknown.

## Minting on the first ask

A consumer asks for a person's pseudonym through PIXm ITI-83, naming the
namespace as `targetSystem`:

```text
GET {base}/fhir/Patient/$ihe-pix?sourceIdentifier=urn:oid:2.999.1.1|H-1&targetSystem=urn:oid:2.999.7.1
```

When the person has no pseudonym in the domain yet, FerroPIX mints one in
that request and answers it as a `targetIdentifier` whose system is the
namespace. Every later ask answers the same value, by `GET` and by `POST`.
Two first asks at once answer one value, also
when two consumers ask. Each mint writes its own BALP
Create record, which names the patient and the domain and never the value.

## Who reads a pseudonym

Only the clients a domain names read its pseudonyms, so no other client can
link two domains. A domain has three lists of client ids:

| List | Makes one by asking | Reads one by asking | Is told in the feed | Name here |
|---|---|---|---|---|
| `consumer_client_ids` | yes | yes | no | the system that registers a patient |
| `reader_client_ids` | no | yes | no | a system that only looks patients up |
| `subscriber_client_ids` | no | no | yes | a record store that follows the patients |

- A client is in `consumer_client_ids` or in `reader_client_ids`, never in both.
- `subscriber_client_ids` comes on top: a client in it is in one of the other two
  as well, or the server refuses the configuration. Being in one of those two
  does not put a client in the feed.
- A reader that asks about a person without a pseudonym gets `200` with none, and
  FerroPIX makes none. A query over many patients then leaves nothing behind
  about somebody nobody registered.

Give each system that shares the domain a client of its own,
such as the clinical record and the interface engine in front of it. Each then
has its own credential, and the audit record of every read names the one that
asked. A client in two domains can link them, so name
one in two only when it may.

- **Another client** that names the namespace as `targetSystem` gets no
  pseudonym for it and never causes a mint. The answer is `200` with the
  other identifiers it asked for.
- **A query that names no `targetSystem`** mints nothing. It answers the
  pseudonyms the person already has in the caller's own domains, and none
  of any other domain.

Both hold by `GET` and by `POST`.

A steward can also mint through `POST {base}/operator/pseudonyms`.

## In the feed

A record store that follows the patients through the PMIR feed
([The PMIR Registry](pmir-registry.md)) can get their pseudonyms there. None is
sent until you name the store's client in `subscriber_client_ids`, beside the
list it reads the domain by ([Who reads a pseudonym](#who-reads-a-pseudonym)):

```toml
[[pseudonym_domain]]
namespace = "urn:oid:2.999.7.1"
name = "Clinical domain"
consumer_client_ids = ["ferrobridge"]
reader_client_ids = ["ferroehr"]
subscriber_client_ids = ["ferroehr"]
```

An administrator changes the list of a domain the store holds through the
operator API or the console. The file only adds a domain the store does not have. When
its entry differs from the store later, the store's settings are used, and each start
logs a warning with the namespace and the settings that differ. The warning ends when you
write the same settings in the file or take the entry out, which leaves the domain as it is.

Name a client only when its software takes a pseudonym in the feed: one that refuses the
message holds back every later message to it.

The subscriptions that client makes then carry the pseudonyms of the domain:

- **With every change of a patient,** as one more `Patient.identifier`: the
  namespace is its `system`, and its `value` is what ITI-83 answers.
- **When a pseudonym is made,** as an update of the patient.
- **Those that exist already, once:** when the subscription is made or enabled,
  and when you name the client. Changes go first, so a large store takes a
  while. `POST {base}/operator/pseudonym-domains/{id}/send` sends them again,
  for a record store that was restored.

A patient without a pseudonym is not sent for this, and the feed never makes
one. The pseudonym of a person merged into the patient carries `use` `old`.

**To see who gets none:** a client that may read a domain and subscribes without
being in `subscriber_client_ids` gets a feed without pseudonyms. FerroPIX says so in
five places:

- each answer to the client's `Subscription`, in words
  ([Subscriptions](pmir-registry.md#subscriptions-iti-94));
- a warning in the log, with the client and the domain, when it subscribes or
  enables its subscription, when an administrator gives it one or takes it off the
  list, and at each start;
- `GET {base}/operator/subscriptions`: `pseudonyms_of` is the domain a subscription
  carries, and `pseudonyms_left_out` are those its client may read and is not sent;
- the page of the domain in the console;
- `ferropix config check`, which reads the file alone. It cannot know who subscribes,
  so it names every client that may read a domain and is in no list of subscribers.
  For a client that never subscribes, such as an interface engine, you can ignore it.

Every other subscriber gets the messages it always got and cannot tell that a
patient has a pseudonym. FerroPIX asks who may read the domain again when a
message leaves, so a client you take off the list gets no pseudonym any more,
also not in a message that already waited. A client is a subscriber in one
domain only, since one message with the pseudonyms of two would link them.

FerroPIX knows whose a subscription is by the client that made it. A
subscription made before you upgraded to the first release with this list has no
client on record. Have the subscriber enable it again (`PUT` with `status`
`requested`), or delete it and make a new one.

## Merges

A pseudonym never changes and stays attached to the person it was minted
for. While a person is merged, an ITI-83 answer carries every pseudonym of the
patient in the domain:

- **the survivor's own,** without a `use`: write to the record it names;
- **that of each merged person,** with `use` `old`: it names a record made
  before the merge, so read that one too.

```json
{ "name": "targetIdentifier",
  "valueIdentifier": { "system": "urn:oid:2.999.7.1", "value": "6f1c0a4e-..." } },
{ "name": "targetIdentifier",
  "valueIdentifier": { "use": "old", "system": "urn:oid:2.999.7.1", "value": "0b7d93c2-..." } }
```

A survivor without a pseudonym gets one on the first ask, as any patient does,
and the merged person's stands beside it. The new one then names no record yet;
your first write makes it. A client that only reads gets the `old` one alone.
PIXm does not say how an older identifier is told apart, so `use` `old` is
FerroPIX's own choice from FHIR R4.

A merged person's pseudonym resolves to the survivor. After the merge
is reverted, each person answers its own pseudonym alone.

## From a pseudonym to the others of the same person

A system that holds only a pseudonym can ask for the others of the same person
in the same domain, and so find the records made before a merge. The
`sourceIdentifier` is the pseudonym, and `targetSystem` names its own domain and
no other:

```text
GET {base}/Patient/$ihe-pix?sourceIdentifier=urn:oid:2.999.7.1|0b7d93c2-...&targetSystem=urn:oid:2.999.7.1
```

The answer is one `targetIdentifier` for each other pseudonym, with `use` `old`
on those of merged persons. It never repeats the one you asked with (PIXm 3.1.0
§2:3.83.4.2.2.1). So:

| The answer holds | The pseudonym you asked with |
|---|---|
| one without a `use` | is an older one, and that one is current |
| only `old` ones, or none | is current, or the patient has no current one yet |

- **It never leads to the person.** The answer holds no patient number, no
  pseudonym of another domain and no `targetId`. PIXm asks for a `targetId`; it
  is left out because that id opens the demographics and is the same in every
  domain.
- **Only a client the domain names may ask,** as a consumer or as a reader. Any
  other client, and a question that names another domain or none, gets `400`,
  "sourceIdentifier Assigning Authority not found", whether the pseudonym exists
  or not.
- **A value nobody has in the domain** gets `404`. FerroPIX does not say whether it
  is unknown, belongs to another domain or is no pseudonym at all.
- **Nothing is minted,** so before you write for a patient without a current
  pseudonym, ask with a patient number.

The query is audited as any other ITI-83 query.

## A pseudonym given back

After FerroPIX was restored from an older backup, a steward can give a patient
the pseudonym back that they had
([Bring pseudonyms back](../operate/backup.md#bring-pseudonyms-back)). ITI-83
answers it as the patient's current one, without a `use`, while they have no
other in the domain; of several given back, the last is the current one. If a new
one was made meanwhile, that one stays the current one and the one given back has
`use` `old`: it names the record from before the restore. The feed tells a
subscriber as it does for a new pseudonym.

## The reverse resolution

From a pseudonym back to a person is a steward's action:
`POST {base}/operator/pseudonyms/resolve` with the namespace, the pseudonym
and a reason. It answers the person the pseudonym resolves to and is
recorded as a steward action and a BALP Privacy Disclosure. PIXm does not
resolve a pseudonym to a person ([what it does answer](#from-a-pseudonym-to-the-others-of-the-same-person)).

## Why the clinical domain never resolves back

A clinical store translates a real identifier forward through ITI-83 and
has no call that translates a pseudonym back to a person; the steward's reverse
resolution, with a reason and a disclosure record, is the one way back.
[How FerroPIX manages patient identity](../explanation/patient-identity.md#pseudonyms-and-the-forward-only-translation)
explains why, on the GDPR's terms.

## The console

The console's Pseudonymisation domains page lists the domains with their
counts and is the one place a steward resolves a pseudonym: the domain,
the pseudonym and a reason, answered with the patient it belongs to. An
administrator adds, renames or retires a domain there. A patient's
Pseudonyms tab shows each domain and whether the patient has a pseudonym
in it, masked, with its audited reveal
([The operator console](../operate/console.md)).

## The Dutch identifiers

The pseudonymised BSN of the Dutch Generic Functions is an identifier
domain of its own, not a pseudonymisation domain
([The Dutch identifiers](dutch-identifiers.md)).
