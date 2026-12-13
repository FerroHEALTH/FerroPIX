- A record head keeps its scoring features in a packed binary layout in
  place of compact JSON (migration `0057_head_features_packed`, features
  version 2): the server refills every head after the migrations, and a
  revision reads the features of each record it blocks with in one pass
  and no parser. A blocked record's identifier keys are read already
  limited to the domains the comparison reads. A feed keeps the identifier
  domains between revisions and checks them in the statement that takes
  its identity locks, so a revision sends one statement fewer.
