- A late or repeated message about a patient whose number passed on is never written over
  the patient who has the number now, in ITI-104 and ITI-8. A period of now counts as the
  present patient's when it begins after the last day of the former one, or is the one sent
  before. A number that was removed passes on to another patient, who gets a record of their
  own, and a removal or a merge that is sent again leaves that patient alone. An older ITI-8
  message about somebody with another given name and birth year is refused.
- A last day that was sent stands until a message states another period. A message without a
  period took it away, and the next patient was then written over the one before. The Source
  gets a warning when it sends the number without a period after its last day.
- A patient who differs from the one who has the number, both with a first day and not the
  same one, is refused with `422` or `AE`, and the answer says what to send.
