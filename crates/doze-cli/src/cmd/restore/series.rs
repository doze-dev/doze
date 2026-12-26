//! Whether two images hold programs that read each other's data, as far as their names tell.
//!
//! | The image                                       | What has to be the same              |
//! |-------------------------------------------------|--------------------------------------|
//! | `postgres:17.2`, `valkey:9`                     | the first number                     |
//! | `pgvector:0.8.0-pg17`, `timescaledb:2.17-pg16`  | the number of `pg`                   |
//! | `mysql:8.4`, `mariadb:10.11`, `mongo:4.4`, `postgres:9.6` | the first two: each of these is a release of its own, and some change older data as they start |
//! | `postgres:latest`, `postgres`                   | the very tag                         |
//! | `postgres@sha256:…` without a tag               | the digest: nothing else says which it is |

/// Programs whose second number is a release of its own.
const BY_TWO: [&str; 4] = ["mysql", "mariadb", "percona", "mongo"];

/// The same image in the same release series, or by the very same tag.
pub(super) fn same(was: &str, is: &str) -> bool {
    let ((name, tag), (other, now)) = (split(was), split(is));
    if short(name) != short(other) {
        return false;
    }
    let series = series(name, tag);
    tag == now || (series.is_some() && series == self::series(other, now))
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
    let name = name.strip_prefix("docker.io/").unwrap_or(name);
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
    let program = name.rsplit('/').next().unwrap_or(name);
    let by_two = BY_TWO.iter().any(|p| program.contains(p));
    Some((false, numbers(tag, by_two)?))
}

/// The first number in `t`; the second too `by_two`, and of a 9, for that is how Postgres counted before its 10.
fn numbers(t: &str, by_two: bool) -> Option<Vec<u64>> {
    let from = t.trim_start_matches(|c: char| !c.is_ascii_digit());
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
    use super::same;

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
