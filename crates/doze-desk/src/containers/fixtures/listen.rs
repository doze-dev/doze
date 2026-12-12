//! The ports each container of the boards listens on, as an engine that learns them says (`listening`): blog-api-1
//! also listens on its debugger's 9229, which it never exposed.

/// `None` for a container whose engine said nothing.
pub(super) fn of(name: &str) -> Option<Vec<u16>> {
    Some(match name {
        "blog-web-1" => vec![3000],
        "blog-api-1" => vec![8081, 9229],
        "blog-db-1" => vec![5432],
        "search" => vec![7700],
        "happy_kare" => vec![8080],
        _ => return None,
    })
}
