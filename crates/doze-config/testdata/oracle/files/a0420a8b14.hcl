
module viewdb "events" {
  version = 9
}
module viewdb "cache" {
  version  = 9
  wakes_on = [module.events]
}
