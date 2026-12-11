## The repository split (2026-12-06): the kafka and aws lines moved out

doze-kafka's and doze-aws's lines (and their history) are in `xtask/weight-limits.txt` of doze-broker and doze-cloud,
weighed by their own `weight-kafka` and `weight-aws` jobs; the containers engine's line is in doze-containers. This
repository weighs doze (doze-cli) and the app. Sections only about kafka or aws moved with them, to docs/port/weight.md
in doze-broker and doze-cloud; the ones above that mention them also hold core's rules or core crates, so they stay.
