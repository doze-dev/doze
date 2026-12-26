//! The well-known images: for each, how a project shows it uses one, and what its `container` block needs. It is
//! recipe data for `doze init` and `doze add`, and nothing else in doze reads it: once the block is written, it says
//! everything there is to know, and a person may change any of it.
//!
//! A recipe is found by an image of a Compose file, a package a project depends on, or a variable its code reads.
//! Recipes that `speak` the same protocol answer for one another: code that needs Redis is answered by the Valkey, the
//! Redis or the KVRocks a Compose file runs, and by the first recipe here that speaks it when there is none.

use crate::image::Image;

/// What an app's variable is given of a container.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Attr {
    Url,
    Address,
    Host,
}

impl Attr {
    pub fn word(self) -> &'static str {
        match self {
            Attr::Url => "url",
            Attr::Address => "address",
            Attr::Host => "host",
        }
    }
}

/// Where the image keeps its data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Data {
    None,
    /// The image writes there whatever it is told.
    At(&'static str),
    /// The same, and the image declares a volume there: one mounted above it is hidden by the image's own.
    Volume(&'static str),
    /// Only with the recipe's own command or variables; the image alone keeps nothing.
    Asked(&'static str),
    /// Postgres: one folder up to 17, another from 18.
    Postgres,
}

/// The variables an image takes its first user from, and how that reads in a URL.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Login {
    pub user: &'static [&'static str],
    pub password: &'static [&'static str],
    pub database: &'static [&'static str],
    /// The user there is without one of `user`; empty when the image then asks for no login.
    pub admin: &'static str,
    /// The administrator's password, when it is not `password`.
    pub admin_password: &'static [&'static str],
    /// Set when the image makes the administrator's password up.
    pub made_up: &'static [&'static str],
    /// The database is named after the user when nothing names it.
    pub database_is_user: bool,
    /// What the URL ends with.
    pub query: &'static str,
    /// `query` is said only with a login.
    pub query_with_login: bool,
}

/// A port of an image beside its main one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Beside {
    /// What its block is called.
    pub name: &'static str,
    /// The port inside the container.
    pub port: u16,
    /// The word in the tag of the images that have it; empty when all do.
    pub tag: &'static str,
}

impl Beside {
    /// Whether `image` has it.
    pub(crate) fn is_in(&self, image: &str) -> bool {
        Image::read(image).tag.contains(self.tag)
    }

    /// The tag of `version` that has it: its word is after the number and before `-alpine` (`4-management-alpine`), and
    /// the newest one is the word alone. Of any other tag it is not known whether there is one, so that stays as it is.
    fn tag_at(&self, version: &str) -> String {
        let (number, alpine) = match version.strip_suffix("alpine") {
            Some(number) => (number.strip_suffix('-').unwrap_or(number), "-alpine"),
            None => (version, ""),
        };
        let word = self.tag;
        match number {
            "" | "latest" => format!("{word}{alpine}"),
            n if n.chars().all(|c| c.is_ascii_digit() || c == '.') => format!("{n}-{word}{alpine}"),
            _ => version.to_owned(),
        }
    }
}

/// One image doze knows how to set up.
#[derive(Debug, Clone, Copy)]
pub struct Recipe {
    /// What `doze add` calls it.
    pub name: &'static str,
    /// The name a new block gets.
    pub label: &'static str,
    /// What it is, in a line (`doze init --wizard`).
    pub about: &'static str,
    /// The protocol, which says what may answer for what.
    pub speaks: &'static str,
    /// An app that reads it waits for the project's migration.
    pub database: bool,
    /// The image and tag of a new block; empty when nobody publishes one.
    pub image: &'static str,
    /// The images the whole recipe holds for.
    pub images: &'static [&'static str],
    /// Images of the same protocol on the same port that are set up in a way of their own: only those two hold.
    pub kin: &'static [&'static str],
    /// Go import-path prefixes, and package names, that mean a project uses it.
    pub go: &'static [&'static str],
    pub npm: &'static [&'static str],
    pub pypi: &'static [&'static str],
    pub cargo: &'static [&'static str],
    /// Variables that mean it, the one an app usually reads first.
    pub vars: &'static [(&'static str, Attr)],
    /// The port inside the container.
    pub port: u16,
    /// The port of its web page, beside that.
    pub beside: Option<Beside>,
    /// The flags, settings and variables that give the program another port.
    pub port_words: &'static [&'static str],
    pub data: Data,
    /// Variables without which its data is lost from view when its container is made anew.
    pub keeps: &'static [(&'static str, &'static str)],
    /// A new block's variables and command.
    pub env: &'static [(&'static str, &'static str)],
    pub command: &'static [&'static str],
    /// The `ready` expression; `{user}` is the login's user, and `{password}` the variable with its password.
    pub ready: &'static str,
    /// Variables of which one must be set so for `ready` to hold: without them it is the port that is asked.
    pub ready_with: &'static [(&'static str, &'static str)],
    pub ready_timeout: &'static str,
    /// A line to write above every block that asks with `ready`.
    pub ready_note: &'static str,
    /// The scheme of its URL; empty when it is http with no login in it, which needs none written.
    pub scheme: &'static str,
    pub login: Option<Login>,
    /// Variables the image reads only while its volume is empty: changed later they do nothing.
    pub first: &'static [&'static str],
    /// A line to write above every block of it.
    pub note: &'static str,
    /// The program on the PATH that is it, and its `run` line (`--as installed`); empty when doze knows neither.
    pub binary: &'static str,
    pub run: &'static str,
}

