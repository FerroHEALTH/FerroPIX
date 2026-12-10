- The server and the console check tokens with `ferrohealth-smart` 0.41.4,
  which hands the listener's client certificate to the gate, and the tests
  of `ihe-iti` 0.40.2 and `nl-generic-functions` 0.40.3 build their
  outbound clients with it.
