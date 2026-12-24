# The shared stack: containers every project on this machine can use.
# A project says `use "postgres" {}` and gets a database, a user and a
# password of its own. After an edit: doze up --shared

stack = "shared"

defaults {
  sleep = "2m"
}

container "postgres" {
  image = "postgres:18"
  port  = 5432
  env   = { POSTGRES_PASSWORD = "postgres" }
  ready = exec("pg_isready -h 127.0.0.1 -U postgres")

  volume "data" { path = "/var/lib/postgresql" }

  # One role and one database for each stack, both with the stack's name.
  per_stack {
    setup = <<-SH
      case "$STACK" in
        postgres | template0 | template1 | pg_*)
          echo "a stack called $STACK cannot have a database here: Postgres keeps that name" >&2
          exit 1 ;;
      esac
      psql -q -U postgres -v ON_ERROR_STOP=1 -v stack="$STACK" <<'SQL'
      \getenv password PASSWORD
      SET log_statement = 'none';
      SET log_min_error_statement = 'panic';
      SET log_min_duration_statement = -1;
      SELECT format('CREATE ROLE %I LOGIN', :'stack')
        WHERE NOT EXISTS (SELECT FROM pg_roles WHERE rolname = :'stack') \gexec
      ALTER ROLE :"stack" LOGIN PASSWORD :'password';
      SELECT format('CREATE DATABASE %I OWNER %I', :'stack', :'stack')
        WHERE NOT EXISTS (SELECT FROM pg_database WHERE datname = :'stack') \gexec
      REVOKE ALL ON DATABASE :"stack" FROM PUBLIC;
      SQL
    SH

    remove = <<-SH
      psql -q -U postgres -v ON_ERROR_STOP=1 -v stack="$STACK" <<'SQL'
      DROP DATABASE IF EXISTS :"stack" WITH (FORCE);
      DROP ROLE IF EXISTS :"stack";
      SQL
    SH

    url = "postgres://$STACK:$PASSWORD@$HOST:$PORT/$STACK?sslmode=disable"
  }
}

container "valkey" {
  image = "valkey/valkey:9"
  port  = 6379
  ready = log("Ready to accept connections")

  volume "data" { path = "/data" }

  # A numbered database for each stack, from 1; 0 is left for you. The image
  # has 16, so 15 stacks fit. There is no password, and messages (PUBLISH)
  # reach every stack. If shares.json is lost, the numbers are given out again.
  # `remove` is one script, so a number Valkey refuses empties nothing:
  # `valkey-cli -n 99 flushdb` would go on and empty database 0.
  per_stack {
    numbers = 15
    setup   = "valkey-cli -e select $NUMBER"
    remove  = "valkey-cli -e eval \"redis.call('SELECT', ARGV[1]); return redis.call('FLUSHDB')\" 0 $NUMBER"
    url     = "redis://$HOST:$PORT/$NUMBER"
  }
}
