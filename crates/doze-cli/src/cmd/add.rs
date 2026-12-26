//! `doze add …`, which wrote a block into doze.hcl: gone. For one release it is answered with what a person writes in
//! its place, and where the whole block is.

use crate::cli::setup::AddWord;
use crate::diag::{Diagnostic, ids};
use crate::output::Outcome;
use crate::registry::WEB;
use doze_config::kinds::{RECIPES, recipe_page, runs_as};
use doze_detect::{Image, recipes, slug};

/// doze's own modules, whose blocks are on their pages in the registry, and what a block of each is called there.
const MODULES: [(&str, &str); 2] = [("kafka", "events"), ("aws", "cloud")];

pub(crate) fn run(a: &AddWord) -> Outcome {
    let (note, page) = instead(a.what.as_deref().unwrap_or_default());
    let said = Diagnostic::new(
        ids::ADD_GONE,
        "`doze add` is gone: write the block in doze.hcl yourself",
    );
    let said = match note {
        Some(note) => said.note(note),
        None => said,
    };
    Err(said.fix(format!("copy a whole block from {page}")))
}

/// What is said of a block for `what`, which needs no network, and the page with the whole of it.
fn instead(what: &str) -> (Option<String>, String) {
    let name = what.to_lowercase();
    if let Some((module, label)) = MODULES.iter().find(|(m, _)| *m == name) {
        let block = format!(
            "such as module {module} {label:?} {{ … }}, which `doze modules docs {module}` shows"
        );
        return (Some(block), format!("{WEB}/doze/{module}/"));
    }
    let name = runs_as(&name).map_or(name.as_str(), |(program, _)| program);
    let named = recipes::recipe(name).map(|r| (r, r.image));
    let known = named.or_else(|| recipes::for_image(what).map(|(r, _)| (r, what)));
    let (label, image, rest, page) = match known {
        Some((r, _)) if !r.pulls() => {
            let image = r.images.first().copied().unwrap_or(r.name);
            let gone = format!("nobody can pull {image} any more, from any registry");
            // MinIO, which stood in for S3.
            let (aws, page) = instead("aws");
            let aws = aws.unwrap_or_default();
            return (Some(format!("{gone}; for S3 write another, {aws}")), page);
        }
        Some((r, image)) => (r.label.to_owned(), image, " …", recipe_page(r.name)),
        None => {
            let label = slug(Image::read(what).short());
            (label, what, "", RECIPES.to_owned())
        }
    };
    let block = (!image.is_empty())
        .then(|| format!("such as container {label:?} {{ image = {image:?}{rest} }}"));
    (block, page)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pages of the website's recipes: the folders of doze-website's src/recipes.
    const PAGES: [&str; 23] = [
        "clickhouse",
        "grafana",
        "jaeger",
        "keycloak",
        "kvrocks",
        "mailpit",
        "mariadb",
        "meilisearch",
        "memcached",
        "mongo",
        "mysql",
        "n8n",
        "nats",
        "ollama",
        "opensearch",
        "pgadmin",
        "postgres",
        "qdrant",
        "rabbitmq",
        "redis",
        "redis-insight",
        "temporal",
        "valkey",
    ];

    fn exists(page: &str) -> bool {
        match page.strip_prefix(RECIPES) {
            Some("") => true,
            Some(rest) => rest
                .strip_suffix('/')
                .is_some_and(|name| PAGES.contains(&name)),
            None => MODULES
                .iter()
                .any(|(m, _)| page == format!("{WEB}/doze/{m}/")),
        }
    }

    #[test]
    fn every_page_it_names_exists() {
        for r in recipes::RECIPES {
            for what in std::iter::once(&r.name).chain(r.images) {
                let (_, page) = instead(what);
                assert!(exists(&page), "{what}: {page}");
                // A recipe that has a block has a page of its own.
                assert_eq!(
                    page.starts_with(RECIPES) && page != RECIPES,
                    r.pulls(),
                    "{what}: {page}"
                );
            }
        }
        // What doze.hcl's reader and `doze modules fetch` say of a module that is a container now.
        for (ty, _) in doze_config::kinds::CONTAINER_INSTEAD {
            let page = runs_as(ty).map(|(program, _)| recipe_page(program));
            assert!(page.as_deref().is_some_and(exists), "{ty}: {page:?}");
        }
        for what in [
            "",
            "kafka",
            "aws",
            "mssql",
            "mcr.microsoft.com/mssql/server:2022-latest",
            "couchdb:3",
            "nginx",
        ] {
            let (_, page) = instead(what);
            assert!(exists(&page), "{what}: {page}");
        }
        assert!(!exists("https://doze-dev.com/recipes/minio/"));
    }
}
