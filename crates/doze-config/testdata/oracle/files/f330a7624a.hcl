defaults {
  sleep = "10m"
}

module recorddb "db" {
  version = 18
  sleep   = "30m"
}

app "orders" {
  run   = "go run ./services/orders"
  port  = 8003
  sleep = "never"
}
