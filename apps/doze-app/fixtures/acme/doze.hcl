stack = "acme"

defaults {
  names = true
}

app "api" {
  run  = "go run ./cmd/api"
  port = 8080
  env  = { DATABASE_URL = container.db.url, CACHE_URL = container.cache.url }
}

app "web" {
  run     = "pnpm dev"
  port    = 3000
  domains = ["dev.acme.com"]
  env     = { API_URL = app.api.url }
}

app "worker" {
  run = "go run ./cmd/worker"
}

container "db" {
  image = "postgres:17"
  port  = 5432
  env   = { POSTGRES_USER = "app", POSTGRES_PASSWORD = "app", POSTGRES_DB = "app" }
  ready = exec("pg_isready -h 127.0.0.1 -U app")
  url   = "postgres://app:app@$HOST:$PORT/app?sslmode=disable"

  volume "data" { path = "/var/lib/postgresql/data" }
}

container "cache" {
  image = "valkey/valkey:8"
  port  = 6379
  url   = "redis://$HOST:$PORT"

  volume "data" { path = "/data" }
}

task "migrate" {
  run = "go run ./cmd/migrate"
  env = { DATABASE_URL = container.db.url }
}
