- After a restore from an older backup you can give patients the pseudonyms
  back that they had, so a consumer finds their records again (#1280).
  `ferropix pseudonym return --file list.jsonl --steward NAME --reason TEXT`
  says what it would do with each line of a list, and writes it with `--apply`.
  It refuses every line that contradicts another.
  `POST {base}/operator/pseudonyms/return` does one. ITI-83 answers a pseudonym
  given back as the current one while the patient has no other, and with `use`
  `old` beside a newer one. Undoing the merge it is given back by takes it away
  again. The list has to come from the system that kept the pseudonyms: FerroPIX
  cannot check whose a value was.
