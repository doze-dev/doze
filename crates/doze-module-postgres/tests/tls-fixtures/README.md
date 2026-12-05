# TLS fixtures for the postgres module's tests

Copies of four files from kafka-server's TLS fixture set (`crates/kafka-server/tests/tls-fixtures`, made by its
`make.sh`, valid to 2126): an EC P-256 leaf chained to a test root, its PKCS#8 key, the root, and the leaf alone. They
were copied when kafka moved to its own repository (2026-12), so this crate reads nothing outside its folder. They are
test material only: never trusted anywhere.
