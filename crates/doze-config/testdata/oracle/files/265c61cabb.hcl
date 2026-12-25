# local.override.doze.hcl
module recorddb "db" {
  port = 5499
}

app "admin" {
  enabled = false
}

module kafka "events" {
  sleep = "never"
}
