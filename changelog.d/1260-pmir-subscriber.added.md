- `ihe-iti` 0.45.3: `PmirSubscriber::enable` and `disable` update a subscription
  (PMIR 1.6.0 §2:3.94.4.4), so a subscriber starts its feed again itself. The
  feed reader hands over each identifier's type, and the names, the birth date
  and the administrative gender of a patient. A message with a gender or a name
  use FHIR R4 does not define is refused