const NONE: Recipe = Recipe {
    name: "",
    label: "",
    about: "",
    speaks: "",
    database: false,
    image: "",
    images: &[],
    kin: &[],
    go: &[],
    npm: &[],
    pypi: &[],
    cargo: &[],
    vars: &[],
    port: 0,
    port_words: &["--port"],
    data: Data::None,
    keeps: &[],
    env: &[],
    command: &[],
    ready: "tcp()",
    ready_with: &[],
    ready_timeout: "",
    ready_note: "",
    scheme: "",
    login: None,
    first: &[],
    note: "",
    beside: None,
    binary: "",
    run: "",
};

const LOGIN: Login = Login {
    user: &[],
    password: &[],
    database: &[],
    admin: "",
    admin_password: &[],
    made_up: &[],
    database_is_user: false,
    query: "",
    query_with_login: false,
};

const POSTGRES: Recipe = Recipe {
    name: "postgres",
    label: "db",
    about: "PostgreSQL, the relational database",
    speaks: "postgres",
    database: true,
    image: "postgres:18",
    images: &[
        "postgres",
        "postgis/postgis",
        "pgvector/pgvector",
        "timescale/timescaledb",
    ],
    go: &[
        "github.com/jackc/pgx",
        "github.com/lib/pq",
        "gorm.io/driver/postgres",
        "github.com/uptrace/bun/driver/pgdriver",
    ],
    npm: &["pg", "postgres", "pg-promise"],
    pypi: &["psycopg", "psycopg2", "psycopg2-binary", "asyncpg"],
    cargo: &["tokio-postgres", "postgres"],
    vars: &[
        ("DATABASE_URL", Attr::Url),
        ("POSTGRES_URL", Attr::Url),
        ("POSTGRESQL_URL", Attr::Url),
        ("POSTGRES_DSN", Attr::Url),
        ("PG_URL", Attr::Url),
        ("PGHOST", Attr::Host),
    ],
    port: 5432,
    port_words: &["-p", "--port", "port", "PGPORT"],
    data: Data::Postgres,
    env: &[
        ("POSTGRES_USER", "app"),
        ("POSTGRES_PASSWORD", "app"),
        ("POSTGRES_DB", "app"),
    ],
    // Over TCP: the server the image sets itself up with listens on its socket only, and would pass.
    ready: "exec(\"pg_isready -h 127.0.0.1 -U {user}\")",
    scheme: "postgres",
    login: Some(Login {
        user: &["POSTGRES_USER"],
        password: &["POSTGRES_PASSWORD"],
        database: &["POSTGRES_DB"],
        admin: "postgres",
        database_is_user: true,
        query: "?sslmode=disable",
        ..LOGIN
    }),
    first: &[
        "POSTGRES_USER",
        "POSTGRES_PASSWORD",
        "POSTGRES_DB",
        "POSTGRES_INITDB_ARGS",
        "POSTGRES_HOST_AUTH_METHOD",
    ],
    ..NONE
};

