<!-- SPDX-FileCopyrightText: Cadasto B.V. -->
<!-- SPDX-License-Identifier: BUSL-1.1 -->

# Back up and restore

**Audience:** operators who keep the store of a FerroPIX, and who have to
bring one back.

FerroPIX's own test suite runs the commands of this page on PostgreSQL 18 and 19:
it backs a store up, drops the database, restores it, starts FerroPIX on it
and finds a patient by their number.

## What to keep

- **The database.** The cross-reference, its history and the pseudonyms.
- **The sealing key**, the file `db.data_key_file` names. Keep it in your
  secret store, apart from the dumps. Without it no identifier in a dump can
  be read or found.
- **The configuration** and the audit spool's volume
  ([What FerroPIX stores](deployment.md#what-ferropix-stores)).
- **The journal of erasures**, when you keep one: the directory `erasure.journal`
  names, and its key. Back it up by itself, never in one snapshot with the
  database: when both go back together, nobody sees that an erasure is missing. A
  nightly image of the whole machine, or of the whole namespace, takes both.

Make a new backup right after the journal begins, and let the older ones go as
soon as you may. A store restored from an older one does not know that a journal
was ever kept.

A dump holds names, birth dates, addresses, pseudonyms and the identifiers of
each domain with `sensitive = false` in plain text. Protect it as you protect
the database.

A dump made before v0.0.73 also holds the headers of each subscription in plain
text, a credential in one included.

In the commands, `DB_URL` is the database URL of the role that owns schema
`pix`: the one `serve` connects as, or, with `db.migrate = false`, the one you
run `ferropix db migrate` as. Use `pg_dump` and `pg_restore` of the server's
PostgreSQL release or a newer one.

## Back up

```sh
pg_dump --format=custom --file=ferropix.dump "$DB_URL"
```

This dumps the whole database, which holds schema `pix` alone. FerroPIX can
serve on while it runs: a dump is one consistent moment.

When another application shares the database, the role may not read its
tables and the command fails. Name the schema then, **and the two extensions
it needs**, which `--schema` alone leaves out:

```sh
pg_dump --format=custom --schema=pix \
  --extension=btree_gist --extension=unaccent \
  --file=ferropix.dump "$DB_URL"
```

## Restore

Stop FerroPIX. The database has to be new and empty, and the roles have to
exist, because a dump holds no roles: `ferropix`, and the role that owns the
schema when that is another. `ADMIN_URL` is the URL of a role that may create
a database.

```sh
psql "$ADMIN_URL" -v ON_ERROR_STOP=1 \
  -c 'CREATE DATABASE ferropix' \
  -c 'GRANT CREATE ON DATABASE ferropix TO ferropix'
```

```sh
pg_restore --single-transaction --dbname="$DB_URL" ferropix.dump
```

Run `pg_restore` as the role in `DB_URL`, never as a superuser, so that role
owns what it restores. `serve` refuses to start as a role that can read
anything outside `pix`. With `--single-transaction` the restore stops at its
first error and leaves nothing behind.

**Do you keep a journal of erasures, or did you when you erased somebody?** Then
do three things before you start FerroPIX, because a backup from before the
journal does not know of it, and is served with everybody you erased since:

- Use the release you ran last. A release from before the journal does not look
  for one.
- Put the `[erasure]` table back in the configuration, and mount the journal.
- Do the [next section](#erase-again-what-the-backup-brought-back) first, and only
  then have your sources send anything.

If you never kept one, the release the dump was made under will do, or any newer
one. Start FerroPIX with the same sealing key. It applies the migrations the dump
lacks. Then ask for a patient you know by their number, and check
`GET {base}/health/readiness`.

What was registered after the dump is not in the restored store. Have your
sources send those patients again, and then bring their pseudonyms back.

## Erase again what the backup brought back

This section is for an installation with a [journal of
erasures](configuration.md#erasure). A backup brings back whom you erased after
it was made. A backup made after the journal began knows which line of the
journal it holds, so `serve` refuses to start on it and names what to do, also
when the `[erasure]` table is missing or the directory is empty. An older backup
is recognised only with the table and the right directory in place.

A server that was still running ends within half a minute; stop it before you
restore. A container that starts over and over cannot run the command, so run it
in one of its own, with the same configuration, keys and volumes.

**1. See what is owed.** Without `--apply` nothing is written:

```sh
ferropix erasure replay --administrator 'an.administrator'
```

It answers each line of the journal by its number, its date and your case number,
and names no patient:

| Outcome | What it means |
|---|---|
| `would be erased` | The records are in the store and go. The other records of the person stay. |
| `the erased number it names is taken again` | Somebody accepted an erased number after the backup. The store takes it again. |
| `nothing to do` | The store has none of the records: they were registered after the backup. |
| `by hand` | The command cannot decide, and says why. |

**2. Do it** with `--apply`. The lines are done in their order, up to the first
that is `by hand`. Run it again as often as you like: it goes on where it
stopped. Every subscriber and consumer is told again, since one that was away at the
erasure lost its message with the restore (GDPR Art. 19); a second one does no harm. The
answer names those a message waits for and those you tell yourself. A subscription that
names the patient is ended. When the store has none of the records, nobody can be told
from here: look the case number up.

**3. Answer each line that is `by hand`.** Look the case up. `--do 7` erases line
7 although a source sent the patient again since the restore, or the patient has
a pseudonym that nobody said was dealt with. `--leave 7 --reason '...'` leaves the
records in the store, and is refused for a line that is not `by hand`. Some lines
can only be left, and the answer says so: a hold, a line past
`erasure.keep_numbers`, or a damaged one. Put a whole copy of the journal back
before you leave a damaged line. Erase what you left by a new request, and keep
your list of what stays: the journal does not know it, so after another restore
the line is owed again.

Does the store still have a patient whose number another person has by now? Then the line
of that acceptance is `by hand`, because the messages of the new person would be written
over the patient. The answer says which of the two it is:

- **The record was erased before.** Give the line of the erasure `--do`. Did you leave it
  already? Then give the line of the acceptance `--do`: it erases the record and has the
  number taken again. It cannot be left.
- **No line erased the record,** because the store was in use after the restore and the
  new person is registered already. Give the line of the acceptance `--leave` with a
  reason. Nothing is erased, and the number is taken again.

When you changed
`erasure.number_key_file` since, nobody can say from the line whether a record has the
number: look for it yourself, and leave the line when no record you left has it.

Then start FerroPIX. The command exits 1 while something is still owed.

**A copy of the store for a test** keeps the id of the original's journal. Never
let its configuration name the original's directory: an erasure in the copy would
stop the original, and a replay there would erase that patient for real. Give the
copy an empty directory of its own and begin a new journal in it, with the command
below. A new store without patients is refused beside a journal that another store
began, and the answer says so.

**A file that is no line of the journal** and is named like one stops the
erasures, and the next start. A server that runs goes on, and logs the number.
Move the file away when it was never part of the journal.

**When the journal itself is lost** or damaged, put its directory back whole
from its own backup. Without one, move away what is left, keep it, and see what
a new journal means:

```sh
ferropix erasure new-journal --administrator 'an.administrator' \
  --reason 'the volume was lost on 1 December'
```

When `erasure.number_key_file` is another key by now, or the table is gone, the
store also forgets the erased numbers, and the command says how many: a source that
sends one brings the patient back. An erasure that a restore undid is then known
nowhere in FerroPIX. Ask your audit
repository for the erasures after the backup and do them again. `--apply` begins
the journal and records who decided it. The same command begins the first journal
of a store that holds patients, and ends the keeping when the `[erasure]` table
is gone.

A new journal in the place of an old one is an end for the older backups: a replay
cannot go from one of them to an erasure in the new journal. Make a new backup at
once, and keep the old directory for as long as you keep a backup from its time.

**What FerroPIX cannot see:**

- that the database and the journal went back to the same night, as they do when
  you restore an image of the whole machine;
- that the newest lines of the journal are missing, when it still reaches the
  backup.

So look yourself. `serve` logs the number and the date of the newest line when it
starts, and the replay prints them when nothing is owed. Hold them against the
newest erasure in your audit repository.

An erasure that the server could not finish is not done, and whoever asked for it
was not told that it was. The log says so with the number of the line. Ask for it
again.

## Bring pseudonyms back

A patient registered after the dump comes back as a new person, and gets a new
pseudonym when a consumer asks for one. The consumer's record stands under the
old one, so it finds nothing for this patient and starts a second record. No
error says so.

Do this only when a consumer names its records by a pseudonym
([Pseudonyms](../integrate/pseudonyms.md)).

**1. Get the list from the system that kept both** the pseudonym and the
patient's number. Never type it: FerroPIX cannot check that a pseudonym was this
patient's, and a wrong pair shows one patient's record under another's name. The
list is a file with one JSON object to a line:

```json
{"namespace":"urn:oid:2.999.7.1","pseudonym":"0b7d93c2-5f0e-4a57-9c1d-3a1f6f0f2b11","system":"urn:oid:2.999.1.1","value":"H-1001"}
```

`namespace` is the pseudonymisation domain's, and `system` and `value` are an
identifier of the patient.

The file says who each pseudonym is. Keep it readable for you alone; the command
logs a warning when others can read it. Do not send it by mail or put it in a
ticket or a backup. Delete every copy when you are done: yours, the one you
mounted or copied into the container, and the one at the system that made it.

List only numbers of systems that feed FerroPIX. A list may hold one patient under
two numbers, and when FerroPIX does not know one of them it refuses both lines,
since it cannot tell that they are one patient.

The restore also brought back patients you removed after the dump. Remove them
again first, and take their lines off the list.

**2. See what is missing.** Without `--apply` the command writes nothing:

```sh
ferropix pseudonym return --file list.jsonl \
  --steward 'a.steward' --reason 'restored from the backup of 1 December'
```

It answers each line by its place in the list, and never prints a number or a
pseudonym:

| Outcome | What it means |
|---|---|
| `already there` | The store has this pseudonym for this patient. |
| `would be given back` | The patient is known and the pseudonym is missing. |
| `would be given back beside another` | As above, and the patient has another pseudonym in this domain. That is a new one made since the restore, or the one of a second patient: see below. |
| `refused: no patient has this identifier` | The patient is missing too. Have the source send them again first. |
| `refused: more than one person carries this identifier` | The number does not say whose the pseudonym is. Use another one of the patient. |
| `refused: the pseudonym belongs to another patient or another domain` | It stays there. |
| `refused: the pseudonym is of an erased patient` | The record of that patient was erased here. The pseudonym is given to nobody, so that the record under it never opens as somebody else's. |
| `refused: lines 1, 3 do not agree whose this pseudonym is` | The list gives one pseudonym to two patients, or to one patient under two numbers of which FerroPIX does not know one. |
| `refused: lines 1, 3 give this patient more than one pseudonym` | The list knows two patients and FerroPIX has them as one, or a line is wrong. |

A line is also refused for a pseudonym that is no version 4 UUID and for a
domain that is unknown or retired. The command exits 1 when it refused a line.

Lines that contradict each other are all refused, with `--apply` too, because
FerroPIX cannot know which one is right. Find out at the system that made the
list. Two pseudonyms for one patient can mean that you kept two patients apart
after the dump, and the restored store joined them again by their number. Take
them apart first (`POST {base}/operator/merges/{id}/revert`, or
`POST {base}/operator/persons/{id}/separate`), and run the list again. If they
are one patient, give the second pseudonym back over the
[operator API](operator-api.md).

**3. Give them back** with the same command and `--apply`. Each line is written
by itself, so you can run the list again. The steward and the reason go into the
audit trail. The command takes the name you give it: who may run it is who can
read the server's configuration and its keys. A line that is `already there` or
refused leaves no audit record. A steward can give back one
pseudonym over the [operator API](operator-api.md) instead.

A patient who has no other pseudonym in the domain then has this one. A patient
who got a new one meanwhile keeps it, and is answered both. The consumer then
has two records of that patient, and has to bring them together itself.

**To take one back,** undo the merge the command printed for that line
(`POST {base}/operator/merges/{id}/revert`, or the merge's page in the console).
FerroPIX gives a pseudonym back by merging a person without records into the
patient, so the undo of that merge leaves everything else as it was. The
pseudonym can then go to the right patient.

- The latest merge of a patient is undone first. When the patient got pseudonyms
  in two domains, or was merged with another since, undo those merges first, the
  latest one first, and make them again after.
- The same holds for an older wrong merge of two patients: undo the returns made
  after it first, then the wrong merge, and give each pseudonym back to its own
  patient.
- FerroPIX keeps the wrong patient and the right one apart from then on: no
  message joins them again. Merge them yourself if they are one.

## A dump made with `--schema=pix` alone

Up to release 0.0.71 this book told you to back up with
`pg_dump --schema=pix`. Such a dump lacks the two extensions, so it does not
restore into an empty database by itself. Nothing else is missing from it.
Create the database as above, then the schema and the extensions, then
restore the rest:

```sh
psql "$DB_URL" -v ON_ERROR_STOP=1 \
  -c 'CREATE SCHEMA pix' \
  -c 'CREATE EXTENSION btree_gist WITH SCHEMA pix' \
  -c 'CREATE EXTENSION unaccent WITH SCHEMA pix'
sed '/^CREATE SCHEMA pix;$/d' ferropix.sql |
  psql "$DB_URL" -v ON_ERROR_STOP=1 --quiet --single-transaction
```

If you made the dump in another format, write it out as SQL first:
`pg_restore --file=ferropix.sql ferropix.dump`.

Make a new backup with the command of this page once you have upgraded.
