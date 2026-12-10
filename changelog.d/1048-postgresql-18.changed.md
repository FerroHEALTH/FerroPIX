- FerroPIX accepts PostgreSQL 18 as well as 19: every store job (`serve`,
  `db migrate`) refuses a server older than 18 instead of older than 19.
  PostgreSQL 19 stays the default of the quickstart, the chart's examples
  and the test suite; CI runs the container cases on both.
- The transaction budgets are measured and enforced on PostgreSQL 19. On
  PostgreSQL 18 the budget cases run and write their figures to the job
  summary without failing, and the rest of the suite gates as on 19.