const VALKEY: Recipe = Recipe {
    name: "valkey",
    label: "cache",
    about: "Valkey, a cache that speaks Redis",
    speaks: "redis",
    image: "valkey/valkey:9",
    images: &["valkey/valkey"],
    go: &[
        "github.com/redis/go-redis",
        "github.com/go-redis/redis",
        "github.com/gomodule/redigo",
        "github.com/valkey-io/valkey-go",
    ],
    npm: &["redis", "ioredis", "bullmq"],
    pypi: &["redis", "valkey"],
    cargo: &["redis", "fred"],
    vars: &[
        ("REDIS_URL", Attr::Url),
        ("VALKEY_URL", Attr::Url),
        ("REDIS_ADDR", Attr::Address),
        ("CACHE_ADDR", Attr::Address),
    ],
    port: 6379,
    data: Data::At("/data"),
    // A server that asks for a password is up, and one still reading its data answers LOADING.
    ready: "exec(\"valkey-cli ping | grep -qE 'PONG|NOAUTH'\")",
    scheme: "redis",
    ..NONE
};

const REDIS: Recipe = Recipe {
    name: "redis",
    about: "Redis, the cache",
    image: "redis:8",
    images: &["redis"],
    go: &[],
    npm: &[],
    pypi: &[],
    cargo: &[],
    vars: &[],
    data: Data::Volume("/data"),
    ready: "exec(\"redis-cli ping | grep -qE 'PONG|NOAUTH'\")",
    ..VALKEY
};

const KVROCKS: Recipe = Recipe {
    name: "kvrocks",
    label: "store",
    about: "KVRocks, a store on disk that speaks Redis",
    image: "apache/kvrocks:2.17.0",
    images: &["apache/kvrocks"],
    port: 6666,
    data: Data::Volume("/var/lib/kvrocks"),
    ready: "exec(\"redis-cli -p 6666 ping | grep -qE 'PONG|NOAUTH'\")",
    ..REDIS
};

const MARIADB: Recipe = Recipe {
    name: "mariadb",
    label: "sql",
    about: "MariaDB, a relational database that speaks MySQL",
    speaks: "mysql",
    database: true,
    image: "mariadb:11.8",
    images: &["mariadb"],
    go: &["github.com/go-sql-driver/mysql"],
    npm: &["mysql", "mysql2", "mariadb"],
    pypi: &["mysqlclient", "pymysql", "mariadb"],
    cargo: &["mysql", "mysql-async"],
    vars: &[("MYSQL_URL", Attr::Url), ("MARIADB_URL", Attr::Url)],
    port: 3306,
    port_words: &["-P", "--port", "MYSQL_TCP_PORT"],
    data: Data::Volume("/var/lib/mysql"),
    env: &[
        ("MARIADB_USER", "app"),
        ("MARIADB_PASSWORD", "app"),
        ("MARIADB_DATABASE", "app"),
        ("MARIADB_ROOT_PASSWORD", "app"),
    ],
    // Its port, which only the finished server opens: older images have no `healthcheck.sh`, newer no `mysqladmin`.
    ready: "tcp()",
    scheme: "mysql",
    login: Some(Login {
        user: &["MARIADB_USER", "MYSQL_USER"],
        password: &["MARIADB_PASSWORD", "MYSQL_PASSWORD"],
        database: &["MARIADB_DATABASE", "MYSQL_DATABASE"],
        admin: "root",
        admin_password: &["MARIADB_ROOT_PASSWORD", "MYSQL_ROOT_PASSWORD"],
        made_up: &["MARIADB_RANDOM_ROOT_PASSWORD", "MYSQL_RANDOM_ROOT_PASSWORD"],
        ..LOGIN
    }),
    first: &[
        "MARIADB_USER",
        "MARIADB_PASSWORD",
        "MARIADB_DATABASE",
        "MARIADB_ROOT_PASSWORD",
        "MARIADB_ROOT_HOST",
        "MYSQL_USER",
        "MYSQL_PASSWORD",
        "MYSQL_DATABASE",
        "MYSQL_ROOT_PASSWORD",
        "MYSQL_ROOT_HOST",
    ],
    ..NONE
};

