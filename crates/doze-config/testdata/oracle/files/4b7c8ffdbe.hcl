
module recorddb "db" { version = 16 }
app "api" {
  run = "x"
  env = { DATABASE_URL = recorddb.db.url }
}
