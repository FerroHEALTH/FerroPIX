- A PDQm search (ITI-78) and match (ITI-119) read the identifiers of every
  person they answer in one statement, where they read them one person at a
  time, begin their read-only snapshot with its isolation in the `BEGIN` that
  opens it, and read the identifier domains only when an identifier needs
  them: a search answering ten persons sends 6 statements where it sent 16. An
  XCPD query and an operator read begin their snapshot the same way.