const MYSQL: Recipe = Recipe {
    name: "mysql",
    about: "MySQL, the relational database",
    image: "mysql:8.4",
    images: &["mysql"],
    go: &[],
    npm: &[],
    pypi: &[],
    cargo: &[],
    vars: &[],
    env: &[
        ("MYSQL_USER", "app"),
        ("MYSQL_PASSWORD", "app"),
        ("MYSQL_DATABASE", "app"),
        ("MYSQL_ROOT_PASSWORD", "app"),
    ],
    // Over TCP: the server the image sets itself up with takes no connections from the network.
    //
    // It signs in, which is not to learn more (a refused login is a server that answers) but for the drivers. From 8.0 an
    // account's password is checked with caching_sha2_password: whole the first time after each start, which takes TLS or
    // the server's public key, and from then on in a short form that takes neither. mysql2, mariadb (npm) and Bun use
    // no TLS unless told to and refuse to ask for the key, so with the plain url they failed until some other client had
    // signed in. The probe is that client, at each start. Bun before 1.5 is not helped: it asks for the key all the
    // same. mysql_native_password would help it, but is off by default in 8.4 and gone in 9, where an account created
    // with it can no longer sign in, so a volume from 8 would be locked.
    ready: "exec(\"mysqladmin ping -h 127.0.0.1 -u{user} --password={password} --silent\")",
    login: Some(Login {
        user: &["MYSQL_USER"],
        password: &["MYSQL_PASSWORD"],
        database: &["MYSQL_DATABASE"],
        admin: "root",
        admin_password: &["MYSQL_ROOT_PASSWORD"],
        made_up: &["MYSQL_RANDOM_ROOT_PASSWORD"],
        ..LOGIN
    }),
    first: &[
        "MYSQL_USER",
        "MYSQL_PASSWORD",
        "MYSQL_DATABASE",
        "MYSQL_ROOT_PASSWORD",
        "MYSQL_ROOT_HOST",
    ],
    ready_note: "`ready` signs this block's user in at each start, so drivers can use its plain url without TLS, but Bun before 1.5 needs ?sslmode=require; another account needs that with any Bun, and ?allowPublicKeyRetrieval=true with mysql2 and mariadb",
    ..MARIADB
};

const MONGO: Recipe = Recipe {
    name: "mongo",
    label: "mongo",
    about: "MongoDB, the document database",
    speaks: "mongodb",
    database: true,
    image: "mongo:8.0",
    images: &["mongo"],
    kin: &["ferretdb/ferretdb"],
    go: &["go.mongodb.org/mongo-driver"],
    npm: &["mongodb", "mongoose"],
    pypi: &["pymongo", "motor", "mongoengine"],
    cargo: &["mongodb"],
    vars: &[
        ("MONGODB_URI", Attr::Url),
        ("MONGODB_URL", Attr::Url),
        ("MONGO_URL", Attr::Url),
        ("MONGO_URI", Attr::Url),
    ],
    port: 27017,
    data: Data::Volume("/data/db"),
    scheme: "mongodb",
    login: Some(Login {
        user: &["MONGO_INITDB_ROOT_USERNAME"],
        password: &["MONGO_INITDB_ROOT_PASSWORD"],
        database: &["MONGO_INITDB_DATABASE"],
        query: "?authSource=admin",
        query_with_login: true,
        ..LOGIN
    }),
    first: &[
        "MONGO_INITDB_ROOT_USERNAME",
        "MONGO_INITDB_ROOT_PASSWORD",
        "MONGO_INITDB_DATABASE",
    ],
    binary: "mongod",
    run: "mongod --dbpath $DATA --bind_ip $HOST --port $PORT",
    ..NONE
};

const TEMPORAL: Recipe = Recipe {
    name: "temporal",
    label: "temporal",
    about: "Temporal, durable workflows (its development server)",
    speaks: "temporal",
    image: "temporalio/temporal:1.11.0",
    images: &["temporalio/temporal"],
    kin: &["temporalio/auto-setup", "temporalio/server"],
    go: &["go.temporal.io/sdk"],
    npm: &["@temporalio/client", "@temporalio/worker"],
    pypi: &["temporalio"],
    cargo: &["temporalio-sdk", "temporalio-client"],
    vars: &[("TEMPORAL_ADDRESS", Attr::Address)],
    port: 7233,
    port_words: &["-p", "--port"],
    data: Data::Asked("/home/temporal"),
    command: &[
        "server",
        "start-dev",
        "--ip",
        "0.0.0.0",
        "--db-filename",
        "/home/temporal/temporal.db",
    ],
    ready: "exec(\"temporal operator cluster health\")",
    scheme: "grpc",
    beside: Some(Beside {
        name: "web",
        port: 8233,
        tag: "",
    }),
    ..NONE
};

