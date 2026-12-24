# Valkey: a numbered database for each project, from 1; 0 is left for you. The image has 16, so 15 projects fit. There
# is no password between them, and messages (PUBLISH) reach every project.

recipe "valkey/valkey" {
  image = asked.image
  port  = 6379
  ready = log("Ready to accept connections")
  sleep = "2m"

  volume "data" { path = "/data" }

  # `remove` is one script, so a number Valkey refuses empties nothing: `valkey-cli -n 99 flushdb` would go on and empty
  # database 0.
  per_stack {
    numbers = 15
    setup   = "valkey-cli -e select $NUMBER"
    remove  = "valkey-cli -e eval \"redis.call('SELECT', ARGV[1]); return redis.call('FLUSHDB')\" 0 $NUMBER"
    url     = "redis://$HOST:$PORT/$NUMBER"
  }
}
