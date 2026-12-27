//! What an image is known to be, by its name alone: a web server (reached by http), a database or cache with a
//! command-line client of its own (reached at its port, never by http), or not known. Doze Containers says a
//! container's address by it (doze-containers-view's `address`), and a stack fronts a container block by it: a
//! postgres block is never made an http route (docs/containers/addresses.md).

/// What an image is known to be, by its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A web server: http by name.
    Web,
    /// A database or cache with a client of its own, and that client's line.
    Client(Client),
    /// Not known.
    Other,
}

/// A command-line client a known image is reached with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Client {
    Psql,
    Mysql,
    RedisCli,
    ValkeyCli,
    Mongosh,
    /// SQL Server's.
    Sqlcmd,
}

impl Client {
    /// The line that connects to `host`:`port`.
    #[must_use]
    pub fn line(self, host: &str, port: u16) -> String {
        match self {
            Client::Psql => format!("psql -h {host} -p {port} -U postgres"),
            Client::Mysql => format!("mysql -h {host} -P {port} -u root -p"),
            Client::RedisCli => format!("redis-cli -h {host} -p {port}"),
            Client::ValkeyCli => format!("valkey-cli -h {host} -p {port}"),
            Client::Mongosh => format!("mongosh --host {host} --port {port}"),
            Client::Sqlcmd => format!("sqlcmd -S {host},{port} -U sa -C"),
        }
    }
}

/// An option in a URL's query that says how to sign in, and where the client takes it: each a template with the option's
/// name (`{sslmode}`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueryOption {
    pub name: &'static str,
    /// The client's arguments for it; none when it has a variable.
    pub args: &'static [&'static str],
    /// The client's variable for it.
    pub env: Option<&'static str>,
}

/// A client as a command to run: its program, its arguments and the variables it is given, each a template with
/// `{host}`, `{port}`, `{user}`, `{database}`, `{password}` and its [`Client::query_options`]' names for whoever knows
/// them to fill in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    pub program: &'static str,
    pub args: Vec<&'static str>,
    /// A password is given here, in the client's own variable for it, never in `args`, where `ps` shows it.
    pub env: Vec<(&'static str, String)>,
    /// Other programs taking the same arguments, tried in order when `program` is not installed. A full path is where an
    /// image has it, for a client that is not on its `PATH`, and is only looked for in the container.
    pub fallbacks: Vec<&'static str>,
}

/// A program, what it is always given, what for a user and for a database, the variable of its password, and other
/// programs that take the same.
type Parts = (
    &'static str,
    Vec<&'static str>,
    &'static [&'static str],
    &'static [&'static str],
    Option<&'static str>,
    Vec<&'static str>,
);

impl Client {
    /// The client that speaks a URL's scheme (`postgres`, `redis`, …, in lower case), when one is known.
    #[must_use]
    pub fn for_scheme(scheme: &str) -> Option<Client> {
        match scheme {
            "postgres" | "postgresql" => Some(Client::Psql),
            "mysql" | "mariadb" => Some(Client::Mysql),
            "redis" => Some(Client::RedisCli),
            "valkey" => Some(Client::ValkeyCli),
            "mongodb" => Some(Client::Mongosh),
            "sqlserver" | "mssql" => Some(Client::Sqlcmd),
            _ => None,
        }
    }