const RABBITMQ: Recipe = Recipe {
    name: "rabbitmq",
    label: "rabbitmq",
    about: "RabbitMQ, a message broker",
    speaks: "amqp",
    image: "rabbitmq:4-management",
    images: &["rabbitmq"],
    port: 5672,
    beside: Some(Beside {
        name: "web",
        port: 15672,
        tag: "management",
    }),
    port_words: &["RABBITMQ_NODE_PORT"],
    data: Data::Volume("/var/lib/rabbitmq"),
    // Its data is kept under the node's name, which is otherwise the container's own.
    keeps: &[("RABBITMQ_NODENAME", "rabbit@localhost")],
    env: &[
        ("RABBITMQ_NODENAME", "rabbit@localhost"),
        ("RABBITMQ_DEFAULT_USER", "app"),
        ("RABBITMQ_DEFAULT_PASS", "app"),
    ],
    vars: &[("AMQP_URL", Attr::Url), ("RABBITMQ_URL", Attr::Url)],
    scheme: "amqp",
    login: Some(Login {
        user: &["RABBITMQ_DEFAULT_USER"],
        password: &["RABBITMQ_DEFAULT_PASS"],
        database: &["RABBITMQ_DEFAULT_VHOST"],
        ..LOGIN
    }),
    first: &[
        "RABBITMQ_DEFAULT_USER",
        "RABBITMQ_DEFAULT_PASS",
        "RABBITMQ_DEFAULT_VHOST",
    ],
    ..NONE
};

const CLICKHOUSE: Recipe = Recipe {
    name: "clickhouse",
    label: "clickhouse",
    about: "ClickHouse, the analytics database (http)",
    speaks: "clickhouse",
    image: "clickhouse/clickhouse-server:26.8",
    images: &["clickhouse/clickhouse-server"],
    port: 8123,
    port_words: &["--http_port"],
    data: Data::Volume("/var/lib/clickhouse"),
    // Without a password its default user is refused from outside the container.
    env: &[
        ("CLICKHOUSE_USER", "app"),
        ("CLICKHOUSE_PASSWORD", "app"),
        ("CLICKHOUSE_DB", "app"),
    ],
    ready: "http(\"/ping\")",
    scheme: "http",
    login: Some(Login {
        user: &["CLICKHOUSE_USER"],
        password: &["CLICKHOUSE_PASSWORD"],
        database: &["CLICKHOUSE_DB"],
        admin: "default",
        ..LOGIN
    }),
    // Its user and password are read at every start.
    first: &["CLICKHOUSE_DB"],
    ..NONE
};

const MAILPIT: Recipe = Recipe {
    name: "mailpit",
    label: "mailpit",
    about: "Mailpit, which catches the mail an app sends",
    speaks: "mailpit",
    image: "axllent/mailpit:v1.35",
    images: &["axllent/mailpit"],
    port: 1025,
    port_words: &["-s", "--smtp", "MP_SMTP_BIND_ADDR"],
    data: Data::Asked("/data"),
    env: &[("MP_DATABASE", "/data/mailpit.db")],
    scheme: "smtp",
    beside: Some(Beside {
        name: "web",
        port: 8025,
        tag: "",
    }),
    binary: "mailpit",
    run: "mailpit --smtp $HOST:$PORT --listen $HOST:$((PORT + 1)) --database $DATA/mail.db",
    ..NONE
};

const MEILISEARCH: Recipe = Recipe {
    name: "meilisearch",
    label: "meilisearch",
    about: "Meilisearch, a search engine",
    speaks: "meilisearch",
    image: "getmeili/meilisearch:v1.60",
    images: &["getmeili/meilisearch"],
    port: 7700,
    port_words: &["--http-addr", "MEILI_HTTP_ADDR"],
    data: Data::At("/meili_data"),
    ready: "http(\"/health\")",
    binary: "meilisearch",
    run: "meilisearch --http-addr $HOST:$PORT --db-path $DATA",
    ..NONE
};

const MEMCACHED: Recipe = Recipe {
    name: "memcached",
    label: "memcached",
    about: "Memcached, a cache in memory",
    speaks: "memcached",
    image: "memcached:1.6",
    images: &["memcached"],
    port: 11211,
    port_words: &["-p", "--port"],
    scheme: "memcached",
    note: "it keeps everything in memory, so each sleep empties it: write sleep = \"never\" to keep it while the stack is up",
    binary: "memcached",
    run: "memcached -l $HOST -p $PORT",
    ..NONE
};

