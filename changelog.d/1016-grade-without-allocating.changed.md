- A revision grades its blocked pairs without a heap allocation: the
  comparators borrow the compared values and build the masked values only
  for a pair's evidence, and the Jaro-Winkler similarity of two names is
  computed on the stack, exactly as before, and at once for two equal names.
  On the 1M-person store a revision costs about a third less server CPU.
