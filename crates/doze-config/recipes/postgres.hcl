# Postgres: a role and a database for each project, both with the project's name. The role may create users of its own.
# What keeps them all from every other project's data is below. After any change to this file, and for every new Postgres:
# bun tools/shared-postgres/attack.ts (docs/port/containers/shared.md).

recipe "postgres" {
  from   = 16
  before = "a user who may create users can change everybody's"

  image = asked.image
  port  = 5432
  # The image wants a password for the superuser: one that nobody ever learns, and the first setup takes it away. The
  # superuser comes in from inside the container alone.
  command = ["sh", "-c", "POSTGRES_PASSWORD=$(od -An -N16 -tx1 /dev/urandom | tr -d ' \\n') exec docker-entrypoint.sh postgres"]
  ready = exec("pg_isready -h 127.0.0.1 -U postgres")
  sleep = "2m"

  # The image keeps its data one folder up from 18 on.
  volume "data" {
    path = asked.version < 18 ? "/var/lib/postgresql/data" : "/var/lib/postgresql"
  }

  per_stack {
    # - One at a time: two that change one database's rights at once fail.
    # - doze.parts holds the roles doze made, by oid, in a database no project may open. A role of the project's name
    #   that is not in it was made by another project, which may have kept a way into it: it is never taken over.
    # - Whatever a project set or made in a database, a superuser's session looks up names in pg_catalog alone.
    setup = <<-SH
      case "$STACK" in
        postgres | template0 | template1 | pg_* | doze)
          echo "a project called $STACK cannot have a database here: that name is taken by Postgres or doze" >&2
          exit 1 ;;
      esac
      export PGOPTIONS='-c search_path=pg_catalog -c client_min_messages=warning -c log_statement=none -c log_min_error_statement=panic -c log_min_duration_statement=-1'
      refused=$(psql -qX -U postgres -d postgres -v ON_ERROR_STOP=1 -v stack="$STACK" <<'SQL'
      \getenv password PASSWORD
      SELECT pg_advisory_lock(7220) \g /dev/null
      ALTER ROLE postgres PASSWORD NULL;
      REVOKE ALL ON DATABASE postgres, template1 FROM PUBLIC;
      CREATE SCHEMA IF NOT EXISTS doze;
      CREATE TABLE IF NOT EXISTS doze.parts (role oid PRIMARY KEY);
      CREATE TABLE IF NOT EXISTS doze.leftovers (role oid PRIMARY KEY);
      SELECT count(p.role) > 0 AS ours, count(*) > 0 AS there
        FROM pg_roles r LEFT JOIN doze.parts p ON p.role = r.oid WHERE r.rolname = :'stack' \gset
      \if :ours
      \elif :there
        \echo another project has made a database user called :stack here. Give this project another name (stack = "...") or a container of its own, or remove that user
        \quit
      \else
        BEGIN;
        CREATE ROLE :"stack" LOGIN CREATEROLE;
        INSERT INTO doze.parts SELECT oid FROM pg_roles WHERE rolname = :'stack';
        COMMIT;
      \endif
      ALTER ROLE :"stack" LOGIN CREATEROLE PASSWORD :'password';
      SELECT format('CREATE DATABASE %I OWNER %I', :'stack', :'stack')
        WHERE NOT EXISTS (SELECT FROM pg_database WHERE datname = :'stack') \gexec
      REVOKE ALL ON DATABASE :"stack" FROM PUBLIC;
      SQL
      ) || exit
      [ -z "$refused" ] || { echo "$refused" >&2; exit 1; }
    SH

    # The database, and then every role the project made, and those they made (a role is its maker's by a membership
    # that Postgres itself, role 10, granted; one that was only shared with the project is not). A role of this name that
    # doze did not make is left.
    #
    # What the project made as a guest in another project's database stays there, and goes to a new role that has no
    # rights and nobody can use. It must not go to that database's owner: a function or a view that runs with its
    # owner's rights would then read that project's data for whoever may call it.
    remove = <<-SH
      set -e
      export PGOPTIONS='-c search_path=pg_catalog -c client_min_messages=warning -c role=none -c default_transaction_read_only=off -c statement_timeout=0 -c lock_timeout=0 -c transaction_timeout=0'
      psql -qXAt -U postgres -c 'SHOW transaction_timeout' >/dev/null 2>&1 || PGOPTIONS=$${PGOPTIONS% -c transaction_timeout=0}
      as_postgres() { psql -qXAt -U postgres -v ON_ERROR_STOP=1 -v stack="$STACK" -v made="$made" -v heir="$heir" -d "$1"; }
      root=$(as_postgres postgres <<'SQL'
      SELECT to_regclass('doze.parts') IS NOT NULL AS known \gset
      \if :known
        SELECT r.oid FROM pg_roles r JOIN doze.parts p ON p.role = r.oid WHERE r.rolname = :'stack';
      \endif
      SQL
      )
      [ -n "$root" ] || exit 0
      made="WITH RECURSIVE made(role) AS (SELECT $root::oid UNION SELECT a.roleid FROM pg_auth_members a JOIN made ON a.member = made.role WHERE a.admin_option AND a.grantor = 10)"
      as_postgres postgres <<'SQL'
      :made SELECT format('ALTER ROLE %s NOLOGIN', role::regrole) FROM made \gexec
      :made SELECT pg_terminate_backend(pid) FROM pg_stat_activity JOIN made ON usesysid = role \g /dev/null
      SELECT format('ALTER DATABASE %I IS_TEMPLATE false', datname) FROM pg_database WHERE datname = :'stack' \gexec
      DROP DATABASE IF EXISTS :"stack" WITH (FORCE);
      SQL
      heir=$(as_postgres postgres <<'SQL'
      :made SELECT EXISTS (SELECT FROM pg_shdepend d JOIN made ON d.refobjid = role
        WHERE d.refclassid = 'pg_authid'::regclass AND d.deptype = 'o') AS owns \gset
      \if :owns
        SELECT 'doze_left_' || replace(gen_random_uuid()::text, '-', '') AS heir \gset
        BEGIN;
        CREATE ROLE :"heir" NOLOGIN;
        INSERT INTO doze.leftovers SELECT oid FROM pg_roles WHERE rolname = :'heir';
        COMMIT;
        \echo :heir
      \endif
      SQL
      )
      databases=$(as_postgres postgres <<'SQL'
      SELECT datname FROM pg_database WHERE datallowconn AND datname <> 'template1';
      SQL
      )
      while read -r database; do
        as_postgres "$database" <<'SQL'
        :made SELECT format('REASSIGN OWNED BY %s TO %I', string_agg(role::regrole::text, ', '), :'heir')
          FROM made HAVING :'heir' <> '' \gexec
        :made SELECT 'DROP OWNED BY ' || string_agg(role::regrole::text, ', ') FROM made \gexec
      SQL
      done <<ALL
      $databases
      ALL
      as_postgres postgres <<'SQL'
      BEGIN;
      :made SELECT 'DROP ROLE ' || string_agg(role::regrole::text, ', ') FROM made \gexec
      SELECT format('DROP ROLE %s', role::regrole) FROM doze.leftovers JOIN pg_roles r ON r.oid = role
        WHERE NOT EXISTS (SELECT FROM pg_shdepend WHERE refclassid = 'pg_authid'::regclass AND refobjid = role) \gexec
      DELETE FROM doze.parts p WHERE NOT EXISTS (SELECT FROM pg_roles r WHERE r.oid = p.role);
      DELETE FROM doze.leftovers p WHERE NOT EXISTS (SELECT FROM pg_roles r WHERE r.oid = p.role);
      COMMIT;
      SQL
    SH

    url = "postgres://$STACK:$PASSWORD@$HOST:$PORT/$STACK?sslmode=disable"
  }
}