const MINIO: Recipe = Recipe {
    name: "minio",
    label: "minio",
    about: "MinIO, object storage",
    speaks: "minio",
    images: &["minio/minio", "quay.io/minio/minio"],
    port: 9000,
    port_words: &["--address"],
    // Where it keeps its data is the folder its command names.
    data: Data::None,
    note: "nobody can pull minio/minio any more, from any registry, so this block is off: name an image you can pull, then remove enabled = false",
    binary: "minio",
    run: "minio server $DATA --address $HOST:$PORT --console-address $HOST:$((PORT + 1))",
    ..NONE
};

const NATS: Recipe = Recipe {
    name: "nats",
    label: "nats",
    about: "NATS, messaging",
    speaks: "nats",
    image: "nats:2",
    images: &["nats"],
    port: 4222,
    port_words: &["-p", "--port"],
    data: Data::Asked("/data"),
    command: &["-js", "-sd", "/data"],
    vars: &[("NATS_URL", Attr::Url)],
    scheme: "nats",
    binary: "nats-server",
    run: "nats-server -a $HOST -p $PORT -sd $DATA",
    ..NONE
};

const OPENSEARCH: Recipe = Recipe {
    name: "opensearch",
    label: "opensearch",
    about: "OpenSearch, a search engine",
    speaks: "opensearch",
    image: "opensearchproject/opensearch:3",
    images: &["opensearchproject/opensearch"],
    port: 9200,
    port_words: &["http.port"],
    data: Data::At("/usr/share/opensearch/data"),
    env: &[
        ("discovery.type", "single-node"),
        ("DISABLE_SECURITY_PLUGIN", "true"),
    ],
    // Its port opens seconds before the indexes it kept can be read. With its security on it speaks https, and asks
    // for a login.
    ready: "http(\"/_cluster/health?wait_for_status=yellow&timeout=1s\")",
    ready_with: &[
        ("DISABLE_SECURITY_PLUGIN", "true"),
        ("plugins.security.disabled", "true"),
    ],
    ready_timeout: "2m",
    ..NONE
};

/// Every recipe. Of those that speak one protocol, the first answers for a project that names none.
pub const RECIPES: &[Recipe] = &[
    POSTGRES,
    VALKEY,
    REDIS,
    KVROCKS,
    MARIADB,
    MYSQL,
    MONGO,
    TEMPORAL,
    RABBITMQ,
    CLICKHOUSE,
    MAILPIT,
    MEILISEARCH,
    MEMCACHED,
    MINIO,
    NATS,
    OPENSEARCH,
];

/// The recipe called `name`.
pub fn recipe(name: &str) -> Option<&'static Recipe> {
    RECIPES.iter().find(|r| r.name == name)
}

/// The first recipe that speaks `protocol`.
pub fn speaking(protocol: &str) -> Option<&'static Recipe> {
    RECIPES.iter().find(|r| r.speaks == protocol)
}

/// The recipe for `image`, and whether all of it holds (false for an image that is only [`Recipe::kin`]).
pub fn for_image(image: &str) -> Option<(&'static Recipe, bool)> {
    let name = Image::read(image).repository();
    let whole = RECIPES.iter().find(|r| r.images.contains(&name));
    let kin = || RECIPES.iter().find(|r| r.kin.contains(&name));
    whole
        .map(|r| (r, true))
        .or_else(|| kin().map(|r| (r, false)))
}

/// Every recipe's name, for "did you mean".
pub fn names() -> Vec<String> {
    RECIPES.iter().map(|r| r.name.to_owned()).collect()
}

/// What an image's tag says of its Postgres.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Major {
    Is(u32),
    /// The tag follows the newest one (`latest`, `alpine`, or none).
    Newest,
    /// A digest alone, or a tag that names no version.
    Unknown,
}

/// The major version of Postgres: after a `pg` in the tag (`latest-pg17`, `1.0.0-pg18`), else its first number
/// (`18-3.6`, `17.2-alpine`).
fn postgres_major(image: &str) -> Major {
    let Image { tag, digest, .. } = Image::read(image);
    let from = tag.rfind("pg").and_then(|at| tag.get(at + 2..));
    let from = from.unwrap_or(tag);
    let digits = from
        .find(|c: char| !c.is_ascii_digit())
        .map_or(from, |end| from.get(..end).unwrap_or(from));
    let newest = ["latest", "alpine", "trixie", "bookworm"];
    match digits.parse() {
        Ok(major) => Major::Is(major),
        Err(_) if tag.is_empty() && digest.is_empty() => Major::Newest,
        Err(_) if newest.contains(&tag.split('-').next().unwrap_or(tag)) => Major::Newest,
        Err(_) => Major::Unknown,
    }
}

