- The HL7 v2 face runs on `ferrobridge-hl7v2` 0.67.0. What a sender notices:
  - A message whose MSH-12 names a version there are no tables of, such as 2.2, is
    answered `AR` at MSH-12. The face reads 2.3 to 2.8.2 and later. It read such a
    message by the tables of another version before.
  - Up to version 2.5.1, a time that says how precise it is (`199904011200^L`) is
    kept at that precision, here April 1999.
  - A name of the type `NOUSE` is kept as an old one.
  - Error 207 in `ERR-3` is called "Application internal error", its name in HL7 v2.5.1
    table 0357.
  - An answer stays in original mode (`AA`, `AE`, `AR`), whatever MSH-15 and MSH-16 say.
  - 0.67.0 changes over 0.66.0 only how results, reports and documents are mapped. The
    face reads none of them, so no answer changes with it.
- With FerroTERM 0.8.6 the HL7 v2 face needs two directories in place of three
  packages: `/usr/share/ferroterm/hl7v2`, which is in FerroTERM's image, and
  FerroBRIDGE's value package. The quickstart does not change.
