- The pair view (`GET /operator/candidates/{id}`), the merge preview
  (`GET /operator/merges/preview`) and both operator searches write a `view`
  steward action for each person they show, as the person page and the queue
  do, so the audit trail says who saw the names and birth dates they show. A
  search that finds no one writes none.