/// Where an image keeps its data, as far as its name says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kept {
    Nowhere,
    /// `own`: the image declares a volume there, which hides one mounted above it.
    At {
        path: &'static str,
        own: bool,
    },
    /// It depends on a version the name does not say.
    Unknown,
}

pub(crate) const POSTGRES_17: &str = "/var/lib/postgresql/data";
const POSTGRES_18: &str = "/var/lib/postgresql";

impl Recipe {
    /// Whether its image can be pulled: an image nobody publishes any more is in a block that is off.
    pub(crate) fn pulls(&self) -> bool {
        !self.image.is_empty()
    }

    /// Where `image` keeps its data. `asked` says it is run as the recipe runs it.
    pub(crate) fn kept(&self, image: &str, asked: bool) -> Kept {
        let at = |path, own| Kept::At { path, own };
        match self.data {
            Data::At(p) => at(p, false),
            Data::Volume(p) => at(p, true),
            Data::Asked(p) if asked => at(p, false),
            Data::None | Data::Asked(_) => Kept::Nowhere,
            Data::Postgres => match postgres_major(image) {
                Major::Is(m) if m < 18 => at(POSTGRES_17, true),
                Major::Is(_) | Major::Newest => at(POSTGRES_18, true),
                Major::Unknown => Kept::Unknown,
            },
        }
    }

