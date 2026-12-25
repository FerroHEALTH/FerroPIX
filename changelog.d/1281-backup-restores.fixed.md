- **The backup command of the book made a dump that does not restore by
  itself.** Up to 0.0.71 the book told you to back up with
  `pg_dump --schema=pix`, which leaves out the two PostgreSQL extensions the
  store needs, `btree_gist` and `unaccent`. Every dump made that way, under any
  release, is affected. Nothing else is missing from it: create schema `pix`
  and the two extensions first, then restore the dump, as
  [Back up and restore](https://ferropix.eu/docs/operate/backup.html) shows.
  Make a new backup with the command of that page (#1281).
