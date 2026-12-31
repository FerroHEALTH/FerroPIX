- The start logs a warning when a `[[pseudonym_domain]]` in the file differs from the domain the
  store holds. It names the domain, the settings that differ and where to change them. The store's
  settings are used, as before, and `ferropix config check` says so. The warning ends when the file
  states the same settings or no longer has the entry.
