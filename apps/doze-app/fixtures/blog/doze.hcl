stack = "blog"

app "web" {
  run  = "bun run dev"
  port = 4321
  env  = { DATABASE_HOST = container.db.address }
}

container "db" {
  image       = "postgres:18"
  shared      = true
  shared_name = "analytics"
  command     = ["postgres", "-c", "wal_level=logical"]
  env         = { POSTGRES_PASSWORD = env("BLOG_DB_PASSWORD") }
}

container "jobs" {
  image  = "rabbitmq:4"
  shared = true
}