    /// Where `image` keeps the data that is made with the variables in [`Recipe::first`]; `None` when it has none.
    pub fn filled(&self, image: &str) -> Option<&'static str> {
        match self.kept(image, true) {
            Kept::At { path, .. } if !self.first.is_empty() => Some(path),
            _ => None,
        }
    }

    /// The image with another tag, one that has its web page too where that is known; the recipe's own when `version` is
    /// empty.
    pub fn image_at(&self, version: &str) -> String {
        if version.is_empty() || self.image.is_empty() {
            return self.image.to_owned();
        }
        let image = format!("{}:{version}", Image::read(self.image).name);
        match self.beside {
            Some(b) if !b.is_in(&image) => {
                format!("{}:{}", Image::read(&image).name, b.tag_at(version))
            }
            _ => image,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn an_image_is_known_however_it_is_written() {
        for (image, want) in [
            ("postgres", "postgres"),
            ("postgres:16-alpine", "postgres"),
            ("docker.io/library/postgres:17", "postgres"),
            ("public.ecr.aws/docker/library/postgres:16", "postgres"),
            ("mirror.gcr.io/library/redis:7", "redis"),
            ("pgvector/pgvector:pg17", "postgres"),
            ("redis@sha256:abc", "redis"),
            ("docker.io/valkey/valkey:9", "valkey"),
        ] {
            let (r, whole) = for_image(image).unwrap();
            assert_eq!((r.name, whole), (want, true), "{image}");
        }
        assert!(!for_image("temporalio/auto-setup:1.25").unwrap().1);
        for other in [
            "localhost:5000/postgres",
            "me/postgres",
            "postgres-exporter",
            "",
        ] {
            assert!(for_image(other).is_none(), "{other}");
        }
    }

    /// Each tag that is written here is one that is published; `4-alpine-management` is not.
    #[test]
    fn a_version_gets_the_tag_that_has_the_page() {
        for (version, tag, page) in [
            ("", "4-management", true),
            ("4", "4-management", true),
            ("4.1.3", "4.1.3-management", true),
            ("4-alpine", "4-management-alpine", true),
            ("4-management-alpine", "4-management-alpine", true),
            ("latest", "management", true),
            ("alpine", "management-alpine", true),
            // Not known to have one with it.
            ("4-alpine3.21", "4-alpine3.21", false),
            ("4.2-rc", "4.2-rc", false),
        ] {
            let image = RABBITMQ.image_at(version);
            assert_eq!(image, format!("rabbitmq:{tag}"));
            assert_eq!(RABBITMQ.beside.unwrap().is_in(&image), page, "{version}");
        }
        assert_eq!(MAILPIT.image_at("v1.20"), "axllent/mailpit:v1.20");
    }

    #[test]
    fn postgres_data_moved_in_18() {
        let at = |path| Kept::At { path, own: true };
        let (old, new) = (at(POSTGRES_17), at(POSTGRES_18));
        for (image, want) in [
            ("postgres:18", new),
            ("postgres:18.1-alpine", new),
            ("postgres:latest", new),
            ("postgres", new),
            ("postgres:17", old),
            ("postgres:16.4-bookworm", old),
            ("postgis/postgis:16-3.4", old),
            ("pgvector/pgvector:pg17", old),
            ("pgvector/pgvector:0.8.0-pg18", new),
            ("timescale/timescaledb:latest-pg16", old),
            ("timescale/timescaledb:2.32.3-pg18", new),
            ("postgres:alpine", new),
            ("postgres:16@sha256:12ab", old),
            ("postgres@sha256:12ab", Kept::Unknown),
            ("postgres:nightly", Kept::Unknown),
        ] {
            assert_eq!(POSTGRES.kept(image, false), want, "{image}");
        }
    }

    /// The probe signs in as the block's own user, whoever that is, and never has the password in it.
    #[test]
    fn mysql_is_asked_by_the_user_its_url_has() {
        let env = |pairs: &[(&str, &str)]| -> Vec<(String, crate::expr::Expr)> {
            let one = |(k, v): &(&str, &str)| ((*k).to_owned(), crate::expr::Expr::from(*v));
            pairs.iter().map(one).collect()
        };
        let root = [("MYSQL_ROOT_PASSWORD", "s3cret"), ("MYSQL_DATABASE", "x")];
        let app = [("MYSQL_USER", "me"), ("MYSQL_PASSWORD", "s3cret")];
        for (env, user, password) in [
            (env(&root), "root", "MYSQL_ROOT_PASSWORD"),
            (env(&app), "me", "MYSQL_PASSWORD"),
            (env(&[]), "root", "MYSQL_ROOT_PASSWORD"),
        ] {
            let want = format!(
                "exec(\"mysqladmin ping -h 127.0.0.1 -u{user} --password=\\\"${password}\\\" --silent\")"
            );
            assert_eq!(MYSQL.ready_for(&env), want);
        }
    }

    #[test]
    fn a_new_block_says_what_a_person_must_know_of_it() {
        let block = |name: &str| {
            let r = recipe(name).unwrap();
            let image = r.images.first().copied().unwrap_or_default();
            crate::Container::fresh(r, name, image).render(true)
        };
        assert!(block("memcached").contains("each sleep empties it"));
        assert!(block("mysql").contains("allowPublicKeyRetrieval"));
        assert!(!block("mariadb").contains("allowPublicKeyRetrieval"));
        // Nobody can pull it, so nothing waits for it to start.
        let minio = block("minio");
        assert!(minio.contains("enabled = false") && minio.starts_with("# nobody can pull"));
        assert!(!block("postgres").contains("enabled"));
    }

    #[test]
    fn what_an_image_reads_once_is_said_of_every_login_with_a_volume() {
        for r in RECIPES.iter().filter(|r| r.data != Data::None) {
            let once = |names: &[&str]| names.iter().any(|n| r.first.contains(n));
            let Some(login) = r.login else {
                assert!(r.first.is_empty(), "{}", r.name);
                continue;
            };
            assert!(once(login.database), "{}", r.name);
            let reads = r.filled(r.image);
            assert!(reads.is_some(), "{}", r.name);
            // ClickHouse writes its user down again at each start.
            assert_eq!(once(login.password), r.name != "clickhouse", "{}", r.name);
        }
    }

    /// A block of a module doze no longer has is refused with the image to run in its place: the one `doze add` writes.
    #[test]
    fn the_image_named_in_place_of_a_module_is_the_recipes() {
        for (module, image) in doze_config::kinds::CONTAINER_INSTEAD {
            let name = if module == "ferret" { "mongo" } else { module };
            assert_eq!(recipe(name).unwrap().image, image, "{module}");
        }
    }

    #[test]
    fn no_sign_means_two_things() {
        let mut seen = BTreeSet::new();
        for r in RECIPES {
            assert!(
                r.port > 0 && !r.label.is_empty() && !r.speaks.is_empty(),
                "{}",
                r.name
            );
            let packages = [
                ("go", r.go),
                ("npm", r.npm),
                ("pypi", r.pypi),
                ("cargo", r.cargo),
            ];
            let signs = packages
                .iter()
                .flat_map(|(k, l)| l.iter().map(move |p| (*k, *p)))
                .chain(r.images.iter().chain(r.kin).map(|i| ("image", *i)))
                .chain(r.vars.iter().map(|(v, _)| ("var", *v)))
                .chain([("name", r.name)]);
            for s in signs {
                assert!(seen.insert(s), "{s:?} is in two recipes");
            }
        }
    }
}
