- The operator API lists every person, the latest change first
  (`GET /operator/persons`), and every merge, the newest first
  (`GET /operator/merges`), each filtered by values that identify no one in
  the query and by posted text (`POST /operator/persons/filter`,
  `POST /operator/merges/filter`), and reads one merge with its decision and
  what it changed (`GET /operator/merges/{id}`). Every person a read shows
  is recorded as viewed. The store keeps each person's change time and the
  transaction of each merge and outbox row, added by a new migration.