    /// The option of a URL's query that names the database, for a scheme whose path does not.
    #[must_use]
    pub fn database_option(self) -> Option<&'static str> {
        (self == Client::Sqlcmd).then_some("database")
    }

    /// The options of a URL's query that this client is given. Any other is left out: the client then does as it does
    /// without it.
    #[must_use]
    pub fn query_options(self) -> &'static [QueryOption] {
        match self {
            Client::Psql => &[
                QueryOption {
                    name: "sslmode",
                    args: &[],
                    env: Some("PGSSLMODE"),
                },
                QueryOption {
                    name: "options",
                    args: &[],
                    env: Some("PGOPTIONS"),
                },
            ],
            // The database the user was made in, when it is not the one opened: the official image makes its root
            // user in `admin`.
            Client::Mongosh => &[QueryOption {
                name: "authSource",
                args: &["--authenticationDatabase", "{authSource}"],
                env: None,
            }],
            Client::Mysql | Client::RedisCli | Client::ValkeyCli | Client::Sqlcmd => &[],
        }
    }

    /// The parts of its command, for a URL that has them all.
    fn parts(self) -> Parts {
        match self {
            Client::Psql => (
                "psql",
                vec!["-h", "{host}", "-p", "{port}"],
                &["-U", "{user}"],
                &["-d", "{database}"],
                Some("PGPASSWORD"),
                vec![],
            ),
            Client::Mysql => (
                "mysql",
                vec!["--host={host}", "--port={port}", "--protocol=TCP"],
                &["--user={user}"],
                &["{database}"],
                Some("MYSQL_PWD"),
                vec!["mariadb"],
            ),
            Client::RedisCli | Client::ValkeyCli => {
                let valkey = self == Client::ValkeyCli;
                (
                    if valkey { "valkey-cli" } else { "redis-cli" },
                    vec!["-h", "{host}", "-p", "{port}"],
                    &["--user", "{user}"],
                    &["-n", "{database}"],
                    Some("REDISCLI_AUTH"),
                    vec![if valkey { "redis-cli" } else { "valkey-cli" }],
                )
            }
            // mongosh has no variable for a password: given a user and none, it asks for it.
            Client::Mongosh => (
                "mongosh",
                vec!["--host", "{host}", "--port", "{port}"],
                &["-u", "{user}"],
                &["{database}"],
                None,
                vec![],
            ),
            // `-C`: the server signs its own certificate, and the client refuses that by itself. Microsoft's image has it in
            // a folder of its own.
            Client::Sqlcmd => (
                "sqlcmd",
                vec!["-S", "{host},{port}", "-C"],
                &["-U", "{user}"],
                &["-d", "{database}"],
                Some("SQLCMDPASSWORD"),
                vec![
                    "/opt/mssql-tools18/bin/sqlcmd",
                    "/opt/mssql-tools/bin/sqlcmd",
                ],
            ),
        }
    }

    /// The command that connects, signed in as the URL says when it names a `user`, with the `options` of its query
    /// (of [`Self::query_options`]), and on its `database` when it names one: an argument for a part the URL does not
    /// have is left out, never given empty.
    #[must_use]
    pub fn command(self, user: bool, options: &[QueryOption], database: bool) -> Command {
        let (program, mut args, user_arg, database_arg, password, fallbacks) = self.parts();
        if user {
            args.extend(user_arg);
        }
        let mut env: Vec<(&'static str, String)> = password
            .map(|var| (var, "{password}".to_owned()))
            .into_iter()
            .collect();
        for o in options {
            args.extend(o.args);
            env.extend(o.env.map(|var| (var, format!("{{{}}}", o.name))));
        }
        if database {
            args.extend(database_arg);
        }
        Command {
            program,
            args,
            env,
            fallbacks,
        }
    }
}

