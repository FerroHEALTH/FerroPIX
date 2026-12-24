- The preview of a merge shows both persons' name, birth date, sex and
  identifiers, from the record the person's page shows, and names two
  different national numbers first; the merge over them is refused (`409`
  `identifier-conflict`). **Breaking for a client of the operator API:** a
  party of `GET /operator/merges/preview` holds `summary` and `identifiers`
  in place of `name`, and the preview and a candidate's `link` hold
  `conflicts`
