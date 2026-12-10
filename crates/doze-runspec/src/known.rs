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
        assert_eq!(kind("ghcr.io/acme/api:1"), Kind::Other);
    }
}
