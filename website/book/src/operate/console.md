<!-- SPDX-FileCopyrightText: Cadasto B.V. -->
<!-- SPDX-License-Identifier: BUSL-1.1 -->

# The operator console

**Audience:** data stewards, and operators who want to know what the
console shows. [Running the console](console-deployment.md) covers its
image, configuration and sign-in.

The FerroPIX console is the data steward's tool. It is its own program,
`ferropix-console`, a client of the FerroPIX server that keeps no patient
data of its own. It is drawn with FerroUI, the component library every
FerroHEALTH console shares, in the FerroPIX brand.

The console reads the FerroPIX server's [operator API](operator-api.md)
with your own access token. A page never shows a row the server did not
send: when the server refused the console, the page says you have no
access, and when it could not be reached or did not answer, the page says
FerroPIX is not available, with **Try again** and the request's id for a
support call.

## The frame

Every signed-in page sits in one frame:

- **The sidebar** names FerroPIX and your organisation, with a switcher to
  the other FerroHEALTH products your site runs. Its groups are Work
  (Overview, Review queue, Merges), Patients (Search, Persons), Registry
  (Sources, Domains), Trail (Audit trail) and Console (Matching), then
  Settings and Help, then your name and role. Your menu holds your profile,
  your preferences, the language, the theme, the keyboard shortcuts and
  **Log out**. On a phone the sidebar is a menu sheet.
- **The top bar** shows where you are and the search: press ⌘K (Ctrl K on
  Windows and Linux) or the search button to jump to any page by its name,
  or type two letters of a name or a person id to open a person. The
  server records the persons the menu shows.
- `?` lists the keyboard shortcuts.

Every page is built on this frame.

## The overview

![The overview](img/console/overview.png)

The overview at `/` opens with four figures: the open pairs and those
waiting more than 7 days, the auto-link rate (the records the scorer
linked alone of those created in 24 hours), the records fed today with
the sources that fed them and the HL7 v2 messages refused, and the merges
of the last 7 days with the stewards who made them and those undone.
**Review queue** opens the queue.

Below them, **Needs attention** lists what waits on you: messages that may be
about another patient and how many of them report a death, pairs waiting more than 7 days, an HL7 v2 sender whose last message arrived more than a
minute after it was sent, a destination whose notifications are failing,
and subscriptions in error. It is absent when nothing waits. Two charts show
the queue's depth over 30 or 7 days and the records fed per hour by
channel (FHIR, HL7 v2 and PMIR), each hour in the time zone of your
preferences. The listeners card shows the HTTP API
with its port and its requests in the last whole minute, the MLLP
listener with its port and its last message, the HL7 v2 senders seen
today against those admitted, and the notifications waiting with their
destinations. **Oldest in the queue** lists the pairs waiting longest,
each opening its pair, with its person (name, birth date and sex), the
sources of its two records, its score and its days waiting.

The server records the persons the oldest pairs show, as it does for
the review queue: a view and an audit record per person. A notification
destination is named by
its host or, for an HL7 v2 consumer, by its configured name. [Dark
theme](img/console/overview-dark.png).

The book's screenshots are the CI captures of one run, copied in by
`scripts/site/console-screens.sh <run-id>`.

## Sources

![The sources](img/console/sources.png)

**Sources** (`/sources`) lists every system the configuration file admits
to feed, problems first: its channel, how it is admitted (a FHIR client an
issuer vouches for, or an HL7 v2 sender), the domains it feeds, its last
message, its lag and its health. The lag is the time from the moment an
HL7 v2 sender stamped its last message (MSH-7, with its offset) to its
receipt; a sender more than a minute behind is **Slow**. A source is **Quiet** when
it has been silent for more whole days than at any time between two
days it sent on, in the 28 days up to its last message, so one that rests at the weekend is quiet on
Tuesday when Monday brought nothing, and the overview names it. A source
the index holds no message of has **No messages** (HL7 v2 receipts are kept
30 days), and one that sent on one day alone has **Too little history**. A line above the
table adds up the messages and refusals of the day and names the source
furthest behind. Filter by name, channel or health.

A source's page (`/sources/{id}`) says how far behind it is and when its
last message and its last refusal arrived, then the day: the messages per
hour, accepted and refused, the mix of trigger events and the usual lag.
**Recent messages** lists its last 20, each with its time, its event, its
control id, its outcome and the person its record is in, which opens the
person. **Admission** shows the settings that admit it, each with where
its value came from, and **Health checks** the lag, the
messages refused for an unknown identifier or domain today and the last
refusal. A FHIR client is refused at its request, so FerroPIX keeps no
count of its refusals. Sources are set in the file, so the pages only
read. [Dark theme](img/console/source-dark.png).

## Identifier domains

![The identifier domains](img/console/domains.png)

**Identifier domains** (`/domains`) lists every assigning authority with
its system, its kind (a national identifier or a local record number),
whether it is sensitive, the source that issues it, its records, when it
was last fed and its state. Filter by name, kind, sensitivity or state.

A domain's page (`/domains/{id}`) draws the records fed per day over 30
days and lists the last 20 feeds, each with its time, its channel, its
outcome and the person its record is in. A feed shows its outcome only;
the values stay in the record. **Definition** names the system, the kind,
whether a shared identifier links two records without review (**Match
exactly**), the sources that feed it, each opening its page, and who
created it. [Dark theme](img/console/domain-dark.png).

![A new identifier domain](img/console/domain-new.png)

**New domain** and **Edit** need the admin role; a steward who opens them
sees a page that names the role. A new domain takes a name, an OID, the
source that issues its identifiers, its kind, the type its identifiers are
answered with (such as `MR` or `PPN`), whether it is sensitive and, when
you give one, a reason for the audit trail.
[Dark theme](img/console/domain-new-dark.png).

