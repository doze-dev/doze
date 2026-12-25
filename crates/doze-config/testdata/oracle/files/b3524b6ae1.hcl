# doze.hcl — your whole local backend, declared
module recorddb "app"   { version = 16 }
module viewdb   "cache" { version = 9 }
module aws "cloud" {
  port = 4566
  bucket "uploads" {}
}
