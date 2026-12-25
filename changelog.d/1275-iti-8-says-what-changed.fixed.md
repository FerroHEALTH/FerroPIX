- **An HL7 v2 feed message no longer takes away what it leaves out.** Since
  v0.0.4 an A08 without PID-29 and PID-30 removed a death the same source had
  sent, and one without PID-7 or PID-8 the birth date or the sex. A field left
  empty now keeps its value and `""` deletes it, as HL7 v2 has it. PID-30 `N` ends
  a death. An upgrade gives no lost value back: the page of the HL7 v2 face has a
  query that lists these patients, for whom the source sends an A08
- **A death whose PID-29 has a time and no time zone was lost,** and PID-30 with
  it, from v0.0.22 to v0.0.71. It is now kept, by its day. Before v0.0.22 no death
  was read from an HL7 v2 message. FerroPIX kept no trace of these, so ask each HL7
  v2 source for its deceased patients and let it send an A08 for them
- An older HL7 v2 message that arrives after a newer one, by EVN-2, takes nothing
  newer away and still gives what only it states
- A PID-29 that is no date is refused with `AE`
