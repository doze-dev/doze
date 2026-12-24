# Postgres: a role and a database for each project, both with the project's name.

recipe "postgres" {
  from   = 16
  before = "a user who may create users can change everybody's"

  image = asked.image
  port  = 5432
  env   = { POSTGRES_PASSWORD = "postgres" }
  ready = exec("pg_isready -h 127.0.0.1 -U postgres")
  sleep = "2m"

  # The image keeps its data one folder up from 18 on.
  volume "data" {
    path = asked.version < 18 ? "/var/lib/postgresql/data" : "/var/lib/postgresql"
  }

  per_stack {
    setup = <<-SH
      case "$STACK" in
        postgres | template0 | template1 | pg_*)
          echo "a stack called $STACK cannot have a database here: Postgres keeps that name" >&2
          exit 1 ;;
      esac
      until pg_isready -q -h 127.0.0.1; do sleep 0.1; done
      psql -q -U postgres -v ON_ERROR_STOP=1 -v stack="$STACK" <<'SQL'
      \getenv password PASSWORD
      SELECT format('CREATE ROLE %I LOGIN', :'stack')
        WHERE NOT EXISTS (SELECT FROM pg_roles WHERE rolname = :'stack') \gexec
      ALTER ROLE :"stack" LOGIN PASSWORD :'password';
      SELECT format('CREATE DATABASE %I OWNER %I', :'stack', :'stack')
        WHERE NOT EXISTS (SELECT FROM pg_database WHERE datname = :'stack') \gexec
      REVOKE ALL ON DATABASE :"stack" FROM PUBLIC;
      SQL
    SH

    remove = <<-SH
      until pg_isready -q -h 127.0.0.1; do sleep 0.1; done
      psql -q -U postgres -v ON_ERROR_STOP=1 -v stack="$STACK" <<'SQL'
      DROP DATABASE IF EXISTS :"stack" WITH (FORCE);
      DROP ROLE IF EXISTS :"stack";
      SQL
    SH

    url = "postgres://$STACK:$PASSWORD@$HOST:$PORT/$STACK?sslmode=disable"
  }
}