/// What `image` is known to be: its repository's last part, without registry, tag or digest (`postgres:17`,
/// `docker.io/library/redis`, `bitnami/postgresql@sha256:…`).
#[must_use]
pub fn kind(image: &str) -> Kind {
    let name = image.split('@').next().unwrap_or(image);
    let last = name.rsplit('/').next().unwrap_or(name);
    let repo = last.split(':').next().unwrap_or(last).to_ascii_lowercase();
    if repo == "server" && name.contains("mssql/") {
        return Kind::Client(Client::Sqlcmd);
    }
    match repo.as_str() {
        "nginx" | "httpd" | "caddy" | "traefik" | "apache" | "nginx-unprivileged" | "openresty" => {
            Kind::Web
        }
        "postgres" | "postgresql" | "postgis" | "timescaledb" | "pgvector" => {
            Kind::Client(Client::Psql)
        }
        "mysql" | "mariadb" | "percona" | "percona-server" => Kind::Client(Client::Mysql),
        "redis" | "redis-stack-server" | "keydb" | "kvrocks" | "dragonfly" => {
            Kind::Client(Client::RedisCli)
        }
        "valkey" => Kind::Client(Client::ValkeyCli),
        "mongo" | "mongodb" | "mongodb-community-server" => Kind::Client(Client::Mongosh),
        "azure-sql-edge" => Kind::Client(Client::Sqlcmd),
        _ => Kind::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn images_are_known_by_their_repository_alone() {
        assert_eq!(
            kind("docker.io/library/postgres:17@sha256:ab"),
            Kind::Client(Client::Psql)
        );
        assert_eq!(kind("bitnami/mariadb"), Kind::Client(Client::Mysql));
        assert_eq!(kind("valkey/valkey:8"), Kind::Client(Client::ValkeyCli));
        assert_eq!(kind("localhost:5000/nginx"), Kind::Web);
        assert_eq!(
            kind("mcr.microsoft.com/mssql/server:2022-latest"),
            Kind::Client(Client::Sqlcmd)
        );
        assert_eq!(kind("acme/server"), Kind::Other);
        assert_eq!(kind("ghcr.io/acme/api:1"), Kind::Other);
    }

    #[test]
    fn a_scheme_names_its_client_and_an_unknown_one_names_none() {
        for (scheme, want) in [
            ("postgres", Some(Client::Psql)),
            ("postgresql", Some(Client::Psql)),
            ("mysql", Some(Client::Mysql)),
            ("mariadb", Some(Client::Mysql)),
            ("redis", Some(Client::RedisCli)),
            ("valkey", Some(Client::ValkeyCli)),
            ("mongodb", Some(Client::Mongosh)),
            ("sqlserver", Some(Client::Sqlcmd)),
            ("mssql", Some(Client::Sqlcmd)),
            ("amqp", None),
            ("http", None),
            ("", None),
        ] {
            assert_eq!(Client::for_scheme(scheme), want, "{scheme}");
        }
    }

    #[test]
    fn a_command_names_only_the_parts_the_url_has_and_no_password_in_its_arguments() {
        let all = [
            Client::Psql,
            Client::Mysql,
            Client::RedisCli,
            Client::ValkeyCli,
            Client::Mongosh,
            Client::Sqlcmd,
        ];
        for c in all {
            let bare = c.command(false, &[], false);
            assert!(
                !bare
                    .args
                    .iter()
                    .any(|a| a.contains("{user}") || a.contains("{database}")),
                "{c:?}: {:?}",
                bare.args
            );
            let full = c.command(true, c.query_options(), true);
            for part in ["{host}", "{port}", "{user}", "{database}"] {
                assert!(full.args.iter().any(|a| a.contains(part)), "{c:?}: {part}");
            }
            for o in c.query_options() {
                let part = format!("{{{}}}", o.name);
                assert!(
                    full.args.contains(&part.as_str()) || full.env.iter().any(|(_, v)| *v == part),
                    "{c:?}: {part}"
                );
            }
            assert!(!full.args.iter().any(|a| a.contains("{password}")), "{c:?}");
        }
        let psql = Client::Psql.command(true, &[], true);
        assert_eq!(
            psql.args,
            [
                "-h",
                "{host}",
                "-p",
                "{port}",
                "-U",
                "{user}",
                "-d",
                "{database}"
            ]
        );
        assert_eq!(psql.env, [("PGPASSWORD", "{password}".to_owned())]);
        let valkey = Client::ValkeyCli.command(false, &[], true);
        assert_eq!(
            (valkey.program, valkey.fallbacks.as_slice()),
            ("valkey-cli", ["redis-cli"].as_slice())
        );
        assert_eq!(
            valkey.args,
            ["-h", "{host}", "-p", "{port}", "-n", "{database}"]
        );
    }
}
