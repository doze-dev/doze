# map-oracle

The Go test that recorded `crates/doze-map/tests/data/go-flow.json`: how the first doze, written in Go, laid out the map of the
two example projects and of 200 made-up ones. `doze-map`'s tests compare with it. That package is no longer in
`doze-dev/doze`, so the recording cannot be made again without a copy of that code. With one:

    cp tools/map-oracle/zz_oracle_test.go ../doze-go/internal/desk/view/
    (cd ../doze-go && go test ./internal/desk/view -run Oracle)   # writes the JSON; the file says where
    rm ../doze-go/internal/desk/view/zz_oracle_test.go
