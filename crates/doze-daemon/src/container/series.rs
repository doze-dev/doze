//! Whether the program of one image reads the data of another's, as far as their names tell.
//!
//! | The image                                       | What has to be the same              |
//! |-------------------------------------------------|--------------------------------------|
//! | `postgres:17.2`, `valkey:9`                     | the first number                     |
//! | `pgvector:0.8.0-pg17`, `timescaledb:2.17-pg16`  | the number of `pg`                   |
//! | `mysql:8.4`, `mariadb:10.11`, `mongo:4.4`, `postgres:9.6` | the first two: each of these is a release of its own, and some change older data as they start |
//! | `redis:7.4`, `neo4j:4.4` and the others        | the first number, and the second is no lower: an older one may not read what a newer one wrote. Of Postgres any does |
//! | `postgres:latest`, `postgres`                   | the very tag                         |
//! | `postgres@sha256:…` without a tag               | the digest: nothing else says which it is |
//!
//! A tag's version is what it begins with: the `3.21` of `alpine3.21` is another program's.

/// Programs whose second number is a release of its own.
const BY_TWO: [&str; 4] = ["mysql", "mariadb", "percona", "mongo"];

/// Those whose second number changes nothing on the disk, by a word in their name.
const ANY_SECOND: [&str; 3] = ["postgres", "postgis", "pg"];

/// The names of the registry that `postgres:18` alone is of, and of its copies of the same images.
const OFFICIAL: [&str; 5] = [
    "docker.io/",
    "index.docker.io/",
    "registry-1.docker.io/",
    "public.ecr.aws/docker/",
    "mirror.gcr.io/",
];

/// The program of `is` reads what that of `was` wrote: it is the same image in the same release series and no older, or by
/// the very same tag.
#[must_use]
pub fn reads(was: &str, is: &str) -> bool {
    let ((name, tag), (other, now)) = (split(was), split(is));
    if short(name) != short(other) {
        return false;
    }
    let series = series(name, tag);
    let same = series.is_some() && series == self::series(other, now);
    tag == now || (same && !older(name, tag, now))
}

/// They are of one series, whichever of them is the newer.
#[must_use]
pub fn same(a: &str, b: &str) -> bool {
    reads(a, b) || reads(b, a)
}

/// Databases, by a word in the image's name: the ones that may refuse the data of another release, or change it for good.
const DATABASES: [&str; 19] = [
    "postgres",
    "postgis",
    "pgvector",
    "timescaledb",
    "mysql",
    "mariadb",
    "percona",
    "mongo",
    "redis",
    "valkey",
    "clickhouse",
    "cassandra",
    "elasticsearch",
    "opensearch",
    "neo4j",
    "influxdb",
    "couchdb",
    "meilisearch",
    "rabbitmq",
];

/// `is` is the same database as `was` in another release, one that may not read what `was` wrote. Of an image that does not
/// say its release, or is no database that is known here, nothing is said.
#[must_use]
pub fn crosses(was: &str, is: &str) -> bool {
    let ((name, tag), (other, now)) = (split(was), split(is));
    let known = DATABASES.iter().any(|d| program(name).contains(d))
        && series(name, tag).is_some()
        && series(other, now).is_some();
    known && short(name) == short(other) && !reads(was, is)
}

/// `now` is an older release than `tag`, of a program for which that counts. Where one of them does not say its second
/// number, it is not known.
fn older(name: &str, tag: &str, now: &str) -> bool {
    let second = |t| numbers(t, true).and_then(|n| n.get(1).copied());
    let counts = !ANY_SECOND.iter().any(|p| program(name).contains(p));
    counts
        && second(now)
            .zip(second(tag))
            .is_some_and(|(is, was)| is < was)
}

/// `pgvector` of `pgvector/pgvector`.
fn program(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or(name)
}

/// An image's name without its tag and digest, and the tag; the digest where it has none.
fn split(image: &str) -> (&str, &str) {
    let (named, digest) = image.split_once('@').unwrap_or((image, "latest"));
    let slash = named.rfind('/').map_or(0, |n| n + 1);
    match named.get(slash..).and_then(|last| last.find(':')) {
        Some(n) => {
            let (name, tag) = named.split_at(slash + n);
            (name, tag.trim_start_matches(':'))
        }
        None => (named, digest),
    }
}

/// `docker.io/library/postgres` is `postgres`.
fn short(name: &str) -> &str {
    let mut its = OFFICIAL.iter().filter_map(|r| name.strip_prefix(r));
    let name = its.next().unwrap_or(name);
    name.strip_prefix("library/").unwrap_or(name)
}

/// The numbers that have to be the same, and whether they are of a `pg` in the tag; `None`: it has none.
fn series(name: &str, tag: &str) -> Option<(bool, Vec<u64>)> {
    if tag.starts_with("sha256:") {
        return None;
    }
    let pg = |t: &&str| t.starts_with(|c: char| c.is_ascii_digit());
    let mut parts = tag.split(['-', '_']);
    if let Some(of) = parts.find_map(|t| t.strip_prefix("pg").filter(pg)) {
        return Some((true, numbers(of, false)?));
    }
    let by_two = BY_TWO.iter().any(|p| program(name).contains(p));
    Some((false, numbers(tag, by_two)?))
}

