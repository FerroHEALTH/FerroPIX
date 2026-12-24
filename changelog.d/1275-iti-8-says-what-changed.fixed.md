- **An HL7 v2 feed message no longer takes away what it leaves out.** An A08
  without PID-29 and PID-30 removed a death the same source had sent, and one
  without PID-7 or PID-8 the birth date or the sex. A field left empty now keeps
  its value and `""` deletes it, as HL7 v2 has it. PID-30 `N` ends a death
- An older HL7 v2 message that arrives after a newer one, by EVN-2, takes nothing
  newer away and still gives what only it states
- A death whose PID-29 has no time zone is kept, by its day. It was left out
  before. A PID-29 that is no date is refused with `AE`
