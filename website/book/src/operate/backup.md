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

Start the release the dump was made under, or a newer one, with the same
sealing key. It applies the migrations the dump lacks. Then ask for a patient
you know by their number, and check `GET {base}/health/readiness`.

What was registered after the dump is not in the restored store. Have your
sources send those patients again.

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
