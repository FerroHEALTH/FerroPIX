- An operator finds the persons who hold two different numbers in a domain that
  gives a person one, such as a national or a social security number: the
  overview counts them, the persons list filters on them, and a person's page
  names the numbers first, with the sources that state each one and the two ways
  to repair it. A store from before v0.0.69 can hold such persons, and a source
  can still make one by its own merge or by changing the number of a linked
  record. **For a client of the operator API:**
  `GET /operator/persons/two-numbers`, `two_numbers` on the persons list and its
  posted filter, and `conflicts` on a person
