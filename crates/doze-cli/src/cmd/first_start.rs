//! A variable an image reads only while its volume is empty (a database's user, password and name), changed after the
//! volume was filled: the new value does nothing, and what signs in with it is refused. `doze up` and `doze lint` say
//! so, by the variable's name and never its value. Which variables those are is the recipe table's to say; what the
//! volume was filled with is the daemon's record (`doze_daemon::container::first_start`).

use doze_config::Config;
use doze_detect::recipes;

/// One line for each container of `cfg` whose volume holds data made with other values.
pub(crate) fn warnings(cfg: &Config) -> Vec<String> {
    let mut out = Vec::new();
    for i in cfg.instances.iter().filter(|i| i.enabled) {
        let Some(c) = i.container() else { continue };
        let Some((recipe, true)) = recipes::for_image(&c.image) else {
            continue;
        };
        let Some(path) = recipe.filled(&c.image) else {
            continue;
        };
        let changed =
            doze_daemon::container::first_start::changed(cfg, &i.name, path, recipe.first);
        if !changed.is_empty() {
            out.push(line(&i.title(), &i.name, recipe.name, &changed));
        }
    }
    out
}

fn line(title: &str, name: &str, image: &str, changed: &[String]) -> String {
    let (has, it, value) = match changed {
        [_] => ("has", "it", "value"),
        _ => ("have", "them", "values"),
    };
    format!(
        "{title}: {} {has} changed, but {image} reads {it} only on its first start, and its volume already holds data: put the old {value} back, make the same change inside {image}, or run `doze reset {name}`, which deletes the data",
        changed.join(", ")
    )
}

#[cfg(test)]
mod tests {
    use super::line;

    #[test]
    fn the_line_names_the_variables_and_every_way_out() {
        let one = line(
            "container \"db\"",
            "db",
            "postgres",
            &["POSTGRES_PASSWORD".into()],
        );
        assert!(one.starts_with(
            "container \"db\": POSTGRES_PASSWORD has changed, but postgres reads it only"
        ));
        let two = line("container \"db\"", "db", "mysql", &["A".into(), "B".into()]);
        assert!(
            two.contains("A, B have changed, but mysql reads them only"),
            "{two}"
        );
        for said in [one, two] {
            for way in [
                "put the old value",
                "make the same change inside",
                "`doze reset db`, which deletes the data",
            ] {
                assert!(said.contains(way), "{way} is not in {said}");
            }
        }
    }
}
