- `ihe-iti` 0.45.3: `PmirSubscriber::switch` turns a subscription on or off
  (PMIR 1.6.0 §2:3.94.4.4), so a subscriber starts its feed again itself. `current` reads the status with
  the text of the latest error and what the Registry states in an extension. The
  feed reader hands over each identifier's type, and the names, the birth date
  and the administrative gender of a patient. A message with a gender or a name
  use FHIR R4 does not define is refused
- `ihe-iti` 0.45.3: `PdqmClient::retrieve` reads one patient by its resource id as
  it stands now (ITI-78, PDQm 3.2.0 §2:3.78.4.3), a merged one with what replaced
  it, and `PatientIdentity::read` reads from it what a feed message gives