/// The first number of the version that `t` begins with; the second too `by_two`, and of a 9, for that is how Postgres counted before its 10.
fn numbers(t: &str, by_two: bool) -> Option<Vec<u64>> {
    let from = t.strip_prefix('v').unwrap_or(t);
    let end = from.find(|c: char| !c.is_ascii_digit() && c != '.');
    let version = from.get(..end.unwrap_or(from.len()))?;
    let mut all = version.split('.').map_while(|n| n.parse::<u64>().ok());
    let first = all.next()?;
    let mut out = vec![first];
    out.extend(all.next().filter(|_| by_two || first == 9));
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::{crosses, reads, same};

    /// Only what is known: another program, a tag without a number and a program of one's own say nothing.
    #[test]
    fn another_release_is_said_of_a_database_that_names_both() {
        for (was, is, said) in [
            ("postgres:17", "postgres:18-alpine", true),
            ("postgres:18", "docker.io/library/postgres:17", true),
            ("postgres:17.2", "postgres:17.5", false),
            ("mysql:8.0", "mysql:8.4", true),
            ("redis:7.4", "redis:7.2", true),
            ("postgres:17", "postgres:latest", false),
            ("postgres:17", "mysql:8", false),
            ("me/shop:41", "me/shop:42", false),
        ] {
            assert_eq!(crosses(was, is), said, "{was} to {is}");
        }
    }

    /// What the data is of, and what is to read it.
    #[test]
    fn an_older_release_does_not_read_a_newer_ones_data() {
        for (was, is, does) in [
            ("redis:7.2", "redis:7.4", true),
            ("redis:7.4", "redis:7.2-alpine", false),
            ("redis:7.4.2", "redis:7.4.1", true),
            ("redis:7.4", "redis:7", true),
            ("neo4j:4.4", "neo4j:4.0", false),
            ("postgres:17.4", "postgres:17.2", true),
            (
                "pgvector/pgvector:0.8.0-pg17",
                "pgvector/pgvector:0.7.4-pg17",
                true,
            ),
        ] {
            assert_eq!(reads(was, is), does, "{is} on the data of {was}");
            assert!(same(was, is) && same(is, was), "{was} and {is}");
        }
    }

    #[test]
    fn a_database_reads_its_own_series() {
        for (was, is, reads) in [
            ("postgres:18", "postgres:18", true),
            (
                "postgres:18.1",
                "docker.io/library/postgres:18-alpine",
                true,
            ),
            ("postgres:17", "postgres:18", false),
            ("postgres:9.5", "postgres:9.6", false),
            ("postgres", "postgres:latest", true),
            ("postgres:latest", "postgres:18", false),
            ("mysql:8", "mariadb:8", false),
            (
                "localhost:5000/pg:v2.1",
                "localhost:5000/pg:v2.3@sha256:ab",
                true,
            ),
            ("localhost:5000/pg", "localhost:5000/pg:1", false),
            // The number that counts is Postgres's.
            (
                "pgvector/pgvector:0.8.0-pg17",
                "pgvector/pgvector:0.8.0-pg18",
                false,
            ),
            (
                "pgvector/pgvector:0.8.0-pg17",
                "pgvector/pgvector:pg17",
                true,
            ),
            (
                "timescale/timescaledb:2.17.2-pg16",
                "timescale/timescaledb:2.17.2-pg17",
                false,
            ),
            ("postgis/postgis:17-3.5", "postgis/postgis:17-3.6", true),
            ("postgis/postgis:17-3.6", "postgis/postgis:18-3.6", false),
            // The second one is a release of its own, and `8` alone is any of them.
            ("mysql:8.0", "mysql:8.4", false),
            ("mysql:8.4.1", "mysql:8.4.6-oracle", true),
            ("mysql:8", "mysql:8.4", false),
            ("mysql:8", "mysql:8", true),
            ("mysql:8-oraclelinux9.4", "mysql:8-oraclelinux9.5", true),
            ("mariadb:10.6", "mariadb:10.11", false),
            // The number is of what it is built on.
            ("postgres:alpine3.21", "postgres:alpine3.22", false),
            ("postgres:alpine3.21", "postgres:alpine3.21", true),
            ("mysql:lts-oraclelinux9", "mysql:oraclelinux9", false),
            // The same image in other places.
            (
                "postgres:18",
                "public.ecr.aws/docker/library/postgres:18",
                true,
            ),
            ("postgres:18", "index.docker.io/library/postgres:18", true),
            ("postgres:18", "quay.io/someone/postgres:18", false),
            // Nothing says what these are but the digest.
            ("postgres@sha256:a", "postgres@sha256:b", false),
            ("postgres@sha256:a", "postgres@sha256:a", true),
            ("postgres@sha256:1a", "postgres@sha256:1b", false),
            ("postgres@sha256:a", "postgres", false),
            ("postgres:17@sha256:a", "postgres:17@sha256:b", true),
        ] {
            assert_eq!(same(was, is), reads, "{was} and {is}");
            assert_eq!(same(is, was), reads, "{is} and {was}");
        }
    }
}