![A new identifier domain whose system another domain holds](img/console/domain-new-held.png)

A refused form keeps what you filled in and shows why at the field it is
about. [Dark theme](img/console/domain-new-held-dark.png).

## Pseudonym domains

![The pseudonym domains](img/console/pseudonym-domains.png)

**Pseudonym domains** (`/pseudonym-domains`) lists every namespace in
which a person gets a pseudonym, with its recipient, its pseudonyms, its
resolutions over 30 days, when it was created and its state.

A pseudonym domain's page (`/pseudonym-domains/{id}`) counts its
pseudonyms with those added this month, its resolutions over 30 days and
the pseudonyms a merge re-pointed this month, and lists the latest
resolutions with their time, who resolved and why.
[Dark theme](img/console/pseudonym-domain-dark.png).

![The sheet that changes or retires a pseudonym domain](img/console/pseudonym-domain-change.png)

**Change** on that page needs the admin role and a reason: it renames the
domain, names another recipient or retires it. A retired domain mints no
more pseudonyms, its pseudonyms resolve to no one, and it cannot come
back.
[Dark theme](img/console/pseudonym-domain-change-dark.png).

![Resolve a pseudonym](img/console/pseudonym-resolve.png)

**Resolve a pseudonym** takes the namespace, the pseudonym and your
reason, and opens the person it names. The reason and the person found
are logged, and the pseudonym never returns to the page.
[Dark theme](img/console/pseudonym-resolve-dark.png).

## Finding and reading a person

- **Find a person** (`/search`) searches by demographics (family name,
  given name, birth date, sex, postcode) or by an identifier, in every
  domain at once or in the one you pick. **Found in** names the domains that
  gave the person that identifier. A demographics search needs a family name
  with a birth date, or a postcode with a full birth date; one without says that
  it looked for nobody and leads to the persons list, where a name alone finds
  its persons.
  The fields are posted, never put in the address, and the server records
  the search and every person it shows. It shows 25 persons, the likeliest
  first, and **Next page** asks for the ones after them.
- **Persons** (`/persons`) lists every person, the latest change first,
  with name, birth date, sex, the first 13 characters of its id, live
  records, sources and state. Filter by source and state, or type a name
  or the start of a person id: the typed text is posted.
- **A person** (`/persons/{id}`) shows who the person is and has three
  tabs. Identifiers lists each identifier masked, with its state, last
  feed and how it was linked, the person's pseudonyms and the latest
  changes. Records sets every record side by side, each field marked
  against the leading record. History lists every event, filtered by kind
  and actor. Each opening of a person is recorded with your name.
- **Reveal** on a masked identifier or pseudonym asks your reason, shows
  the value for the time your preferences name (15 seconds unless you
  chose another) and records the reveal. The value never enters
  the page's data or the browser history.

## The audit trail

**Audit trail** (`/audit`) lists every steward and system action, the
newest first: when, who, the action, the person it concerns by the id
FerroPIX minted, the reason and the request. Filter by actor, action, person
id and a range of days; the person id is posted, never put in the address.
A person opens from its row. Pick a time to see the pair, merge, record or
domain the action touched.
The pager shows the range and the total the filter matches. **Export CSV**
downloads every action the filter admits as one file. The server answers a
long trail in parts of 10,000 actions and records each part as an export.

## Matching

**Matching** (`/matching`) shows the thresholds, the field weights and
the blocking keys the server matches with, each marked with where its value
came from (the file, the environment or the default). A field's weights are
what it adds to a score when it agrees and when it differs, with what makes
it agree in part. A blocking key shows how it is normalised and the pairs it
queued in the last 30 days. The page is read-only: change the server's file
and restart it ([Matching](matching.md)).

## Settings

**Settings** (`/settings`) shows how the server runs: every setting of its
file and environment by table, with its origin, and every secret as `***`.
The matching section and the domains have their own pages, so Settings
leaves them out. The page is read-only ([Configuration](configuration.md)).

## Preferences

**Preferences** (`/preferences`) keeps your display choices in this
browser: the theme, the density, the language, the date format, the time
zone, whether single keys act as shortcuts, and how long a revealed
identifier stays shown (10, 15 or 30 seconds; the server caps a reveal at
30). They outlive a sign-out and hold nothing about a patient.

## Help

**Help** (`/help`) searches the book, points at the first tasks, lists the
keyboard shortcuts and holds the diagnostic to copy into a support ticket:
the versions and the last request ids, never a name or an identifier.
**About** shows the server's version, commit, build day and start, the
console's version and components, the specifications FerroPIX implements,
the state of every dependency, and the capability statement
`GET /fhir/metadata` answers.

## Signing in and out

The console signs you in at your organisation's OpenID Provider. The pages
around the session are:

- **Sign in**, which sends you to the provider.
- **Signed out**, after **Log out**: the session ended and the browser
  holds none of its pages.
- **Session expired**, after you were inactive for too long.
- **The sign-in stopped**, which says why the provider's answer could not
  start a session, with **Try again**.

## What the console never does

- It puts no identifier other than the person id FerroPIX mints in an
  address. A search posts what was typed, and only filter values that
  identify no one, such as a grade or a page, go in a query string.
- It keeps no page of patient data in a cache: every answer is
  `Cache-Control: no-store`, and the page state the browser keeps for the
  back button is encrypted and discarded at sign-out.
- It sends no token to the browser: the session lives on the console's
  server, and the browser holds an opaque cookie.
- It sends no address of its own to another site: every answer carries
  `Referrer-Policy: no-referrer`.
- It runs no script but its own bundle: every answer carries a
  Content-Security-Policy that admits a script only with the page's nonce.

The console ships as its own container image, published by every release
([Running the console](console-deployment.md)).
