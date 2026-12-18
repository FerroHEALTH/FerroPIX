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
  Windows and Linux) or the search button to jump to any page by its name.
- `?` lists the keyboard shortcuts.

The overview, the review queue, the pairs, the merges and the person
pages are built on this frame; the other pages are being rebuilt on it, and the tracker lists them on
[#1120](https://github.com/FerroHEALTH/FerroPIX/issues/1120).

## The overview

The overview at `/` counts the open pairs in the review queue and those
waiting more than a week, the records linked over 24 hours and the versions
fed today. Two charts show the queue's depth over 14 days and the feeds per
hour by channel (FHIR, HL7 v2 and PMIR), and a table lists the oldest open
pairs with their score, grade and time queued.

## Finding and reading a person

- **Find a person** (`/search`) searches by demographics (family name,
  given name, birth date, sex, postcode) or by an identifier in one domain.
  The fields are posted, never put in the address, and the server records
  the search and every person it shows.
- **Persons** (`/persons`) lists every person, the latest change first,
  with name, birth date, sex, id, live records, sources and state. Filter
  by source and state, or type a name or the start of a person id: the
  typed text is posted.
- **A person** (`/persons/{id}`) shows who the person is and has three
  tabs. Identifiers lists each identifier masked, with its state, last
  feed and how it was linked, the person's pseudonyms and the latest
  changes. Records sets every record side by side, each field marked
  against the leading record. History lists every event, filtered by kind
  and actor. Each opening of a person is recorded with your name.
- **Reveal** on a masked identifier or pseudonym asks your reason, shows
  the value for 15 seconds and records the reveal. The value never enters
  the page's data or the browser history.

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
