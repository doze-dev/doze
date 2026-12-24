//! An edit to a recipe's `per_stack` does not make the container again: what one project's part is made with is no part of
//! what the container is made from.

#![allow(clippy::unwrap_used)]

use doze_config::recipes::Recipes;
use doze_config::{Config, SharedImage};
use doze_daemon::container::Want;

#[test]
fn an_edit_to_per_stack_does_not_remake_the_container() {
    let made_from = |tag: &str, per_stack: &str| {
        let text = format!(
            "recipe \"db\" {{\n  image = asked.image\n  port = 5432\n  per_stack {{\n{per_stack}\n  }}\n}}\n"
        );
        let image = SharedImage::read(&format!("db:{tag}")).unwrap();
        let recipes = Recipes::read(&[("db.hcl", &text)]).unwrap();
        let db = recipes.container("db", &image).unwrap();
        Want::new(&Config::default(), &db, db.container().unwrap()).fingerprint()
    };
    let one = made_from("1", "url = \"db://$HOST\"");
    assert_eq!(
        made_from("1", "setup = \"x\"\nurl = \"db://$HOST/$STACK\""),
        one
    );
    assert_ne!(made_from("2", "url = \"db://$HOST\""), one);
}
