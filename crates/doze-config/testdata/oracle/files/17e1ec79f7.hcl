module recorddb "app" {
  version = 18
  port    = 5432

  role "app" {
    password = "app"
  }
}

module viewdb "cache" {
  version = 9
  port    = 6379
}
